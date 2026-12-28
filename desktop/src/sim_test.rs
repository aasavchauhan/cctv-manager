//! Runs the real camera code against tests/sim/fake_camera.py. Start it with tests/run.sh.
use crate::net::Fail;
use crate::onvif::{Camera, Clock};
use crate::video::{photo, Player, Recorder, Source, State};
use eframe::egui::Context;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PASS: &str = "p@ss w/rd#1";

fn live(cam: Arc<Camera>, profile: &str) -> Source {
    Source { cam, profile: profile.into(), old: None }
}

struct Sim(Child, Arc<Mutex<Vec<String>>>, u16);

impl Sim {
    fn start(port: u16, extra: &[&str]) -> Sim {
        let dir = std::env::var("SIM_DIR").expect("SIM_DIR");
        let f = |n: &str| format!("{dir}/{n}");
        let mut c = Command::new("python").arg("../tests/sim/fake_camera.py").args([f("cert.pem"), f("key.pem"), f(if extra.contains(&"--hevc") { "cam.h265" } else { "cam.h264" })])
            .args(["--http", &port.to_string(), "--rtsp", &(port + 1).to_string()]).args(extra.iter().filter(|x| **x != "--hevc")).stdout(Stdio::piped()).spawn().unwrap();
        let log = Arc::new(Mutex::new(vec![]));
        let (out, l) = (c.stdout.take().unwrap(), log.clone());
        std::thread::spawn(move || BufReader::new(out).lines().map_while(Result::ok).for_each(|x| l.lock().unwrap().push(x)));
        let s = Sim(c, log, port);
        s.wait("ready", 10);
        s
    }
    fn wait(&self, what: &str, secs: u64) -> String {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            if let Some(l) = self.1.lock().unwrap().iter().find(|l| l.contains(what)) {
                return l.clone();
            }
            assert!(Instant::now() < end, "never saw {what}: {:?}", self.1.lock().unwrap());
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    fn count(&self, what: &str) -> usize {
        self.1.lock().unwrap().iter().filter(|l| l.contains(what)).count()
    }
    fn open(&self, pass: &str) -> Result<Camera, Fail> {
        Camera::connect("127.0.0.1", &format!("https://127.0.0.1:{}/onvif/device_service", self.2), "admin", pass, &Default::default())
    }
}

impl Drop for Sim {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn until(secs: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
#[ignore]
fn settings_are_read_and_saved() {
    let sim = Sim::start(18100, &[]);
    let c = sim.open(PASS).unwrap();
    assert!((c.clock_gap + 754).abs() <= 2);
    assert_eq!(c.info().unwrap().model, "CP-UNC-TA21L3B-LQ");
    let ch = c.channels().unwrap();
    assert_eq!((ch.len(), ch[0].streams[0].w, ch[0].streams[1].w), (1, 1920, 704));

    let (mut now, opt) = c.picture("S0").unwrap();
    assert_eq!(opt.num("Brightness/Max"), 100.0);
    now.set("Brightness", 63);
    c.set_picture("S0", &[now.at("Brightness").unwrap().clone()]).unwrap();
    let sent = sim.wait("SetImagingSettings", 2);
    assert!(sent.contains("Brightness>63<") && !sent.contains("Contrast"), "only the changed part may be sent: {sent}");
    assert_eq!(c.picture("S0").unwrap().0.num("Brightness"), 63.0);

    let (mut e, codecs) = c.encoder("V0_0").unwrap();
    assert_eq!(codecs.iter().find(|c| c.name == "H265").unwrap().sizes[0], (2304, 1296));
    assert_eq!(codecs[0].fps, [1, 5, 10, 15, 20, 25]);
    e.set("Resolution/Width", 1280);
    e.set("Resolution/Height", 720);
    e.set("RateControl/FrameRateLimit", 10);
    c.set_encoder(&e).unwrap();
    let back = c.encoder("V0_0").unwrap().0;
    assert_eq!(back, e, "nothing else may change");
    assert_eq!(c.channels().unwrap()[0].streams[0].w, 1280);

    let mut t = c.texts("VS0").unwrap().remove(1);
    t.at_mut("TextString").unwrap().set("PlainText", "Shop & \"Gate\" <1>");
    c.set_text(&t).unwrap();
    assert_eq!(sim.count("fault"), 0);

    let mut n = c.network().unwrap();
    assert_eq!((n.prefix, n.gateway.as_str(), n.dns.len(), n.dhcp), (24, "192.168.0.1", 2, false));
    n.ip = "127.0.0.9".into();
    n.dns.pop();
    assert!(!c.set_network(&n).unwrap());
    assert_eq!(c.network().unwrap(), n);

    let k = c.clock().unwrap();
    assert_eq!((k.auto, k.zone.as_str()), (false, "IST-5:30"));
    c.set_clock(&k).unwrap();
    let k2 = c.clock().unwrap();
    assert!((k2.utc.unwrap() - crate::onvif::now()).abs() <= 2 && k2.zone == "IST-5:30");
    c.set_clock(&Clock { auto: true, server: "time.windows.com".into(), ..k2 }).unwrap();
    let k3 = c.clock().unwrap();
    assert!(k3.auto && k3.server == "time.windows.com");
    c.restart().unwrap();
    sim.wait("SystemReboot", 2);
    assert_eq!(sim.count("refused"), 0);
}

#[test]
#[ignore]
fn a_wrong_password_is_tried_only_once() {
    let sim = Sim::start(18110, &[]);
    let bad = sim.open("nope").unwrap();
    assert!(matches!(bad.info(), Err(Fail::Login(_))));
    assert_eq!(sim.count("refused"), 1);
    // Video with a password that stopped working: refuse once, then stay quiet.
    let p = Player::start(live(Arc::new(bad), "P0_0"), (320, 180), Context::default());
    assert!(until(8, || p.state() == State::Refused("login")));
    let n = sim.count("refused");
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!((sim.count("refused"), n), (2, 2));
}

fn watch(port: u16, extra: &[&str]) {
    let sim = Sim::start(port, extra);
    let cam = Arc::new(sim.open(PASS).unwrap());
    let p = Player::start(live(cam.clone(), "P0_0"), (640, 360), Context::default());
    let (mut frames, mut colors) = (0, std::collections::HashSet::new());
    assert!(until(12, || {
        if let Some(f) = p.take() {
            assert_eq!(f.size, [640, 360]);
            colors.extend(f.pixels.iter().step_by(997).map(|c| c.to_array()));
            frames += 1;
        }
        frames >= 30
    }), "got only {frames} frames, state {:?}", p.state());
    assert!(colors.len() > 20, "the picture must have content");
    assert_eq!(p.state(), State::Playing);
    let dir = std::env::temp_dir().join(format!("camman-test-{port}"));
    std::fs::create_dir_all(&dir).unwrap();
    let jpg = dir.join("photo.jpg");
    photo(&cam, "P0_0", &jpg).unwrap();
    let img = image::open(&jpg).unwrap();
    assert_eq!((img.width(), img.height()), (1280, 720), "photos are full size");
    let (tx, rx) = std::sync::mpsc::channel();
    let mkv = dir.join("rec.mkv");
    let r = Recorder::start(cam, "P0_0".into(), mkv.clone(), move |r| tx.send(r).unwrap());
    std::thread::sleep(Duration::from_secs(5));
    drop(r);
    assert_eq!(rx.recv_timeout(Duration::from_secs(8)).unwrap().unwrap(), mkv);
    let out = Command::new(crate::video::ffmpeg()).args(["-hide_banner", "-i", &mkv.to_string_lossy(), "-f", "null", "-"]).output().unwrap();
    let t = String::from_utf8_lossy(&out.stderr).to_string();
    let frames: u32 = t.rsplit("frame=").next().unwrap().split_whitespace().next().unwrap().parse().unwrap();
    assert!(frames >= 40 && (t.contains("h264") || t.contains("hevc")) && t.contains("pcm_alaw") && t.contains("1280x720"), "{t}");
    assert_eq!((sim.count("refused"), sim.count("bad_uri"), sim.count("extra_track")), (0, 0, 0));
    drop(p);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
#[ignore]
fn encrypted_video_plays_records_and_takes_photos() {
    watch(18120, &["--hevc"]);
}

#[test]
#[ignore]
fn plain_video_plays_records_and_takes_photos() {
    watch(18130, &["--plain"]);
}

/// Starts many streams and counts how many needed a second try.
fn many(port: u16, extra: &[&str]) {
    let sim = Sim::start(port, extra);
    let cam = Arc::new(sim.open(PASS).unwrap());
    let mut late = vec![];
    for round in 0..6 {
        let ps: Vec<_> = (0..4).map(|_| Player::start(live(cam.clone(), "P0_1"), (320, 180), Context::default())).collect();
        for p in &ps {
            let mut waited = false;
            assert!(until(12, || {
                waited |= matches!(p.state(), State::Waiting(_));
                p.take().is_some()
            }), "no picture in round {round}");
            if waited {
                late.push(round);
            }
        }
    }
    assert!(late.is_empty(), "{} of 24 streams needed a second try", late.len());
}

#[test]
#[ignore]
fn encrypted_video_starts_first_time() {
    many(18140, &[]);
}

#[test]
#[ignore]
fn plain_video_starts_first_time() {
    many(18150, &["--plain"]);
}
