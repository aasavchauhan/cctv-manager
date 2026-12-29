//! Saved devices and options. Windows encrypts the passwords for this user account only.
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Saved {
    pub name: String,
    pub ip: String,
    pub mac: String,
    pub brand: String,
    pub model: String,
    pub xaddr: String,
    pub user: String,
    /// Encrypted by Windows.
    pub secret: String,
    /// Wi-Fi name the device was last found on.
    pub network: String,
    /// How the device looked at the first sign-in, see camcore::trust.
    pub trust: String,
    /// The names of the cameras, from the recorder.
    pub titles: Vec<String>,
    /// Joined with an invite: may watch, but not change anything.
    pub guest: bool,
    pub port: u16,
    pub tls: bool,
    pub seats: Vec<Seat>,
}

/// One camera from an invite.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Seat {
    pub number: u32,
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub main: String,
    pub small: String,
}

/// Someone this PC has invited. The login is kept, so that the invite can be shown again.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Person {
    pub device: String,
    pub user: String,
    pub name: String,
    /// Encrypted by Windows: password, video port and code.
    pub secret: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Data {
    pub devices: Vec<Saved>,
    /// Live view choices, by "device/channel".
    pub shown: BTreeMap<String, bool>,
    pub folder: Option<PathBuf>,
    /// 0: like Windows, 1: light, 2: dark.
    pub look: u8,
    /// Only used to say hello.
    pub me: String,
    pub people: Vec<Person>,
    /// The saved cameras were there, but could not be read.
    #[serde(skip)]
    pub damaged: bool,
}

/// Two open copies would write over each other's settings. The first one holds this file until it ends, also when it crashes.
/// None: another copy is open.
pub fn only_one() -> Option<Option<std::fs::File>> {
    use std::os::windows::fs::OpenOptionsExt;
    const IN_USE: i32 = 32;
    match std::fs::OpenOptions::new().create(true).truncate(false).write(true).share_mode(0).open(dir().join("open.lock")) {
        Ok(f) => Some(Some(f)),
        Err(e) if e.raw_os_error() == Some(IN_USE) => None,
        Err(_) => Some(None),
    }
}

pub fn dir() -> PathBuf {
    let d = std::env::var_os("CAMMAN_DATA").map(PathBuf::from)
        .unwrap_or_else(|| home(&PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())));
    let _ = std::fs::create_dir_all(&d);
    d
}

impl Data {
    pub fn load() -> Data {
        let file = dir().join("settings.json");
        let read = std::fs::read(&file);
        if read.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            return Data::default(); // the first start
        }
        read.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| {
            log("settings file could not be read; it was kept as settings.broken.json");
            let _ = std::fs::rename(&file, dir().join("settings.broken.json"));
            Data { damaged: true, ..Data::default() }
        })
    }

    /// Written to a second file first, so a power cut cannot leave half a file. False: it did not work.
    pub fn save(&self) -> bool {
        let (file, tmp) = (dir().join("settings.json"), dir().join("settings.tmp"));
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(serde_json::to_string_pretty(self)?.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, &file)
        };
        let r = write();
        if let Err(e) = &r {
            log(&format!("settings were not saved: {e}"));
        }
        r.is_ok()
    }

    pub fn folder(&self) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Videos").join("CCTV Manager"))
    }
}

pub fn log(line: &str) {
    let file = dir().join("log.txt");
    if std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0) > 500_000 {
        let _ = std::fs::rename(&file, dir().join("log.old.txt"));
    }
    let (y, mo, d, h, mi, s) = crate::onvif::date(crate::onvif::now());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        // In one piece, because several threads write here.
        let _ = f.write_all(format!("{y}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02} UTC  {line}\n").as_bytes());
    }
}

fn dpapi(data: &[u8], lock: bool) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let src = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    let (n, m) = (std::ptr::null(), std::ptr::null_mut());
    unsafe {
        let ok = if lock {
            CryptProtectData(&src, n, n.cast(), n.cast(), n.cast(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&src, m, n.cast(), n.cast(), n.cast(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 {
            return None;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Some(v)
    }
}

pub fn protect(s: &str) -> String {
    if s.is_empty() { String::new() } else { dpapi(s.as_bytes(), true).map(|v| B64.encode(v)).unwrap_or_default() }
}

pub fn unprotect(s: &str) -> String {
    B64.decode(s).ok().filter(|v| !v.is_empty()).and_then(|v| dpapi(&v, false)).and_then(|v| String::from_utf8(v).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn passwords_are_locked_and_unlocked() {
        let s = super::protect("p@ss wörd/#1");
        assert!(!s.is_empty() && !s.contains("p@ss"));
        assert_eq!(super::unprotect(&s), "p@ss wörd/#1");
        assert_eq!(super::unprotect("not real"), "");
        assert_eq!(super::protect(""), "");
    }
}

/// The folder for settings. The app had another name before; its folder moves along, with the saved cameras in it.
fn home(base: &std::path::Path) -> PathBuf {
    let (new, old) = (base.join("CctvManager"), base.join("CameraManager"));
    if !new.exists() && old.exists() && std::fs::rename(&old, &new).is_err() {
        return old; // the old app is still open
    }
    new
}

#[test]
fn saved_cameras_move_to_the_new_name() {
    let base = std::env::temp_dir().join(format!("cctv-home-{}", std::process::id()));
    std::fs::create_dir_all(base.join("CameraManager")).unwrap();
    std::fs::write(base.join("CameraManager").join("x"), "1").unwrap();
    assert_eq!(std::fs::read_to_string(home(&base).join("x")).unwrap(), "1");
    assert!(!base.join("CameraManager").exists());
    std::fs::remove_dir_all(&base).unwrap();
}
