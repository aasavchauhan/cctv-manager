//! Invites: a link that holds everything a family member needs, so that no server is involved.
//!
//! The link is `PAGE#<what everybody may read>.<the locked password>`. The code that opens it is told separately.
//! The first part is sealed too: changing one letter of it makes the code fail.
use crate::net::{random, Fail};
use crate::onvif::Res;
use crate::trust::Trust;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ring::{aead, pbkdf2};
use serde_json::{json, Value};
use std::net::Ipv4Addr;
use std::num::NonZeroU32;

/// The part after # never leaves the phone that opens the link, so the web page does not see it.
pub const PAGE: &str = "https://jason-bourne-gg.github.io/cctv-manager/join/#";

/// No 0 and O, no 1, I and L: they are hard to tell apart on the phone.
const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seat {
    /// The place on the recorder, from 1.
    pub number: u32,
    pub name: String,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Invite {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub tls: bool,
    pub rtsp: u16,
    pub user: String,
    /// Who it is for.
    pub to: String,
    pub cameras: Vec<Seat>,
    /// How the recorder looked to its owner, for `Trust::from_text`.
    pub trust: String,
    /// How long the code is.
    pub digits: usize,
    /// Everything before the locked password, exactly as it was sent.
    pub head: String,
    pub sealed: String,
}

pub fn pick(from: &[u8], n: usize) -> String {
    let fair = 256 / from.len() * from.len();
    let mut s = String::new();
    while s.len() < n {
        s.extend(random::<32>().iter().filter(|b| (**b as usize) < fair).take(n - s.len()).map(|b| from[*b as usize % from.len()] as char));
    }
    s
}

pub fn new_code() -> String {
    pick(LETTERS, 8)
}

/// Slow on purpose, so that trying all codes takes long.
fn key(code: &str, salt: &[u8], rounds: u32) -> aead::LessSafeKey {
    let mut k = [0u8; 32];
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, NonZeroU32::new(rounds).unwrap(), salt, code.as_bytes(), &mut k);
    aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, &k).expect("32 bytes"))
}

/// Shorter than text, because every letter makes the QR code harder to scan.
fn pack(mark: Option<String>) -> String {
    match mark {
        None => String::new(),
        Some(m) if m == "plain" => "-".into(),
        Some(m) => {
            let hex = m.trim_end_matches('?');
            let b: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect();
            B64.encode(b) + if m.ends_with('?') { "?" } else { "" }
        }
    }
}

fn unpack(s: &str) -> Option<String> {
    match s {
        "" => None,
        "-" => Some("plain".into()),
        s => {
            let b = B64.decode(s.trim_end_matches('?')).ok().filter(|b| b.len() == 32)?;
            Some(b.iter().map(|x| format!("{x:02x}")).collect::<String>() + if s.ends_with('?') { "?" } else { "" })
        }
    }
}

/// Only addresses inside a home or a VPN. A link from a stranger must not make the app call a server on the internet.
pub(crate) fn at_home(host: &str) -> bool {
    host.parse::<Ipv4Addr>().is_ok_and(|a| a.is_private() || a.is_loopback() || a.is_link_local() || (a.octets()[0] == 100 && a.octets()[1] & 0xC0 == 64))
}

impl Invite {
    pub fn link(&self, pass: &str, code: &str) -> String {
        let t = Trust::from_text(&self.trust);
        let (web, video) = (pack(t.mark(self.port)), pack(t.mark(self.rtsp)));
        let marks = json!([web, if video == web { "=" } else { &video }]);
        let open = B64.encode(json!({"v": 2, "n": self.name, "h": self.host, "p": self.port, "t": self.tls, "r": self.rtsp, "u": self.user, "m": self.to, "f": marks,
            "c": self.cameras.iter().map(|c| json!([c.number, c.name, c.w, c.h])).collect::<Vec<_>>()}).to_string());
        let (salt, iv) = (random::<16>(), random::<12>());
        let mut data = pass.as_bytes().to_vec();
        key(code, &salt, 600_000).seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(iv), aead::Aad::from(open.as_bytes()), &mut data).expect("short text");
        format!("{PAGE}{open}.{}", B64.encode([&salt[..], &iv, &data].concat()))
    }

    /// Find an invite in a link, or in a whole message around it.
    pub fn read(text: &str) -> Option<Invite> {
        // The message around the link may hold other # signs, such as "for house #2".
        let places = text.match_indices('#').map(|m| m.0 + 1).chain(text.match_indices("d=").map(|m| m.0 + 2)).take(20);
        places.filter_map(|at| Self::read_at(&text[at..])).next()
    }

    fn read_at(text: &str) -> Option<Invite> {
        let all: String = text.chars().take_while(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).take(20_000).collect();
        let (open, sealed) = all.split_once('.').unwrap_or((&all, ""));
        let o: Value = serde_json::from_slice(&B64.decode(open).ok()?).ok()?;
        let clean = |s: &str, most: usize| s.chars().filter(|c| !c.is_control()).take(most).collect::<String>();
        let s = |k: &str| o[k].as_str().map(|s| clean(s, 80));
        let n = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
        let names = o["c"].as_array()?;
        // The first version kept names, numbers and sizes apart.
        let first = o["v"] == 1;
        let cameras: Vec<Seat> = names.iter().take(64).enumerate().map(|(i, c)| {
            let (name, number, size) = if first { (c, &o["k"][i], (&o["s"][i][0], &o["s"][i][1])) } else { (&c[1], &c[0], (&c[2], &c[3])) };
            Some(Seat { number: n(number).filter(|x| (1..=256).contains(x))?, name: clean(name.as_str()?, 60), w: n(size.0)?.min(20_000), h: n(size.1)?.min(20_000) })
        }).collect::<Option<_>>()?;
        let (port, rtsp) = (u16::try_from(n(&o["p"])?).ok()?, u16::try_from(n(&o["r"])?).ok()?);
        let trust = Trust::default();
        let web = o["f"][0].as_str().unwrap_or("");
        let video = o["f"][1].as_str().map(|v| if v == "=" { web } else { v }).unwrap_or("");
        for (p, m) in [(port, web), (rtsp, video)] {
            if let Some(m) = unpack(m) {
                trust.remember(p, &m);
            }
        }
        let i = Invite { name: s("n")?, host: s("h")?, port, tls: o["t"].as_bool()?, rtsp, user: s("u")?, to: s("m").unwrap_or_default(), cameras, trust: trust.text(), digits: if first { 6 } else { 8 },
            sealed: if first { o["w"].as_str()?.into() } else { sealed.into() }, head: open.into() };
        // The user name goes into a header line of every request. The app itself only makes names like cm_mom7.
        let plain = |u: &str| !u.is_empty() && u.chars().all(|c| c.is_ascii_alphanumeric() || "_-.@".contains(c));
        Some(i).filter(|i| plain(&i.user) && !i.cameras.is_empty() && !i.sealed.is_empty() && at_home(&i.host))
    }

    /// Gives the password, or nothing when the code is wrong.
    pub fn open(&self, code: &str) -> Res<String> {
        let wrong = || Fail::Other("This code does not fit the invite. Please check it.".into());
        let b = B64.decode(self.sealed.trim_end_matches('=')).ok().filter(|b| b.len() > 28 + 16).ok_or_else(wrong)?;
        let first = self.digits == 6;
        let mut data = b[28..].to_vec();
        let aad = if first { &[][..] } else { self.head.as_bytes() };
        let nonce = aead::Nonce::try_assume_unique_for_key(&b[16..28]).map_err(|_| wrong())?;
        let code: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
        let out = key(&code, &b[..16], if first { 300_000 } else { 600_000 }).open_in_place(nonce, aead::Aad::from(aad), &mut data).map_err(|_| wrong())?;
        String::from_utf8(out.to_vec()).map_err(|_| wrong())
    }

    /// The video address of one camera, for `rtsp::dial`.
    pub fn profile(&self, number: u32, small: bool) -> String {
        format!("path:{}:/cam/realmonitor?channel={number}&subtype={}", self.rtsp, small as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Invite {
        let mark = "0f".repeat(32);
        Invite { name: "Shop & home".into(), host: "192.168.0.10".into(), port: 443, tls: true, rtsp: 554, user: "cm_mom7".into(), to: "Mom é".into(),
            cameras: vec![Seat { number: 1, name: "Gate".into(), w: 2560, h: 1440 }, Seat { number: 3, name: "Back yard".into(), w: 1920, h: 1080 }], trust: format!("443 {mark}\n554 {mark}"), digits: 8, ..Default::default() }
    }

    #[test]
    fn opens_only_with_the_code_and_only_unchanged() {
        let (i, code) = (sample(), new_code());
        assert_eq!(code.len(), 8);
        let link = i.link("Abcd-1234", &code);
        assert!(link.len() < 620, "{} letters", link.len());
        let r = Invite::read(&format!("Watch our cameras. Ask me for the code:\n{link}\nBye")).unwrap();
        assert_eq!(Invite { head: String::new(), sealed: String::new(), ..r.clone() }, i);
        assert_eq!(r.open(&format!("{} {}", code[..4].to_lowercase(), &code[4..])).unwrap(), "Abcd-1234");
        assert!(r.open("AAAAAAAA").is_err());
        assert_eq!(Invite::read(&link.replace(PAGE, "cctvmanager://join?d=")).unwrap(), r);
        assert_eq!(Invite::read(&format!("This invite is only for Mom #2, code d=5:\n{link}")).unwrap(), r);
        let trick = Invite { user: "cm_mom7\r\nX-More: 1".into(), to: "Mom\r\n".into(), ..sample() };
        assert_eq!(Invite::read(&trick.link("x", &code)), None, "a user name goes into a header line");
        // Somebody points the invite at another address.
        let (open, sealed) = link.strip_prefix(PAGE).unwrap().split_once('.').unwrap();
        let text = String::from_utf8(B64.decode(open).unwrap()).unwrap();
        let bent = |to: &str| Invite::read(&format!("#{}.{sealed}", B64.encode(text.replace("192.168.0.10", to))));
        assert!(bent("192.168.0.99").unwrap().open(&code).is_err());
        assert!(bent("8.8.8.8").is_none(), "nothing outside a home");
        assert_eq!(r.profile(3, true), "path:554:/cam/realmonitor?channel=3&subtype=1");
    }

    /// Made by version 1.0, with the code 123456.
    #[test]
    fn still_reads_the_first_version() {
        let salt = [7u8; 16];
        let mut data = b"Abcd".to_vec();
        key("123456", &salt, 300_000).seal_in_place_append_tag(aead::Nonce::assume_unique_for_key([9; 12]), aead::Aad::empty(), &mut data).unwrap();
        let o = json!({"v": 1, "n": "Recorder", "h": "10.0.0.5", "p": 443, "t": true, "r": 554, "u": "cm_a1", "w": B64.encode([&salt[..], &[9; 12], &data].concat()), "m": "Al", "k": [2], "c": ["Gate"], "s": [[1280, 720]]});
        let i = Invite::read(&format!("{PAGE}{}", B64.encode(o.to_string()))).unwrap();
        assert_eq!((i.digits, i.cameras[0].number, i.trust.as_str(), i.open("123456").unwrap().as_str()), (6, 2, "", "Abcd"));
    }

    #[test]
    fn nonsense_is_no_invite() {
        for t in ["", "#", "#abc", "https://example.org/#eyJ2IjoyfQ", "d=....", "#é"] {
            assert!(Invite::read(t).is_none(), "{t}");
        }
    }
}
