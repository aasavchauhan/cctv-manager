//! What the app remembers about a device, so that another one cannot quietly take its place.
//!
//! Cameras make their own certificates, so nobody can vouch for them. The app therefore remembers the
//! certificate it saw at the first sign-in and refuses to log in when a later one is different.
//! It also remembers which door was encrypted, and never goes back to an open one.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Where the settings of a device are found.
#[derive(Clone, Debug, PartialEq)]
pub struct Door {
    pub tls: bool,
    pub port: u16,
    pub path: String,
}

#[derive(Default)]
struct Inner {
    door: Option<Door>,
    /// For each port: "plain", or the SHA-256 of its certificate. A "?" at the end means that this app
    /// cannot check signatures made with that certificate, because it is too old.
    marks: BTreeMap<u16, String>,
}

/// Shared by all connections to one device.
#[derive(Clone, Default)]
pub struct Trust(Arc<Mutex<Inner>>);

impl std::fmt::Debug for Trust {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}

impl Trust {
    /// Read what `text` wrote. Lines that make no sense are left out.
    pub fn from_text(t: &str) -> Trust {
        let mut i = Inner::default();
        for l in t.lines() {
            let w: Vec<&str> = l.splitn(4, ' ').collect();
            match w[..] {
                ["door", kind, port, path] if path.starts_with('/') => {
                    if let Ok(port) = port.parse() {
                        i.door = Some(Door { tls: kind != "http", port, path: path.into() });
                    }
                }
                [port, mark] if mark == "plain" || mark.trim_end_matches('?').len() == 64 => {
                    if let Ok(p) = port.parse() {
                        i.marks.insert(p, mark.into());
                    }
                }
                _ => {}
            }
        }
        Trust(Arc::new(Mutex::new(i)))
    }

    pub fn text(&self) -> String {
        let i = self.0.lock().unwrap();
        let door = i.door.iter().map(|d| format!("door {} {} {}", if d.tls { "https" } else { "http" }, d.port, d.path));
        door.chain(i.marks.iter().map(|(p, m)| format!("{p} {m}"))).collect::<Vec<_>>().join("\n")
    }

    pub fn door(&self) -> Option<Door> {
        self.0.lock().unwrap().door.clone()
    }

    pub(crate) fn set_door(&self, d: Door) {
        self.0.lock().unwrap().door = Some(d);
    }

    pub(crate) fn mark(&self, port: u16) -> Option<String> {
        self.0.lock().unwrap().marks.get(&port).cloned()
    }

    /// Only the first sight counts. Later ones never replace it.
    pub(crate) fn remember(&self, port: u16, mark: &str) {
        let mut i = self.0.lock().unwrap();
        let old = i.marks.entry(port).or_insert_with(|| mark.into());
        // The same certificate, and this time its signature could be checked. From now on it always has to pass.
        if old.strip_suffix('?') == Some(mark) {
            *old = mark.into();
        }
    }

    /// Whether this port was encrypted before. None: not seen yet.
    pub fn encrypted(&self, port: u16) -> Option<bool> {
        self.mark(port).map(|m| m != "plain")
    }

    /// Whether the device can prove that it is still the same one.
    pub fn sealed(&self) -> bool {
        self.sealed_port().is_some()
    }

    /// A port with a certificate, which proves that this is still the same device.
    pub(crate) fn sealed_port(&self) -> Option<u16> {
        self.0.lock().unwrap().marks.iter().find(|m| m.1 != "plain").map(|m| *m.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_first_certificate_only() {
        let t = Trust::from_text("");
        assert_eq!((t.encrypted(443), t.sealed_port()), (None, None));
        t.remember(554, "plain");
        t.remember(443, &"a".repeat(64));
        t.remember(443, &"b".repeat(64));
        t.set_door(Door { tls: true, port: 443, path: "/onvif/device_service".into() });
        assert_eq!(t.text(), format!("door https 443 /onvif/device_service\n443 {}\n554 plain", "a".repeat(64)));
        assert_eq!((t.encrypted(443), t.encrypted(554), t.sealed_port()), (Some(true), Some(false), Some(443)));
        assert_eq!(Trust::from_text(&t.text()).text(), t.text());
        // Once the signature was good, "cannot be checked" is no excuse any more. The other way round never happens.
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let t = Trust::from_text(&format!("443 {a}?"));
        t.remember(443, &b);
        t.remember(443, &format!("{a}?"));
        assert_eq!(t.text(), format!("443 {a}?"));
        t.remember(443, &a);
        t.remember(443, &format!("{a}?"));
        assert_eq!(t.text(), format!("443 {a}"));
        assert_eq!(Trust::from_text("door https x /a\n443 zz\nhello\n99999 plain").text(), "");
    }
}
