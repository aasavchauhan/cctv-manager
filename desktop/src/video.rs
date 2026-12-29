//! Live video, recordings and photos.
//!
//! The app signs in to the camera itself and passes the stream to FFmpeg over a private local
//! connection. That way FFmpeg never sees the password, and encrypted-only cameras work too.
use crate::net::Fail;
use crate::onvif::Camera;
use crate::store::log;
use camcore::recordings;
use camcore::rtsp::{dial, dial_path, door, relay, Dial, Flag};
use eframe::egui::{ColorImage, Context};
use std::cell::{Cell, UnsafeCell};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Media::Audio::*;

/// Only the copy that came with the app, never one that happens to be on this PC. Test builds may name another one.
pub fn ffmpeg() -> PathBuf {
    let near = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("ffmpeg.exe"))).unwrap_or_default();
    if cfg!(any(debug_assertions, feature = "selftest")) && !near.exists() {
        return std::env::var_os("CAMMAN_FFMPEG").map(Into::into).unwrap_or(near);
    }
    near
}

/// Started from inside the zip file, Windows copies only the app itself and leaves the rest behind.
pub const MISSING: &str = "Video cannot play, because a part of the app is missing. Unpack the whole zip file first: right-click it and choose \"Extract all\". Then start CCTV Manager from the new folder.";
pub const BLOCKED: &str = "Video cannot start. Your antivirus program may have blocked the file ffmpeg.exe in the folder of this app.";

/// The device answers, but this place on it never shows anything. Often no camera is connected there.
const NOTHING: &str = "No picture from this camera. Check its power and its cable. If no camera is connected here, you can hide it in Live view, under Cameras.";

/// What to play: live video, or old video from a moment on.
#[derive(Clone)]
pub struct Source {
    pub cam: Arc<Camera>,
    pub profile: String,
    /// The place on the recorder, and a time like "2026-12-28 10:15:30".
    pub old: Option<(u32, String)>,
}

impl Source {
    fn dial(&self) -> Result<Dial, Fail> {
        let Some((number, from)) = &self.old else { return dial(&self.cam, &self.profile) };
        let path = recordings::address(*number, from).ok_or_else(|| Fail::Other("This time is not valid.".into()))?;
        // Old video comes from the same door as live video.
        dial_path(&self.cam, door(&self.cam, &self.profile)?.0, &path)
    }
    /// Recorders send old video as fast as they can. FFmpeg slows it down to the real speed.
    fn pace(&self) -> &'static [&'static str] {
        if self.old.is_some() { &["-re"] } else { &[] }
    }
}

/// What cameras really send. FFmpeg knows hundreds of other formats, and a mistake in one of them would be a way in for a bad camera.
/// These are the names of its decoders, so MP3 is there twice.
const FORMATS: &str = "h264,hevc,mjpeg,mpeg4,aac,aac_latm,pcm_alaw,pcm_mulaw,pcm_s16be,g722,g726,g726le,g723_1,opus,mp2,mp2float,mp3,mp3float";

/// `tracks` names what to ask the camera for. Extra tracks, like event data, are left alone.
fn start(input: &str, tracks: &str, pace: &[&str], args: &[&str], out: Stdio) -> Result<Child, Fail> {
    let mut c = Command::new(ffmpeg());
    c.args(pace).args(["-hide_banner", "-loglevel", "error", "-nostdin", "-rtsp_transport", "tcp", "-allowed_media_types", tracks, "-codec_whitelist", FORMATS, "-fflags", "nobuffer", "-flags", "low_delay",
            "-probesize", "1000000", "-analyzeduration", "1000000", "-i", input]);
    c.args(args).stdin(Stdio::null()).stdout(out).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // no console window
    let mut child = c.spawn().map_err(|e| {
        log(&format!("ffmpeg does not start: {e}"));
        Fail::Unsupported(if ffmpeg().exists() { BLOCKED } else { MISSING }.into())
    })?;
    #[cfg(windows)]
    tie(&child);
    if let Some(e) = child.stderr.take() {
        std::thread::spawn(move || {
            use std::io::BufRead;
            // Only the first few lines: a damaged stream can repeat the same message forever.
            for (i, l) in io::BufReader::new(e).lines().map_while(Result::ok).enumerate() {
                if i < 5 {
                    log(&format!("ffmpeg: {}", camcore::one_line(&l)));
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
    /// Leave the device alone until the user has looked: "login" or "changed".
    Refused(&'static str),
    /// Old video only.
    Ended,
    /// Trying again would not help.
    Failed(String),
}

struct Shared {
    frame: Mutex<Option<ColorImage>>,
    state: Mutex<State>,
    began: Mutex<Option<Instant>>,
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
    pub fn start(src: Source, size: (u32, u32), ctx: Context) -> Player {
        let stop: Flag = Default::default();
        let shared = Arc::new(Shared { frame: Mutex::new(None), state: Mutex::new(State::Connecting), began: Mutex::new(None) });
        let (st, sh) = (stop.clone(), shared.clone());
        std::thread::spawn(move || {
            let set = |s: State| {
                *sh.state.lock().unwrap() = s;
                ctx.request_repaint();
            };
            let (mut wait, mut vain) = (2, 0);
            while !st.load(Relaxed) {
                let began = Instant::now();
                let mut any = false;
                let r = play(&src, size, &st, |img| {
                    any = true;
                    sh.began.lock().unwrap().get_or_insert_with(Instant::now);
                    *sh.frame.lock().unwrap() = Some(img);
                    set(State::Playing);
                });
                if st.load(Relaxed) {
                    return;
                }
                let why = match r {
                    // Never repeat a refused login: cameras lock the account after a few tries.
                    Err(e @ (Fail::Login(_) | Fail::Changed(_))) => {
                        log(&format!("video {}: {e}", src.cam.host));
                        return set(State::Refused(if matches!(e, Fail::Login(_)) { "login" } else { "changed" }));
                    }
                    Err(Fail::Unsupported(why)) if why != BLOCKED => return set(State::Failed(why)),
                    Ok(()) if src.old.is_some() && any => return set(State::Ended),
                    Err(Fail::Other(_)) | Ok(()) if !any && vain >= 2 => NOTHING.into(),
                    Err(e) => e.to_string(),
                    Ok(()) => "The video stopped.".into(),
                };
                vain = if any { 0 } else { vain + 1 };
                log(&format!("video {}: {why}", src.cam.host));
                if src.old.is_some() {
                    return set(State::Failed(if why == "The video stopped." { "There is no video at this time.".into() } else { why }));
                }
                set(State::Waiting(if why == NOTHING { why.clone() } else { format!("{why} Trying again...") }));
                if began.elapsed() > Duration::from_secs(30) {
                    wait = 2;
                }
                let until = Instant::now() + Duration::from_secs(wait);
                while Instant::now() < until && !st.load(Relaxed) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                wait = if why == NOTHING { 60 } else { (wait * 2).min(30) };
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

    /// How long this has been playing.
    pub fn played(&self) -> f32 {
        self.shared.began.lock().unwrap().map(|b| b.elapsed().as_secs_f32()).unwrap_or(0.0)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

fn play(src: &Source, (w, h): (u32, u32), stop: &Flag, mut show: impl FnMut(ColorImage)) -> Result<(), Fail> {
    let url = relay(src.dial()?, stop.clone())?;
    let scale = format!("scale={w}:{h}:flags=bilinear");
    let mut ff = start(&url, "video", src.pace(), &["-map", "0:v:0", "-an", "-sn", "-vf", &scale, "-fps_mode", "passthrough", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"], Stdio::piped())?;
    let mut out = ff.stdout.take().expect("piped");
    let mut raw = vec![0u8; (w * h * 4) as usize];
    while !stop.load(Relaxed) && out.read_exact(&mut raw).is_ok() {
        // Video has no see-through parts, so this is the same picture with less work.
        show(ColorImage::from_rgba_premultiplied([w as usize, h as usize], &raw));
    }
    let _ = ff.kill();
    let _ = ff.wait();
    Ok(())
}

/// The sound of one camera, over a connection of its own. That way sound can never hold up the picture.
pub struct Sound {
    stop: Flag,
    /// It ended by itself: this camera has no sound, or this PC has no speakers.
    pub silent: Flag,
    /// Something else went wrong.
    pub why: Arc<OnceLock<String>>,
}

/// 40 milliseconds: 16000 samples a second, 2 bytes each.
const PIECE: usize = 1280;

impl Sound {
    pub fn start(src: Source, ctx: Context) -> Sound {
        let s = Sound { stop: Default::default(), silent: Default::default(), why: Default::default() };
        let (stop, silent, why) = (s.stop.clone(), s.silent.clone(), s.why.clone());
        std::thread::spawn(move || {
            let r = src.dial().and_then(|d| Ok(relay(d, stop.clone())?)).and_then(|url| {
                let mut ff = start(&url, "audio", src.pace(), &["-map", "0:a:0", "-vn", "-sn", "-f", "s16le", "-ac", "1", "-ar", "16000", "pipe:1"], Stdio::piped())?;
                let (mut out, mut piece) = (ff.stdout.take().expect("piped"), [0u8; PIECE]);
                let speaker = Speaker::open();
                while let (Some(s), false) = (&speaker, stop.load(Relaxed)) {
                    if out.read_exact(&mut piece).is_err() {
                        break;
                    }
                    s.play(&piece, src.old.is_some());
                }
                let _ = ff.kill();
                let _ = ff.wait();
                Ok(())
            });
            if let Err(e) = r {
                log(&format!("sound: {e}"));
                let _ = why.set(e.to_string());
            }
            if !stop.load(Relaxed) {
                silent.store(true, Relaxed);
                ctx.request_repaint();
            }
        });
        s
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Windows' own simple way to play sound.
struct Speaker {
    h: HWAVEOUT,
    /// Twelve pieces: half a second at most, so that sound stays close to the picture.
    queue: Vec<Box<UnsafeCell<(WAVEHDR, [u8; PIECE])>>>,
    next: Cell<usize>,
}

impl Speaker {
    fn open() -> Option<Speaker> {
        let f = WAVEFORMATEX { wFormatTag: 1, nChannels: 1, nSamplesPerSec: 16000, nAvgBytesPerSec: 32000, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        let mut h: HWAVEOUT = std::ptr::null_mut();
        if unsafe { waveOutOpen(&mut h, WAVE_MAPPER, &f, 0, 0, CALLBACK_NULL) } != 0 {
            return None;
        }
        let size = std::mem::size_of::<WAVEHDR>() as u32;
        let queue: Vec<_> = (0..12).map(|_| Box::new(UnsafeCell::new((unsafe { std::mem::zeroed::<WAVEHDR>() }, [0u8; PIECE])))).collect();
        for b in &queue {
            // The boxes stay where they are until `drop` has taken them back from Windows.
            unsafe {
                let b = &mut *b.get();
                (b.0.lpData, b.0.dwBufferLength) = (b.1.as_mut_ptr(), PIECE as u32);
                waveOutPrepareHeader(h, &mut b.0, size);
            }
        }
        Some(Speaker { h, queue, next: Cell::new(0) })
    }

    /// `wait`: old video must not lose anything. Live sound that comes too late is left out instead.
    fn play(&self, piece: &[u8; PIECE], wait: bool) {
        let b = self.queue[self.next.get()].get();
        unsafe {
            // Windows changes this from its own thread.
            let busy = || std::ptr::read_volatile(&raw const (*b).0.dwFlags) & WHDR_INQUEUE != 0;
            for _ in 0..200 {
                if !busy() {
                    break;
                }
                if !wait {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            if busy() {
                return;
            }
            (*b).1.copy_from_slice(piece);
            waveOutWrite(self.h, &raw mut (*b).0, std::mem::size_of::<WAVEHDR>() as u32);
        }
        self.next.set((self.next.get() + 1) % self.queue.len());
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        unsafe {
            waveOutReset(self.h);
            for b in &self.queue {
                waveOutUnprepareHeader(self.h, &raw mut (*b.get()).0, std::mem::size_of::<WAVEHDR>() as u32);
            }
            waveOutClose(self.h);
        }
    }
}

/// Saves the camera's own full-quality video, with sound, without converting it.
pub struct Recorder {
    stop: Flag,
    pub since: Instant,
    pub file: PathBuf,
}

impl Recorder {
    pub fn start(cam: Arc<Camera>, profile: String, file: PathBuf, done: impl FnOnce(Result<PathBuf, String>) + Send + 'static) -> Recorder {
        let stop: Flag = Default::default();
        let (st, asked, to) = (stop.clone(), stop.clone(), file.clone());
        std::thread::spawn(move || {
            let name = file.to_string_lossy().to_string();
            // Some cameras give only a few videos at the same time. A photo that is being taken frees its place soon.
            let mut line = dial(&cam, &profile);
            for _ in 0..2 {
                if !matches!(line, Err(Fail::Offline(_))) || asked.load(Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_secs(2));
                line = dial(&cam, &profile);
            }
            let r = line.and_then(|d| Ok(relay(d, st)?)).and_then(|url| {
                let mut ff = start(&url, "video+audio", &[], &["-map", "0:v:0", "-map", "0:a:0?", "-c", "copy", "-f", "matroska", "-y", &name], Stdio::null())?;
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
        Recorder { stop, since: Instant::now(), file: to }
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
    let mut ff = start(&url, "video", &[], &["-map", "0:v:0", "-frames:v", "1", "-q:v", "2", "-update", "1", "-y", &file.to_string_lossy()], Stdio::null())?;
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
        let child = start(&format!("rtsp://{}/x", silent.local_addr().unwrap()), "video", &[], &["-f", "null", "-"], Stdio::null()).unwrap();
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
