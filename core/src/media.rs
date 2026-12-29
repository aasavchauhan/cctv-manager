//! Reads video and sound from a camera as complete pictures, ready for a hardware decoder or a file.
use crate::net::Fail;
use crate::rtsp::{Dial, Flag};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    H264,
    H265,
    Aac,
    /// Phone-quality sound: A-law or mu-law.
    Alaw,
    Ulaw,
}

impl Kind {
    pub fn mime(self) -> &'static str {
        match self {
            Kind::H264 => "video/avc",
            Kind::H265 => "video/hevc",
            Kind::Aac => "audio/mp4a-latm",
            Kind::Alaw => "audio/g711-alaw",
            Kind::Ulaw => "audio/g711-mlaw",
        }
    }
    fn video(self) -> bool {
        matches!(self, Kind::H264 | Kind::H265)
    }
}

#[derive(Clone, Debug)]
pub struct Track {
    pub kind: Kind,
    pub clock: u32,
    pub channels: u32,
    /// What a decoder needs to know before the first picture.
    pub setup: Vec<u8>,
    control: String,
}

pub struct Sample {
    pub video: bool,
    pub key: bool,
    /// Time since the start, in microseconds.
    pub time: i64,
    pub data: Vec<u8>,
}

const START: [u8; 4] = [0, 0, 0, 1];

fn nal(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(&START);
    out.extend_from_slice(data);
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()).collect()
}

/// Read the camera's description of its tracks.
pub fn tracks(sdp: &str) -> Vec<Track> {
    let mut out = vec![];
    for part in sdp.split("\nm=").skip(1) {
        let mut first = part.lines().next().unwrap_or("").split_whitespace();
        let media = first.next().unwrap_or("");
        let Some(payload) = first.nth(2).and_then(|p| p.parse::<u8>().ok()) else { continue };
        let attr = |k: &str| part.lines().find_map(|l| l.trim().strip_prefix("a=")?.strip_prefix(k)).unwrap_or("").trim().to_string();
        let map = attr("rtpmap:").split_whitespace().nth(1).unwrap_or("").to_uppercase();
        let mut m = map.split('/');
        let (name, clock, channels) = (m.next().unwrap_or(""), m.next().and_then(|c| c.parse().ok()), m.next().and_then(|c| c.parse().ok()).unwrap_or(1));
        let kind = match (media, name, payload) {
            ("video", "H264", _) => Kind::H264,
            ("video", "H265" | "HEVC", _) => Kind::H265,
            ("audio", "MPEG4-GENERIC", _) => Kind::Aac,
            ("audio", "PCMA", _) | ("audio", "", 8) => Kind::Alaw,
            ("audio", "PCMU", _) | ("audio", "", 0) => Kind::Ulaw,
            _ => continue,
        };
        // A track the camera wants to receive, for talking back, is not something to play.
        if part.lines().any(|l| l.trim() == "a=sendonly") && media == "audio" && out.iter().any(|t: &Track| !t.kind.video()) {
            continue;
        }
        let fmtp = attr("fmtp:");
        let param = |k: &str| fmtp.split_once(' ').map(|x| x.1).unwrap_or("").split(';').find_map(|p| {
            let (a, b) = p.trim().split_once('=')?;
            a.eq_ignore_ascii_case(k).then(|| b.trim().to_string())
        }).unwrap_or_default();
        let mut setup = vec![];
        match kind {
            Kind::H264 => param("sprop-parameter-sets").split(',').filter_map(|s| B64.decode(s).ok()).filter(|n| !n.is_empty()).for_each(|n| nal(&mut setup, &n)),
            Kind::H265 => ["sprop-vps", "sprop-sps", "sprop-pps"].iter().flat_map(|k| param(k).split(',').filter_map(|s| B64.decode(s).ok()).collect::<Vec<_>>()).filter(|n| !n.is_empty()).for_each(|n| nal(&mut setup, &n)),
            Kind::Aac => setup = unhex(&param("config")),
            _ => {}
        }
        out.push(Track { kind, clock: clock.unwrap_or(if kind.video() { 90000 } else { 8000 }), channels, setup, control: attr("control:") });
    }
    out
}

/// Collects the pieces of one track into whole pictures.
struct Builder {
    kind: Kind,
    clock: i64,
    /// First and newest time stamp, counted on past the point where they wrap around.
    first: Option<i64>,
    last: i64,
    data: Vec<u8>,
    key: bool,
    stamp: Option<u32>,
    /// Newest decoder setup seen inside the stream.
    setup: Vec<(u8, Vec<u8>)>,
}

impl Builder {
    fn new(t: &Track) -> Builder {
        Builder { kind: t.kind, clock: t.clock.max(1) as i64, first: None, last: 0, data: vec![], key: false, stamp: None, setup: vec![] }
    }

    fn time(&mut self, stamp: u32) -> i64 {
        let t = match self.first {
            None => stamp as i64,
            Some(_) => self.last + stamp.wrapping_sub(self.last as u32) as i32 as i64,
        };
        self.last = t;
        (t - *self.first.get_or_insert(t)) * 1_000_000 / self.clock
    }

    fn add(&mut self, n: &[u8]) {
        let Some(h) = n.first() else { return };
        if self.data.len() + n.len() > MAX_PICTURE {
            // No real picture is this big. Leave it out and wait for the next one.
            (self.data, self.key) = (vec![], false);
            return;
        }
        let (key, setup) = match self.kind {
            Kind::H264 => (h & 31 == 5, matches!(h & 31, 7 | 8).then_some(h & 31)),
            _ => ((16..=21).contains(&(h >> 1 & 63)), (32..=34).contains(&(h >> 1 & 63)).then_some(h >> 1 & 63)),
        };
        self.key |= key;
        if let Some(k) = setup {
            match self.setup.iter_mut().find(|s| s.0 == k) {
                Some(s) => s.1 = n.to_vec(),
                None => self.setup.push((k, n.to_vec())),
            }
        }
        nal(&mut self.data, n);
    }

    fn flush(&mut self, out: &mut VecDeque<Sample>) {
        if let (false, Some(s)) = (self.data.is_empty(), self.stamp.take()) {
            let time = self.time(s);
            out.push_back(Sample { video: true, key: std::mem::take(&mut self.key), time, data: std::mem::take(&mut self.data) });
        }
    }

    /// Take one RTP packet.
    fn packet(&mut self, p: &[u8], out: &mut VecDeque<Sample>) -> Option<()> {
        let (b0, mark) = (*p.first()?, p.get(1)? & 0x80 != 0);
        let stamp = u32::from_be_bytes(p.get(4..8)?.try_into().ok()?);
        let mut at = 12 + (b0 & 15) as usize * 4;
        if b0 & 0x10 != 0 {
            at += 4 + u16::from_be_bytes(p.get(at + 2..at + 4)?.try_into().ok()?) as usize * 4;
        }
        let pad = if b0 & 0x20 != 0 { *p.last()? as usize } else { 0 };
        let d = p.get(at..p.len().checked_sub(pad)?)?;
        if !self.kind.video() {
            return self.sound(d, stamp, out);
        }
        if self.stamp.is_some_and(|s| s != stamp) {
            self.flush(out);
        }
        self.stamp = Some(stamp);
        let many = |mut d: &[u8], me: &mut Self| {
            while d.len() > 2 {
                let n = u16::from_be_bytes([d[0], d[1]]) as usize;
                let Some(x) = d.get(2..2 + n) else { break };
                me.add(x);
                d = &d[2 + n..];
            }
        };
        match (self.kind, *d.first()?) {
            (Kind::H264, h) if h & 31 == 24 => many(&d[1..], self),
            (Kind::H264, h) if h & 31 == 28 => {
                let f = *d.get(1)?;
                self.piece(f & 0x80 != 0, &[h & 0xe0 | f & 31], &d[2..]);
            }
            (Kind::H265, h) if h >> 1 & 63 == 48 => many(d.get(2..)?, self),
            (Kind::H265, h) if h >> 1 & 63 == 49 => {
                let f = *d.get(2)?;
                self.piece(f & 0x80 != 0, &[h & 0x81 | (f & 63) << 1, d[1]], &d[3..]);
            }
            _ => self.add(d),
        }
        if mark {
            self.flush(out);
        }
        Some(())
    }

    /// Part of a picture that was too big for one packet.
    fn piece(&mut self, first: bool, head: &[u8], rest: &[u8]) {
        if first {
            let mut n = head.to_vec();
            n.extend_from_slice(rest);
            self.add(&n);
        } else if self.data.len() + rest.len() > MAX_PICTURE {
            (self.data, self.key) = (vec![], false);
        } else if !self.data.is_empty() {
            self.data.extend_from_slice(rest);
        }
    }

    fn sound(&mut self, d: &[u8], stamp: u32, out: &mut VecDeque<Sample>) -> Option<()> {
        let time = self.time(stamp);
        if self.kind != Kind::Aac {
            out.push_back(Sample { video: false, key: true, time, data: d.to_vec() });
            return Some(());
        }
        let n = u16::from_be_bytes(d.get(..2)?.try_into().ok()?) as usize / 16;
        let mut at = 2 + n * 2;
        for i in 0..n {
            let size = (u16::from_be_bytes(d.get(2 + i * 2..4 + i * 2)?.try_into().ok()?) >> 3) as usize;
            out.push_back(Sample { video: false, key: true, time: time + i as i64 * 1024 * 1_000_000 / self.clock, data: d.get(at..at + size)?.to_vec() });
            at += size;
        }
        Some(())
    }
}

/// Limits, so that a broken or hostile camera cannot fill up the memory.
const MAX_PICTURE: usize = 8 << 20;
const MAX_ANSWER: usize = 64 << 10;
const MAX_WAITING: (usize, usize) = (2000, 64 << 20);

/// A playing stream. Call `next` again and again to get the pictures.
pub struct Session {
    d: Dial,
    pub video: Track,
    pub sound: Option<Track>,
    builders: Vec<(u8, Builder)>,
    ready: VecDeque<Sample>,
    buf: Vec<u8>,
    session: String,
    cseq: u32,
    alive: Instant,
    stop: Flag,
}

/// Ends a session from another thread right away.
pub struct Stopper(TcpStream, Flag);

impl Stopper {
    pub fn stop(&self) {
        self.1.store(true, Relaxed);
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

impl Session {
    pub fn open(mut d: Dial, with_sound: bool) -> Result<Session, Fail> {
        let all = tracks(&d.sdp);
        let video = all.iter().find(|t| t.kind.video()).cloned().ok_or_else(|| Fail::Unsupported("This camera sends a video format this app does not know.".into()))?;
        let sound = all.into_iter().find(|t| with_sound && !t.kind.video());
        let buf = std::mem::take(&mut d.left);
        d.conn.socket().set_read_timeout(Some(Duration::from_secs(12)))?;
        let mut s = Session { d, video: video.clone(), sound: sound.clone(), builders: vec![], ready: VecDeque::new(), buf, session: String::new(), cseq: 10, alive: Instant::now(), stop: Flag::default() };
        for (i, t) in [Some(video), sound].into_iter().flatten().enumerate() {
            let uri = if t.control.contains("://") { t.control.clone() } else if t.control.is_empty() || t.control == "*" { s.d.root.clone() } else { format!("{}/{}", s.d.root.trim_end_matches('/'), t.control) };
            let r = s.ask("SETUP", &uri, &format!("Transport: RTP/AVP/TCP;unicast;interleaved={}-{}\r\n", i * 2, i * 2 + 1));
            match r {
                Err(e) if i == 0 => return Err(e),
                Err(_) => {
                    s.sound = None; // watch without sound instead of not at all
                    continue;
                }
                Ok(h) => {
                    let get = |k: &str| h.iter().find(|x| x.0 == k).map(|x| x.1.clone()).unwrap_or_default();
                    s.session = get("session").split(';').next().unwrap_or("").to_string();
                    let ch = get("transport").split(';').find_map(|p| p.strip_prefix("interleaved=")?.split('-').next()?.parse().ok()).unwrap_or(i as u8 * 2);
                    s.builders.push((ch, Builder::new(&t)));
                }
            }
        }
        let root = s.d.root.clone();
        s.ask("PLAY", &root, "Range: npt=0.000-\r\n")?;
        // Some cameras only send the decoder setup inside the video.
        let end = Instant::now() + Duration::from_secs(8);
        while s.video.setup.is_empty() {
            if Instant::now() > end {
                return Err(Fail::Other("No picture arrived from the camera.".into()));
            }
            s.read()?;
            let b = &mut s.builders[0].1;
            if b.setup.len() >= if b.kind == Kind::H264 { 2 } else { 3 } {
                b.setup.sort_by_key(|x| x.0);
                b.setup.iter().for_each(|x| nal(&mut s.video.setup, &x.1));
            }
        }
        Ok(s)
    }

    pub fn stopper(&self) -> io::Result<Stopper> {
        Ok(Stopper(self.d.conn.socket().try_clone()?, self.stop.clone()))
    }

    fn send(&mut self, method: &str, uri: &str, extra: &str) -> io::Result<()> {
        self.cseq += 1;
        let session = if self.session.is_empty() { String::new() } else { format!("Session: {}\r\n", self.session) };
        let m = format!("{method} {uri} RTSP/1.0\r\nCSeq: {}\r\nUser-Agent: CctvManager\r\n{}{session}{extra}\r\n", self.cseq, self.d.auth(method, uri));
        self.d.conn.write_all(m.as_bytes())?;
        self.d.conn.flush()
    }

    /// Send a request and wait for its answer. Video that arrives in between is kept.
    fn ask(&mut self, method: &str, uri: &str, extra: &str) -> Result<Vec<(String, String)>, Fail> {
        self.send(method, uri, extra)?;
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            if let Some((status, head)) = self.read()? {
                if head.iter().any(|h| h.0 == "cseq" && h.1 != self.cseq.to_string()) {
                    continue;
                }
                return match status {
                    200 => Ok(head),
                    // The question before this one was answered, so the login is right, but not for this camera.
                    401 | 403 => Err(Fail::Unsupported("This login may not watch this camera.".into())),
                    s => {
                        crate::log(&format!("video: camera answered {s} to {method}"));
                        Err(Fail::Other("This camera is not sending a picture right now.".into()))
                    }
                };
            }
        }
        Err(Fail::Offline("The camera stopped answering.".into()))
    }

    fn more(&mut self) -> io::Result<()> {
        let mut t = [0u8; 65536];
        let n = loop {
            if self.stop.load(Relaxed) {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            match Read::read(&mut self.d.conn, &mut t) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                r => break r?,
            }
        };
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.buf.extend_from_slice(&t[..n]);
        Ok(())
    }

    /// Read one thing: a packet, which goes to its track, or an answer, which is returned.
    fn read(&mut self) -> io::Result<Option<(u16, Vec<(String, String)>)>> {
        loop {
            // Skip anything that is neither, such as line ends between messages.
            let skip = self.buf.iter().position(|b| *b == b'$' || *b == b'R').unwrap_or(self.buf.len());
            self.buf.drain(..skip);
            if self.buf.first() == Some(&b'$') && self.buf.len() >= 4 {
                let n = 4 + u16::from_be_bytes([self.buf[2], self.buf[3]]) as usize;
                if self.buf.len() >= n {
                    let ch = self.buf[1];
                    if let Some(b) = self.builders.iter_mut().find(|b| b.0 == ch) {
                        b.1.packet(&self.buf[4..n], &mut self.ready);
                    }
                    self.buf.drain(..n);
                    // Pictures pile up here while a question is open. Seconds of video fit; an endless flood does not.
                    if self.ready.len() > MAX_WAITING.0 || self.ready.len() > 8 && self.ready.iter().map(|s| s.data.len()).sum::<usize>() > MAX_WAITING.1 {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                    return Ok(None);
                }
            } else if let (Some(b'R'), Some(at)) = (self.buf.first(), self.buf.windows(4).position(|w| w == b"\r\n\r\n")) {
                let (status, head) = crate::net::split_head(&String::from_utf8_lossy(&self.buf[..at]));
                let body = head.iter().find(|h| h.0 == "content-length").and_then(|h| h.1.parse::<usize>().ok()).unwrap_or(0);
                if body > MAX_ANSWER {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                if self.buf.len() >= at + 4 + body {
                    self.buf.drain(..at + 4 + body);
                    return Ok(Some((status, head)));
                }
            }
            if self.buf.len() > 2 * MAX_ANSWER {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.more()?;
        }
    }

    /// The next picture or piece of sound. Waits for it.
    pub fn next(&mut self) -> Result<Sample, Fail> {
        loop {
            if let Some(s) = self.ready.pop_front() {
                return Ok(s);
            }
            if self.alive.elapsed() > Duration::from_secs(20) {
                self.alive = Instant::now();
                let root = self.d.root.clone();
                self.send("GET_PARAMETER", &root, "")?;
            }
            self.read()?;
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.stop.load(Relaxed) {
            let root = self.d.root.clone();
            let _ = self.send("TEARDOWN", &root, "");
        }
        let _ = self.d.conn.socket().shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Same time stamp, never an end: this used to grow until the phone closed the app.
    #[test]
    fn a_picture_that_never_ends_is_dropped() {
        let t = Track { kind: Kind::H264, clock: 90000, channels: 1, setup: vec![], control: String::new() };
        let (mut b, mut out) = (Builder::new(&t), VecDeque::new());
        let mut p = vec![0x80, 96, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0x41];
        p.resize(60_000, 7);
        let mut most = 0;
        for _ in 0..400 {
            b.packet(&p, &mut out);
            most = most.max(b.data.len());
        }
        assert!(most <= MAX_PICTURE + 60_000 && out.is_empty(), "{most}");
        // The next real picture is fine again.
        b.packet(&[0x80, 0x80 | 96, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0x65, 1, 2], &mut out);
        assert!(out.back().unwrap().key && out.back().unwrap().data.ends_with(&[0x65, 1, 2]));
    }

    #[test]
    fn reads_track_descriptions() {
        let sdp = "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\na=control:*\r\nm=video 0 RTP/AVP 98\r\na=control:trackID=0\r\na=rtpmap:98 H265/90000\r\na=fmtp:98 profile-id=1;sprop-sps=QgE=;sprop-pps=RAE=;sprop-vps=QAE=\r\nm=audio 0 RTP/AVP 97\r\na=control:trackID=1\r\na=rtpmap:97 MPEG4-GENERIC/16000\r\na=fmtp:97 streamtype=5;mode=AAC-hbr;config=1408;sizelength=13\r\nm=application 0 RTP/AVP 107\r\na=control:trackID=4\r\na=rtpmap:107 vnd.onvif.metadata/90000\r\nm=audio 0 RTP/AVP 8\r\na=control:trackID=5\r\na=rtpmap:8 PCMA/8000\r\na=sendonly\r\n";
        let t = tracks(sdp);
        assert_eq!(t.len(), 2, "event data and the talk-back track are not for playing");
        assert_eq!((t[0].kind, t[0].clock, t[0].control.as_str()), (Kind::H265, 90000, "trackID=0"));
        assert_eq!(t[0].setup, [0, 0, 0, 1, 0x40, 1, 0, 0, 0, 1, 0x42, 1, 0, 0, 0, 1, 0x44, 1], "VPS, SPS, PPS in this order");
        assert_eq!((t[1].kind, t[1].clock, t[1].setup.as_slice()), (Kind::Aac, 16000, &[0x14, 0x08][..]));
        assert_eq!(tracks("m=x\nm=audio 0 RTP/AVP 0\r\n")[0].kind, Kind::Ulaw);
    }

    fn rtp(stamp: u32, mark: bool, d: &[u8]) -> Vec<u8> {
        let mut p = vec![0x80, 98 | if mark { 0x80 } else { 0 }, 0, 1];
        p.extend(stamp.to_be_bytes());
        p.extend([0, 0, 0, 9]);
        p.extend(d);
        p
    }

    fn builder(kind: Kind, clock: u32) -> Builder {
        Builder::new(&Track { kind, clock, channels: 1, setup: vec![], control: String::new() })
    }

    #[test]
    fn joins_big_pictures_and_keeps_time_past_the_wrap() {
        let (mut b, mut out) = (builder(Kind::H265, 90000), VecDeque::new());
        let near = u32::MAX - 44999;
        for (first, end, x) in [(true, false, 1u8), (false, false, 2), (false, true, 3)] {
            b.packet(&rtp(near, end, &[49 << 1, 1, if first { 0x80 } else { 0 } | if end { 0x40 } else { 0 } | 19, x]), &mut out);
        }
        b.packet(&rtp(45000, true, &[1 << 1, 1, 7]), &mut out);
        let v: Vec<_> = out.iter().map(|s| (s.key, s.time, s.data.clone())).collect();
        assert_eq!(v, [(true, 0, vec![0, 0, 0, 1, 19 << 1, 1, 1, 2, 3]), (false, 1_000_000, vec![0, 0, 0, 1, 2, 1, 7])]);
    }

    #[test]
    fn splits_sound() {
        let (mut b, mut out) = (builder(Kind::Aac, 16000), VecDeque::new());
        b.packet(&rtp(5, true, &[0, 32, 0, 2 << 3, 0, 1 << 3, 9, 9, 8]), &mut out);
        assert_eq!(out.iter().map(|s| (s.time, s.data.clone())).collect::<Vec<_>>(), [(0, vec![9, 9]), (64000, vec![8])]);
    }

    #[test]
    fn damaged_packets_do_no_harm() {
        let mut out = VecDeque::new();
        for k in [Kind::H264, Kind::H265, Kind::Aac, Kind::Alaw] {
            let mut b = builder(k, 90000);
            for n in 0..40usize {
                for fill in [0u8, 0x1c, 0x18, 0x60, 0x62, 0xff] {
                    b.packet(&vec![fill; n], &mut out);
                    let mut p = rtp(n as u32, n % 2 == 0, &vec![fill; n]);
                    b.packet(&p, &mut out);
                    p[0] |= 0x30;
                    b.packet(&p, &mut out);
                }
            }
        }
    }
}
