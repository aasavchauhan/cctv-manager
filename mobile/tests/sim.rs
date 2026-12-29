//! Runs the phone's bridge against the pretend cameras, the same way the Android app calls it.
use camcore_android::{answer, next};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Sim(Child, Arc<Mutex<Vec<String>>>);
impl Sim {
    /// How many wrong logins the pretend camera has counted. A real one locks the account after three to five.
    fn refused(&self) -> usize {
        std::thread::sleep(Duration::from_millis(200));
        self.1.lock().unwrap().iter().filter(|l| l.contains("\"refused\"")).count()
    }
}
impl Drop for Sim {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn sim(port: u16, video: &str, extra: &[&str]) -> Sim {
    let d = std::env::var("SIM_DIR").expect("SIM_DIR");
    let mut c = Command::new("python").arg("../tests/sim/fake_camera.py").args([format!("{d}/cert.pem"), format!("{d}/key.pem"), format!("{d}/{video}")])
        .args(["--http", &port.to_string(), "--rtsp", &(port + 1).to_string()]).args(extra).stdout(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(c.stdout.take().unwrap());
    let mut l = String::new();
    while !l.contains("ready") {
        assert!(out.read_line(&mut l).unwrap() > 0, "the pretend camera did not start");
    }
    let said = Arc::new(Mutex::new(vec![]));
    let to = said.clone();
    std::thread::spawn(move || out.lines().map_while(Result::ok).for_each(|l| to.lock().unwrap().push(l)));
    Sim(c, said)
}

fn ask(op: &str, a: Value) -> Value {
    let v: Value = serde_json::from_str(&answer(op, &a.to_string())).unwrap();
    assert!(v.get("ok").is_some(), "{op}: {v}");
    v["ok"].clone()
}

fn open(port: u16) -> Value {
    ask("connect", json!({"ip": "127.0.0.1", "xaddr": format!("https://127.0.0.1:{port}/onvif/device_service"), "user": "admin", "pass": "p@ss w/rd#1"}))
}

/// Play for a while, then let FFmpeg judge the result.
fn check_video(s: &Value, format: &str, want: u32) {
    let id = s["stream"].as_i64().unwrap();
    let (mut buf, mut meta, mut raw, mut times, mut sound) = (vec![0u8; 2 << 20], [0i64; 3], vec![], vec![], 0);
    raw.extend(base64::Engine::decode(&base64::engine::general_purpose::STANDARD, s["video"]["setup"].as_str().unwrap()).unwrap());
    while times.len() < want as usize {
        let n = next(id, &mut buf, &mut meta);
        assert!(n > 0, "the stream ended after {} pictures", times.len());
        if meta[1] == 1 {
            assert!(!times.is_empty() || meta[2] == 1, "starts with a key picture");
            times.push(meta[0]);
            raw.extend(&buf[..n as usize]);
        } else {
            sound += 1;
        }
    }
    ask("stop", json!({ "stream": id }));
    assert_eq!(next(id, &mut buf, &mut meta), -1);
    assert!(times.windows(2).all(|w| w[1] > w[0]));
    let step = (times[times.len() - 1] - times[0]) / (times.len() as i64 - 1);
    assert!((66_000..67_500).contains(&step), "15 pictures a second, got one every {step} us");
    assert_eq!(sound > 0, !s["sound"].is_null());
    let mut c = Command::new(std::env::var("CAMMAN_FFMPEG").unwrap()).args(["-hide_banner", "-v", "error", "-stats", "-f", format, "-i", "pipe:0", "-f", "null", "-"]).stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(&raw).unwrap();
    let t = String::from_utf8_lossy(&c.wait_with_output().unwrap().stderr).to_string();
    assert!(t.contains(&format!("frame={want:5}")) || t.contains(&format!("frame= {want:4}")), "{t}");
    assert!(!t.to_lowercase().contains("error"), "{t}");
}

#[test]
#[ignore]
fn camera_like_the_users_h265_encrypted_with_sound() {
    let _s = sim(18200, "cam.h265", &[]);
    let c = open(18200);
    assert_eq!((c["recorder"].as_bool(), c["near"].as_bool()), (Some(false), Some(true)));
    let st = &c["channels"][0]["streams"];
    let s = ask("play", json!({"cam": c["cam"], "profile": st[0]["profile"], "sound": true}));
    assert_eq!((s["video"]["mime"].as_str(), s["sound"]["mime"].as_str()), (Some("video/hevc"), Some("audio/g711-alaw")));
    check_video(&s, "hevc", 45);
    let s = ask("play", json!({"cam": c["cam"], "profile": st[1]["profile"]}));
    check_video(&s, "hevc", 30);
}

#[test]
#[ignore]
fn settings_through_the_bridge() {
    let _s = sim(18210, "cam.h264", &[]);
    let c = open(18210);
    let (cam, src) = (c["cam"].clone(), c["channels"][0]["source"].clone());
    let p = || ask("picture", json!({"cam": cam, "source": src}));
    assert_eq!(p()["Brightness"], json!({"min": 0.0, "max": 100.0, "value": 50.0}));
    ask("set_picture", json!({"cam": cam, "source": src, "set": {"Brightness": 61, "IrCutFilter": "OFF", "WideDynamicRange": {"on": true, "level": 33}}}));
    let q = p();
    assert_eq!((q["Brightness"]["value"].as_f64(), q["IrCutFilter"]["value"].as_str(), q["Contrast"]["value"].as_f64()), (Some(61.0), Some("OFF"), Some(50.0)));
    assert_eq!((q["WideDynamicRange"]["on"].as_bool(), q["WideDynamicRange"]["level"]["value"].as_f64()), (Some(true), Some(33.0)));

    let e = c["channels"][0]["streams"][1]["encoder"].clone();
    ask("set_encoder", json!({"cam": cam, "id": e, "codec": "H265", "w": 640, "h": 360, "fps": 10, "rate": 700}));
    let v = ask("encoder", json!({"cam": cam, "id": e}));
    assert_eq!((v["codec"].as_str(), v["w"].as_f64(), v["fps"].as_f64(), v["rate"].as_f64()), (Some("H265"), Some(640.0), Some(10.0), Some(700.0)));

    let vsc = c["channels"][0]["vsc"].clone();
    ask("set_text", json!({"cam": cam, "vsc": vsc, "index": 0, "text": "Shop <1>"}));
    let n = ask("network", json!({"cam": cam}));
    let bad: Value = serde_json::from_str(&answer("set_network", &json!({"cam": cam, "dhcp": false, "ip": "192.168.0.300", "mask": n["mask"], "gateway": n["gateway"], "dns": []}).to_string())).unwrap();
    assert!(bad["error"].as_str().unwrap().contains("four numbers"));
    assert!(ask("clock", json!({"cam": cam}))["gap"].as_i64().unwrap() < -700);
    ask("set_clock", json!({"cam": cam, "auto": false}));
    assert!(ask("clock", json!({"cam": cam}))["gap"].as_i64().unwrap().abs() <= 2);
    ask("restart", json!({"cam": cam}));
    let no: Value = serde_json::from_str(&answer("recordings", &json!({"cam": cam, "channel": 1, "day": "2026-12-28"}).to_string())).unwrap();
    assert_eq!(no["kind"], "unsupported", "a camera has no recordings");
}

#[test]
#[ignore]
fn microphone_settings() {
    let _s = sim(18280, "cam.h264", &[]);
    let cam = open(18280)["cam"].clone();
    let mic = || ask("mic", json!({"cam": cam, "channel": 1}));
    assert_eq!(mic(), json!({"on": true, "volume": 50}));
    ask("set_mic", json!({"cam": cam, "channel": 1, "on": false}));
    ask("set_mic", json!({"cam": cam, "channel": 1, "volume": 72.4}));
    assert_eq!(mic(), json!({"on": false, "volume": 72}));
}

#[test]
#[ignore]
fn recorder_lists_old_video() {
    let _s = sim(18220, "cam.h264", &["--plain", "--channels", "4", "--model", "CP-UNR-104F1"]);
    let c = open(18220);
    assert_eq!((c["recorder"].as_bool(), c["channels"].as_array().unwrap().len()), (Some(true), 4));
    assert_eq!(ask("names", json!({"cam": c["cam"]})), json!(["Gate", "Shop", "Back yard", "Stairs"]));
    let old = ask("play", json!({"cam": c["cam"], "profile": c["channels"][1]["streams"][0]["profile"], "channel": 2, "from": "2026-12-28 03:10:00"}));
    check_video(&old, "h264", 30);
    let r = ask("recordings", json!({"cam": c["cam"], "channel": 2, "day": "2026-12-28"}));
    assert_eq!(r.as_array().unwrap().len(), 6);
    assert_eq!(r[1], json!({"start": "2026-12-28 03:10:00", "end": "2026-12-28 03:14:30", "motion": true}));
}

#[test]
#[ignore]
fn a_wrong_password_says_login() {
    let s = sim(18230, "cam.h264", &[]);
    let v: Value = serde_json::from_str(&answer("connect", &json!({"ip": "127.0.0.1", "xaddr": "https://127.0.0.1:18230/onvif/device_service", "user": "admin", "pass": "x"}).to_string())).unwrap();
    assert_eq!(v["kind"], "login");
    assert_eq!(s.refused(), 1, "one typing mistake is one wrong try");
}

/// Tell the pretend camera to behave differently from now on.
fn pretend(port: u16, what: &str) {
    let mut web = camcore::net::Conn::open("127.0.0.1", port, true, Duration::from_secs(3)).unwrap();
    write!(web, "GET /pretend/{what} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    assert_eq!(camcore::net::read_reply(&mut web, &mut vec![], Duration::from_secs(3)).unwrap().status, 200);
}

/// An account that may not do everything is not a wrong password. The app would stop all video and ask for the password again.
#[test]
#[ignore]
fn a_missing_right_does_not_sign_out() {
    let s = sim(18300, "cam.h264", &["--channels", "4", "--model", "CP-UNR-104F1", "--people"]);
    let c = open(18300);
    let cam = c["cam"].clone();
    let kind = |op: &str, a: Value| -> Value { serde_json::from_str::<Value>(&answer(op, &a.to_string())).unwrap()["kind"].clone() };
    let plays = |n: usize| {
        let v: Value = serde_json::from_str(&answer("play", &json!({"cam": cam, "profile": c["channels"][n]["streams"][1]["profile"]}).to_string())).unwrap();
        if let Some(id) = v["ok"]["stream"].as_i64() {
            ask("stop", json!({ "stream": id }));
        }
        v["kind"].clone()
    };
    // One setting.
    pretend(18300, "deny?SetImagingSettings");
    let set = json!({"cam": cam, "source": c["channels"][0]["source"], "set": {"Brightness": 60}});
    assert_eq!((kind("set_picture", set.clone()), plays(0)), (json!("other"), Value::Null));
    std::thread::sleep(Duration::from_millis(10_500));
    assert_eq!((kind("set_picture", set), plays(0), s.refused()), (json!("other"), Value::Null, 0));
    // One camera.
    pretend(18300, "deny?channel=3");
    assert_eq!((plays(2), plays(0)), (json!("unsupported"), Value::Null));
    // The whole web page, as on brands that keep separate accounts for it. Everything is asked at once, and again later.
    pretend(18300, "deny?web");
    for _ in 0..2 {
        std::thread::scope(|t| {
            t.spawn(|| assert_eq!(kind("members", json!({"cam": cam})), "other"));
            t.spawn(|| assert_eq!(kind("recordings", json!({"cam": cam, "channel": 1, "day": "2026-12-28"})), "other"));
        });
        assert_eq!(plays(0), Value::Null);
    }
    assert!(s.refused() <= 2, "{} wrong tries on the web page", s.refused());
}

/// Some devices close the line on a wrong password and say nothing. That must not look like a weak Wi-Fi, where the app asks again and again.
#[test]
#[ignore]
fn a_line_that_breaks_at_the_login_is_not_tried_again() {
    let s = sim(18320, "cam.h264", &["--channels", "4", "--model", "CP-UNR-104F1", "--people"]);
    pretend(18320, "deny?hangup");
    let kind = |op: &str, a: Value| serde_json::from_str::<Value>(&answer(op, &a.to_string())).unwrap()["kind"].clone();
    assert_eq!(kind("connect", json!({"ip": "127.0.0.1", "xaddr": "https://127.0.0.1:18320/onvif/device_service", "user": "admin", "pass": "x"})), "cut");
    assert_eq!(s.refused(), 1);
    assert_eq!(kind("join", json!({"ip": "127.0.0.1", "port": 18320, "tls": true, "user": "cm_mom4", "pass": "x", "profile": "path:18321:/cam/realmonitor?channel=1&subtype=1"})), "cut");
    assert_eq!(s.refused(), 2);
    // Nobody there at all: that is harmless, and the app may ask again. This address is reserved for examples; on 127.0.0.1 another program could answer.
    assert_eq!(kind("connect", json!({"ip": "192.0.2.1", "xaddr": "https://192.0.2.1/onvif/device_service", "user": "admin", "pass": "x"})), "offline");
}

/// The password was changed on the recorder while the app was in the background. Then all its cameras open at once.
#[test]
#[ignore]
fn a_changed_password_is_tried_only_once() {
    let s = sim(18290, "cam.h264", &["--channels", "8", "--model", "CP-UNR-108F1", "--people"]);
    let c = open(18290);
    let cam = c["cam"].clone();
    std::thread::sleep(Duration::from_millis(10_500));
    pretend(18290, "password?another");
    let now = |op: &str, a: Value| -> Value { serde_json::from_str(&answer(op, &a.to_string())).unwrap() };
    std::thread::scope(|t| {
        for ch in c["channels"].as_array().unwrap() {
            t.spawn(|| assert_eq!(now("play", json!({"cam": cam, "profile": ch["streams"][1]["profile"]}))["kind"], "login"));
        }
        t.spawn(|| assert_eq!(now("members", json!({"cam": cam}))["kind"], "login"));
        t.spawn(|| assert_eq!(now("recordings", json!({"cam": cam, "channel": 1, "day": "2026-12-28"}))["kind"], "login"));
    });
    assert_eq!(s.refused(), 1, "ten questions at once, but only one wrong try");
    // Signing in with the new password works at once.
    let again = ask("connect", json!({"ip": "127.0.0.1", "xaddr": "https://127.0.0.1:18290/onvif/device_service", "user": "admin", "pass": "another", "trust": c["trust"]}));
    let v = ask("play", json!({"cam": again["cam"], "profile": c["channels"][3]["streams"][1]["profile"]}));
    ask("stop", json!({ "stream": v["stream"] }));
    assert_eq!(s.refused(), 1);
}

#[test]
#[ignore]
fn family_can_join_watch_and_be_removed() {
    let _s = sim(18240, "cam.h264", &["--channels", "4", "--model", "CP-UNR-104F1"]);
    let c = open(18240);
    let cam = c["cam"].clone();
    let people = || ask("members", json!({"cam": cam}));
    assert_eq!(people().as_array().unwrap().len(), 1);
    let door = ask("invite", json!({"cam": cam, "name": "Mom & Dad é", "profile": c["channels"][0]["streams"][0]["profile"]}));
    assert_eq!((&door["port"], &door["tls"], &door["rtsp"]), (&json!(18240), &json!(true), &json!(18241)));
    let user = door["user"].as_str().unwrap();
    assert!(user.starts_with("cm_momdad"), "{user}");

    // The owner makes a link, the family member reads it.
    let made = ask("make_link", json!({"name": "Recorder", "ip": "127.0.0.1", "port": 18240, "tls": true, "rtsp": 18241, "user": user, "pass": door["pass"], "to": "Mom", "trust": c["trust"], "cameras": [{"number": 2, "name": "Shop", "w": 1280, "h": 720}]}));
    let read = ask("read_link", json!({"link": made["link"]}));
    let pass = ask("open_link", json!({"link": made["link"], "code": made["code"]}));
    assert_eq!((&pass, read["cameras"][0]["name"].as_str()), (&door["pass"], Some("Shop")));
    assert!(read["trust"].as_str().unwrap().starts_with("18240 "), "the invite tells how the recorder looks");
    let path = read["cameras"][0]["small"].as_str().unwrap();
    let login = json!({"ip": read["ip"], "port": read["port"], "tls": read["tls"], "user": user, "pass": pass, "profile": path, "trust": read["trust"]});
    let mom = ask("join", login.clone());
    let s = ask("play", json!({"cam": mom["cam"], "profile": path, "sound": true}));
    check_video(&s, "h264", 30);
    assert_eq!(ask("recordings", json!({"cam": mom["cam"], "channel": 2, "day": "2026-12-28"})).as_array().unwrap().len(), 6);
    let old = ask("play", json!({"cam": mom["cam"], "profile": path, "channel": 2, "from": "2026-12-28 03:10:00"}));
    check_video(&old, "h264", 15);
    let no: Value = serde_json::from_str(&answer("invite", &json!({"cam": mom["cam"], "name": "x", "profile": path}).to_string())).unwrap();
    assert!(no["error"].is_string(), "a guest cannot invite others");

    let p = people();
    assert_eq!((&p[1]["name"], &p[1]["memo"], &p[1]["admin"]), (&json!(user), &json!("Mom & Dad é"), &json!(false)));

    ask("uninvite", json!({"cam": cam, "user": user}));
    assert_eq!(people().as_array().unwrap().len(), 1);
    let gone: Value = serde_json::from_str(&answer("join", &login.to_string())).unwrap();
    assert_eq!(gone["kind"], "login", "a removed person cannot come back");
}

#[test]
fn makes_a_qr_code() {
    let q = ask("qr", json!({"text": format!("https://example.org/join/#{}", "Ab3_".repeat(100))}));
    let n = q["size"].as_u64().unwrap() as usize;
    let dots = q["dots"].as_str().unwrap();
    assert_eq!(dots.len(), n * n);
    assert!(dots.starts_with("11111110"), "starts with the corner mark");
}

/// Older recorders accept each login question once.
#[test]
#[ignore]
fn strict_recorders_work_too() {
    let _s = sim(18270, "cam.h264", &["--strict", "--people", "--channels", "2", "--model", "CP-UNR-104F1"]);
    let c = open(18270);
    for _ in 0..3 {
        assert_eq!(ask("members", json!({"cam": c["cam"]})).as_array().unwrap().len(), 3);
    }
}

/// The recorder at home opens port 443 but never answers settings questions there. That must not cost 8 seconds.
#[test]
#[ignore]
fn a_door_that_never_answers_costs_little_time() {
    let _s = sim(18250, "cam.h264", &["--open-settings", "18252"]);
    let ask_in = |trust: &Value| {
        let t = std::time::Instant::now();
        let c = ask("connect", json!({"ip": "127.0.0.1", "xaddr": "http://127.0.0.1:18252/onvif/device_service", "user": "admin", "pass": "p@ss w/rd#1", "trust": trust}));
        (c, t.elapsed().as_millis())
    };
    let (c, first) = ask_in(&json!(""));
    let (again, second) = ask_in(&c["trust"]);
    println!("first {first} ms, then {second} ms");
    assert!(first < 4000 && second < 1500, "{first} ms, then {second} ms");
    assert!(c["trust"].as_str().unwrap().contains("door http 18252 /onvif/device_service") && again["trust"] == c["trust"]);
}

/// Another device at the same address, or somebody in between, must never get to see a login.
#[test]
#[ignore]
fn another_certificate_stops_the_login() {
    let d = std::env::var("SIM_DIR").unwrap();
    let trust = {
        let _s = sim(18260, "cam.h264", &[]);
        let c = open(18260);
        let s = ask("play", json!({"cam": c["cam"], "profile": c["channels"][0]["streams"][0]["profile"]}));
        ask("stop", json!({ "stream": s["stream"] }));
        s["trust"].clone()
    };
    assert_eq!(trust.as_str().unwrap().lines().count(), 3, "settings door, its certificate and the one of the video: {trust}");
    let connect = |xaddr: &str| -> Value {
        serde_json::from_str(&answer("connect", &json!({"ip": "127.0.0.1", "xaddr": xaddr, "user": "admin", "pass": "p@ss w/rd#1", "trust": trust}).to_string())).unwrap()
    };
    std::thread::sleep(std::time::Duration::from_millis(300));
    let _s = sim(18260, "cam.h264", &["--other-cert", &format!("{d}/cert2.pem"), &format!("{d}/key2.pem")]);
    let r = connect("https://127.0.0.1:18260/onvif/device_service");
    assert_eq!(r["kind"], "changed", "{r}");
    // Not even when an open door is offered instead.
    let r = connect("http://127.0.0.1:18260/onvif/device_service");
    assert_eq!(r["kind"], "changed", "{r}");
}
