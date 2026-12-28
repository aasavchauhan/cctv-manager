//! Live video, recordings and photos.
//!
//! The app signs in to the camera itself and passes the stream to FFmpeg over a private local
//! connection. That way FFmpeg never sees the password, and encrypted-only cameras work too.
use crate::net::Fail;
use crate::onvif::Camera;
use crate::store::log;
use camcore::rtsp::{dial, relay, Flag};
use eframe::egui::{ColorImage, Context};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub fn ffmpeg() -> PathBuf {
    let near = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("ffmpeg.exe"))).filter(|p| p.exists());
    near.or_else(|| std::env::var_os("CAMMAN_FFMPEG").map(Into::into)).unwrap_or_else(|| "ffmpeg.exe".into())
}

/// `tracks` names what to ask the camera for. Extra tracks, like event data, are left alone.
fn start(input: &str, tracks: &str, args: &[&str], out: Stdio) -> io::Result<Child> {
    let mut c = Command::new(ffmpeg());
    c.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-rtsp_transport", "tcp", "-allowed_media_types", tracks, "-fflags", "nobuffer", "-flags", "low_delay",
            "-probesize", "1000000", "-analyzeduration", "1000000", "-i", input]);
    c.args(args).stdin(Stdio::null()).stdout(out).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // no console window
    let mut child = c.spawn()?;
    #[cfg(windows)]
    tie(&child);
    if let Some(e) = child.stderr.take() {
        std::thread::spawn(move || {
            use std::io::BufRead;
            // Only the first few lines: a damaged stream can repeat the same message forever.
            for (i, l) in io::BufReader::new(e).lines().map_while(Result::ok).enumerate() {
                if i < 5 {
                    log(&format!("ffmpeg: {l}"));
                }
            }
        });
    }
    Ok(child)
}

/// Windows ends this helper together with the app, also when the app crashes or is closed by force.
#[cfg(windows)]
fn tie(child: &Child) {
    use windows_sys::Win32::System::JobObjects::*;
    // The group closes when the app ends, because nobody else holds it.
    static GROUP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let group = *GROUP.get_or_init(|| unsafe {
        let g = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(g, JobObjectExtendedLimitInformation, &limits as *const _ as _, std::mem::size_of_val(&limits) as u32);
        g as usize
    });
    unsafe { AssignProcessToJobObject(group as _, std::os::windows::io::AsRawHandle::as_raw_handle(child) as _) };
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Connecting,
    Playing,
    Waiting(String),
    Refused,
}

struct Shared {
    frame: Mutex<Option<ColorImage>>,
    state: Mutex<State>,
}

pub struct Player {
    stop: Flag,
    shared: Arc<Shared>,
}

/// Size that fits inside `max` and keeps the shape. FFmpeg needs even numbers.
pub fn fit(w: u32, h: u32, max: (u32, u32)) -> (u32, u32) {
    let (w, h) = if w == 0 || h == 0 { (1280, 720) } else { (w, h) };
    let k = (max.0 as f32 / w as f32).min(max.1 as f32 / h as f32).min(1.0);
    let even = |x: u32| ((x as f32 * k / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}

impl Player {
    pub fn start(cam: Arc<Camera>, profile: String, size: (u32, u32), ctx: Context) -> Player {
        let stop: Flag = Default::default();
        let shared = Arc::new(Shared { frame: Mutex::new(None), state: Mutex::new(State::Connecting) });
        let (st, sh) = (stop.clone(), shared.clone());
        std::thread::spawn(move || {
            let set = |s: State| {
                *sh.state.lock().unwrap() = s;
                ctx.request_repaint();
            };
            let mut wait = 2;
            while !st.load(Relaxed) {
                let began = Instant::now();
                let r = play(&cam, &profile, size, &st, |img| {
                    *sh.frame.lock().unwrap() = Some(img);
                    set(State::Playing);
                });
                if st.load(Relaxed) {
                    return;
                }
                let why = match r {
                    Err(Fail::Login(_)) => {
                        // Never repeat a refused login: cameras lock the account after a few tries.
                        log(&format!("video {}: login refused", cam.host));
                        return set(State::Refused);
                    }
                    Err(e) => e.to_string(),
                    Ok(()) => "The video stopped.".into(),
                };
                log(&format!("video {}: {why}", cam.host));
                set(State::Waiting(format!("{why} Trying again...")));
                if began.elapsed() > Duration::from_secs(30) {
                    wait = 2;
                }
                let until = Instant::now() + Duration::from_secs(wait);
                while Instant::now() < until && !st.load(Relaxed) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                wait = (wait * 2).min(30);
            }
        });
        Player { stop, shared }
    }

    /// The newest picture, if one arrived since the last call.
    pub fn take(&self) -> Option<ColorImage> {
        self.shared.frame.lock().unwrap().take()
    }

    pub fn state(&self) -> State {
        self.shared.state.lock().unwrap().clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

fn play(cam: &Camera, profile: &str, (w, h): (u32, u32), stop: &Flag, mut show: impl FnMut(ColorImage)) -> Result<(), Fail> {
    let url = relay(dial(cam, profile)?, stop.clone())?;
    let scale = format!("scale={w}:{h}:flags=bilinear");
    let mut ff = start(&url, "video", &["-map", "0:v:0", "-an", "-sn", "-vf", &scale, "-fps_mode", "passthrough", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"], Stdio::piped())
        .map_err(|_| Fail::Other("ffmpeg.exe is missing from the app folder.".into()))?;
    let mut out = ff.stdout.take().expect("piped");
    let mut raw = vec![0u8; (w * h * 4) as usize];
    while !stop.load(Relaxed) && out.read_exact(&mut raw).is_ok() {
        show(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &raw));
    }
    let _ = ff.kill();
    let _ = ff.wait();
    Ok(())
}

/// Saves the camera's own full-quality video, with sound, without converting it.
pub struct Recorder {
    stop: Flag,
    pub since: Instant,
}

impl Recorder {
    pub fn start(cam: Arc<Camera>, profile: String, file: PathBuf, done: impl FnOnce(Result<PathBuf, String>) + Send + 'static) -> Recorder {
        let stop: Flag = Default::default();
        let (st, asked) = (stop.clone(), stop.clone());
        std::thread::spawn(move || {
            let name = file.to_string_lossy().to_string();
            let r = dial(&cam, &profile).and_then(|d| Ok(relay(d, st)?)).and_then(|url| {
                let mut ff = start(&url, "video+audio", &["-map", "0:v:0", "-map", "0:a:0?", "-c", "copy", "-f", "matroska", "-y", &name], Stdio::null())?;
                // When the relay closes, FFmpeg sees the end of the stream and finishes the file.
                let mut late = 0;
                while ff.try_wait()?.is_none() && late < 50 {
                    std::thread::sleep(Duration::from_millis(100));
                    late += asked.load(Relaxed) as u32;
                }
                let _ = ff.kill(); // only if it did not end by itself in 5 seconds
                let _ = ff.wait();
                Ok(())
            });
            let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
            done(match r {
                _ if size > 2000 => Ok(file),
                r => {
                    let _ = std::fs::remove_file(&file);
                    Err(r.err().map(|e| e.to_string()).unwrap_or("No video arrived from the camera.".into()))
                }
            });
        });
        Recorder { stop, since: Instant::now() }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Save one full-quality photo.
pub fn photo(cam: &Camera, profile: &str, file: &Path) -> Result<(), Fail> {
    let stop: Flag = Default::default();
    let url = relay(dial(cam, profile)?, stop.clone())?;
    let mut ff = start(&url, "video", &["-map", "0:v:0", "-frames:v", "1", "-q:v", "2", "-update", "1", "-y", &file.to_string_lossy()], Stdio::null())?;
    let end = Instant::now() + Duration::from_secs(15);
    while ff.try_wait()?.is_none() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    stop.store(true, Relaxed);
    let _ = ff.kill();
    let _ = ff.wait();
    if std::fs::metadata(file).map(|m| m.len()).unwrap_or(0) == 0 {
        let _ = std::fs::remove_file(file);
        return Err(Fail::Other("No picture arrived from the camera.".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_shape_when_scaling() {
        assert_eq!(fit(2560, 1440, (960, 960)), (960, 540));
        assert_eq!(fit(704, 576, (960, 960)), (704, 576));
        assert_eq!(fit(0, 0, (640, 640)), (640, 360));
    }

    /// Not a test by itself: the one below starts it as a second program that ends without cleaning up.
    #[test]
    #[ignore]
    fn leaves_a_helper_behind() {
        if std::env::var_os("LEAVE_A_HELPER").is_none() {
            return;
        }
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); // accepts, but never answers
        let child = start(&format!("rtsp://{}/x", silent.local_addr().unwrap()), "video", &["-f", "null", "-"], Stdio::null()).unwrap();
        println!("helper {}", child.id());
        std::thread::sleep(Duration::from_secs(1));
        std::process::exit(0);
    }

    #[cfg(windows)]
    #[test]
    #[ignore]
    fn helpers_end_with_the_app() {
        let out = Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--nocapture", "--exact", "video::tests::leaves_a_helper_behind"]).env("LEAVE_A_HELPER", "1").output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let id = text.split("helper ").nth(1).and_then(|t| t.split_whitespace().next()).expect(&text).to_string();
        let runs = || String::from_utf8_lossy(&Command::new("tasklist").args(["/nh", "/fi", &format!("PID eq {id}")]).output().unwrap().stdout).contains("ffmpeg");
        let end = Instant::now() + Duration::from_secs(5);
        while runs() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(!runs(), "FFmpeg {id} is still running");
    }
}
