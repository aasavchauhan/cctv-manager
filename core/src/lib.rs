//! Everything that talks to cameras. No screens in here.
pub mod family;
pub mod find;
pub mod media;
pub mod net;
pub mod onvif;
pub mod recordings;
pub mod rtsp;
pub mod xml;

use std::sync::OnceLock;

static LOG: OnceLock<fn(&str)> = OnceLock::new();

/// Tell the core where problems should be written down.
pub fn set_log(f: fn(&str)) {
    let _ = LOG.set(f);
}

pub(crate) fn log(line: &str) {
    if let Some(f) = LOG.get() {
        f(line);
    }
}
