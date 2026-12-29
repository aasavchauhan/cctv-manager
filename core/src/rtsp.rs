//! Signed-in video connections (RTSP), plain or encrypted, and a private local relay for players.
use crate::log;
use crate::net::{digest, random, read_reply, Conn, Fail};
use crate::onvif::{Camera, For};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub type Flag = Arc<AtomicBool>;

/// A signed-in video connection that is ready to be relayed.
pub struct Dial {
    pub(crate) conn: Conn,
    pub(crate) url: String,
    ask: String,
    user: String,
    pass: String,
    /// What the camera says about its video and sound.
    pub(crate) sdp: String,
    /// Where the tracks are found, when it is not the address itself.
    pub(crate) root: String,
    pub(crate) left: Vec<u8>,
}

impl Dial {
    /// The login line for one request.
    pub(crate) fn auth(&self, method: &str, uri: &str) -> String {
        if self.ask.is_empty() { String::new() } else { format!("Authorization: {}\r\n", digest(&self.ask, method, uri, &self.user, &self.pass)) }
    }
}

/// Invites carry the video address itself, as "path:554:/cam/realmonitor?channel=1&subtype=0".
pub fn direct(profile: &str) -> Option<(u16, &str)> {
    let (port, path) = profile.strip_prefix("path:")?.split_once(':')?;
    Some((port.parse().ok()?, path)).filter(|p| p.1.starts_with('/'))
}

/// Port and path of the video.
pub fn door(cam: &Camera, profile: &str) -> Result<(u16, String), Fail> {
    if profile.is_empty() {
        return Ok((554, String::new()));
    }
    match direct(profile) {
        Some((port, path)) => Ok((port, path.into())),
        None => cam.stream(profile),
    }
}

pub fn dial(cam: &Camera, profile: &str) -> Result<Dial, Fail> {
    let (port, path) = door(cam, profile)?;
    let r = dial_path(cam, port, &path);
    // The address may be an old one, from before a change on the camera.
    if matches!(r, Err(Fail::Other(_) | Fail::Offline(_))) {
        cam.forget_stream(profile);
    }
    r
}

pub fn dial_path(cam: &Camera, port: u16, path: &str) -> Result<Dial, Fail> {
    cam.careful(For::Video, || try_doors(cam, port, path))
}

fn try_doors(cam: &Camera, port: u16, path: &str) -> Result<Dial, Fail> {
    let mut last = Fail::Offline("No video connection to this camera.".into());
    // Encrypted first, and only encrypted once that has worked.
    let order: &[bool] = match cam.trust.encrypted(port) { Some(true) => &[true], Some(false) => &[false], None => &[true, false] };
    for tls in order {
        match dial_on(cam, port, path, *tls) {
            Err(e @ Fail::Offline(_)) => last = e,
            r => {
                if !tls && r.is_ok() {
                    cam.trust.remember(port, "plain");
                }
                return r;
            }
        }
    }
    Err(last)
}

fn dial_on(cam: &Camera, port: u16, path: &str, tls: bool) -> Result<Dial, Fail> {
    let first = tls && cam.trust.encrypted(port).is_none();
    let wait = Duration::from_secs(6);
    let mut conn = Conn::to(&cam.trust, &cam.host, port, tls, if first { Duration::from_millis(2500) } else { wait })?;
    let url = format!("rtsp://{}:{port}{path}", cam.host);
    let (user, pass) = cam.login();
    let mut buf = vec![];
    let ask = |conn: &mut Conn, buf: &mut Vec<u8>, n: u8, auth: String| -> io::Result<_> {
        conn.write_all(format!("DESCRIBE {url} RTSP/1.0\r\nCSeq: {n}\r\nAccept: application/sdp\r\nUser-Agent: CctvManager\r\n{auth}\r\n").as_bytes())?;
        conn.flush()?;
        read_reply(conn, buf, wait)
    };
    let mut r = ask(&mut conn, &mut buf, 1, String::new())?;
    let q = r.challenge().unwrap_or("").to_string();
    if r.status == 401 && !q.is_empty() {
        let a = format!("Authorization: {}\r\n", digest(&q, "DESCRIBE", &url, user, pass));
        r = ask(&mut conn, &mut buf, 2, a)?;
    }
    match r.status {
        200 => {
            let root = r.header("content-base").or(r.header("content-location")).unwrap_or(&url).to_string();
            Ok(Dial { conn, root, sdp: String::from_utf8_lossy(&r.body).into(), left: buf, url, ask: q, user: user.into(), pass: pass.into() })
        }
        401 => Err(Fail::Login("The camera refused this login.".into())),
        // The login is right, but not for this camera. The others go on.
        403 => Err(Fail::Unsupported("This login may not watch this camera.".into())),
        s => {
            crate::log(&format!("video: answered {s}"));
            Err(Fail::Other("There is no video to show here.".into()))
        }
    }
}

fn patient<T>(stop: &AtomicBool, end: Instant, mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match f() {
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                if stop.load(Relaxed) || Instant::now() > end {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            r => return r,
        }
    }
}

fn send_all(out: &mut impl Write, mut data: &[u8], stop: &AtomicBool) -> io::Result<()> {
    let end = Instant::now() + Duration::from_secs(10);
    while !data.is_empty() {
        let n = patient(stop, end, || out.write(data))?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        data = &data[n..];
    }
    patient(stop, end, || out.flush())
}

/// Take one whole message FFmpeg sent (an RTSP request, or a '$' status packet) out of `buf`.
fn next_message(buf: &mut Vec<u8>) -> Option<Vec<u8>> {
    if buf.first() == Some(&b'$') {
        let n = 4 + u16::from_be_bytes([*buf.get(2)?, *buf.get(3)?]) as usize;
        return (buf.len() >= n).then(|| buf.drain(..n).collect());
    }
    let n = buf.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let head = String::from_utf8_lossy(&buf[..n]).to_lowercase();
    let body = head.split("\r\n").find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
    (buf.len() >= n + body).then(|| buf.drain(..n + body).collect())
}

/// The status line, when the camera refused a request.
fn refusal(data: &[u8]) -> Option<String> {
    let line = data.strip_prefix(b"RTSP/1.0 ")?.split(|b| *b == b'\r').next()?;
    (line.first()? >= &b'3').then(|| String::from_utf8_lossy(line).into())
}

/// Take one whole answer of the camera out of `buf` and write it down again cleanly. FFmpeg reads loosely, and it follows a
/// "moved" answer to any address, so until the video starts it only gets to see what this function understood.
fn clean_answer(buf: &mut Vec<u8>) -> Result<Option<Vec<u8>>, String> {
    let odd = || "an answer that makes no sense".to_string();
    if buf.first() == Some(&b'$') {
        return Ok(next_message(buf));
    }
    let Some(n) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if buf.len() > 65536 { Err(odd()) } else { Ok(None) };
    };
    let head = String::from_utf8_lossy(&buf[..n]).to_string();
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut w = first.splitn(3, ' ');
    let (kind, code, why) = (w.next().unwrap_or(""), w.next().unwrap_or(""), w.next().unwrap_or(""));
    if !kind.starts_with("RTSP/1.") || code.len() != 3 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(odd());
    }
    if code.starts_with('3') {
        return Err(format!("\"{code}\", which leads to another address"));
    }
    let plain = |s: &str| s.chars().filter(|c| !c.is_control()).collect::<String>();
    let (mut out, mut size) = (format!("RTSP/1.0 {code} {}\r\n", plain(why)), None);
    for l in lines {
        let Some((k, v)) = l.split_once(':') else { return Err(odd()) };
        if !k.trim().eq_ignore_ascii_case("content-length") {
            out += &format!("{}:{}\r\n", plain(k), plain(v));
        } else if size.replace(v.trim().parse::<usize>().map_err(|_| odd())?).is_some() {
            return Err(odd());
        }
    }
    let size = size.unwrap_or(0);
    if size > 1 << 20 {
        return Err(odd());
    }
    if buf.len() < n + 4 + size {
        return Ok(None);
    }
    if size > 0 {
        out += &format!("Content-Length: {size}\r\n");
    }
    let body: Vec<u8> = buf.drain(..n + 4 + size).skip(n + 4).collect();
    Ok(Some([out.as_bytes(), b"\r\n", &body].concat()))
}

/// The answer to FFmpeg's question what there is to see. The app asked that already, and some recorders refuse to say it twice on one connection.
fn described(msg: &[u8], d: &Dial) -> Vec<u8> {
    let text = String::from_utf8_lossy(msg).to_string();
    let n = text.split("\r\n").filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case("cseq")).and_then(|(_, v)| v.trim().parse::<u32>().ok()).unwrap_or(0);
    let root: String = d.root.chars().filter(|c| !c.is_control()).collect();
    format!("RTSP/1.0 200 OK\r\nCSeq: {n}\r\nContent-Base: {root}\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{}", d.sdp.len(), d.sdp).into_bytes()
}

/// Put the real address and the login into a request from FFmpeg.
fn sign(msg: Vec<u8>, local: &str, d: &Dial) -> Option<Vec<u8>> {
    if msg.first() == Some(&b'$') {
        return Some(msg);
    }
    let text = String::from_utf8(msg).ok()?;
    let (line, rest) = text.split_once("\r\n")?;
    let mut p = line.split(' ');
    let (method, uri) = (p.next()?, p.next()?);
    let uri = if uri == "*" { d.url.clone() } else if let Some(tail) = uri.strip_prefix(local) { format!("{}{tail}", d.url) } else { uri.to_string() };
    let auth = d.auth(method, &uri);
    Some(format!("{method} {uri} RTSP/1.0\r\n{auth}{rest}").into_bytes())
}

/// Start passing a stream through. Returns the local address for FFmpeg.
pub fn relay(mut d: Dial, stop: Flag) -> io::Result<String> {
    let l = TcpListener::bind(("127.0.0.1", 0))?;
    let key: String = random::<16>().iter().map(|b| format!("{b:02x}")).collect();
    let local = format!("rtsp://127.0.0.1:{}/{key}", l.local_addr()?.port());
    let url = local.clone();
    l.set_nonblocking(true)?;
    std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(10);
        let Ok((mut ff, _)) = patient(&stop, end, || l.accept()) else { return };
        drop(l);
        let _ = ff.set_nonblocking(true);
        let _ = ff.set_nodelay(true);
        let _ = d.conn.socket().set_nonblocking(true);
        if let Err(e) = pump(&mut ff, &mut d, &local, &key, &stop) {
            if !stop.load(Relaxed) {
                log(&format!("video: connection ended: {e}"));
            }
        }
        let _ = ff.shutdown(std::net::Shutdown::Both);
    });
    Ok(url)
}

fn pump(ff: &mut TcpStream, d: &mut Dial, local: &str, key: &str, stop: &AtomicBool) -> io::Result<()> {
    let (mut inbox, mut chunk, mut trusted) = (vec![], vec![0u8; 128 * 1024], false);
    let (mut heard, mut asked) = (Instant::now(), String::new());
    let (mut answers, mut playing) = (vec![], false);
    while !stop.load(Relaxed) {
        let mut idle = true;
        match d.conn.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                (idle, heard) = (false, Instant::now());
                if playing {
                    if let Some(why) = refusal(&chunk[..n]) {
                        log(&format!("video: camera answered \"{}\" to {asked}", why));
                    }
                    send_all(ff, &chunk[..n], stop)?;
                    continue;
                }
                answers.extend_from_slice(&chunk[..n]);
                loop {
                    match clean_answer(&mut answers) {
                        Ok(None) => break,
                        Ok(Some(m)) => {
                            if let Some(why) = refusal(&m) {
                                log(&format!("video: camera answered \"{}\" to {asked}", why));
                            }
                            send_all(ff, &m, stop)?;
                        }
                        Err(why) => {
                            log(&format!("video: stopped, the camera gave {}", why));
                            return Ok(());
                        }
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
        match ff.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                idle = false;
                inbox.extend_from_slice(&chunk[..n]);
                while let Some(m) = next_message(&mut inbox) {
                    // Only the FFmpeg this app started knows the key.
                    if !trusted && !String::from_utf8_lossy(&m).contains(key) {
                        return Ok(());
                    }
                    trusted = true;
                    if !playing && m.starts_with(b"DESCRIBE ") {
                        send_all(ff, &described(&m, d), stop)?;
                        continue;
                    }
                    let Some(m) = sign(m, local, d) else { return Ok(()) };
                    if m[0] != b'$' {
                        // The address stays out of the log: some cameras put the login in it.
                        asked = String::from_utf8_lossy(&m).split(' ').next().unwrap_or("").to_string();
                    }
                    // FFmpeg only follows "moved" answers before this. What comes now is video, and has to be fast.
                    if asked == "PLAY" && !playing {
                        playing = true;
                        send_all(ff, &std::mem::take(&mut answers), stop)?;
                    }
                    send_all(&mut d.conn, &m, stop)?;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
        if heard.elapsed() > Duration::from_secs(12) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if idle {
            std::thread::sleep(Duration::from_millis(3));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_refusals_only() {
        assert_eq!(refusal(b"RTSP/1.0 400 Bad Request\r\nCSeq: 3\r\n\r\n").unwrap(), "400 Bad Request");
        assert!(refusal(b"RTSP/1.0 200 OK\r\n\r\n").is_none() && refusal(b"$\0\0\x04abcd").is_none());
    }

    #[test]
    fn answers_that_lead_away_are_stopped() {
        let read = |t: &[u8]| clean_answer(&mut t.to_vec());
        for bad in ["RTSP/1.0 302 Moved\r\nLocation: rtsp://192.0.2.1/\r\n\r\n", "RTSP/1.1 301 x\r\n\r\n", "RTSP/1.0  302 x\r\n\r\n", "RTSP/1.0 0302 x\r\n\r\n", "RTSP/1.0 200 OK\r\nContent-Length: 1\r\nContent-Length: 50\r\n\r\n",
                    "HELLO\r\n\r\n", "\r\nRTSP/1.0 302 x\r\n\r\n", "RTSP/1.0 200 OK\r\nno colon\r\n\r\n"] {
            assert!(read(bad.as_bytes()).is_err(), "{bad:?}");
        }
        // Hidden behind a piece of video, or cut in two.
        let mut b = b"$\0\0\x02hiRTSP/1.0 30".to_vec();
        assert_eq!(clean_answer(&mut b).unwrap().unwrap(), b"$\0\0\x02hi");
        assert_eq!(clean_answer(&mut b), Ok(None));
        b.extend_from_slice(b"2 Moved\r\nLocation: rtsp://192.0.2.1/\r\n\r\n");
        assert!(clean_answer(&mut b).is_err());
        // Good ones pass, with their body, and one after the other. A lone line break cannot start a new line.
        let mut b = b"RTSP/1.0 200 OK\r\nCSeq: 2\r\nSession: 7;timeout=60\nRTSP/1.0 302 x\r\ncontent-length: 3\r\n\r\nv=0RTSP/1.0 401 Unauthorized\r\n\r\n".to_vec();
        assert_eq!(String::from_utf8(clean_answer(&mut b).unwrap().unwrap()).unwrap(), "RTSP/1.0 200 OK\r\nCSeq: 2\r\nSession: 7;timeout=60RTSP/1.0 302 x\r\nContent-Length: 3\r\n\r\nv=0");
        assert!(clean_answer(&mut b).unwrap().unwrap().starts_with(b"RTSP/1.0 401 Unauthorized"));
        assert!(b.is_empty());
    }

    #[test]
    fn splits_messages_from_ffmpeg() {
        let mut b = b"OPTIONS a RTSP/1.0\r\nCSeq: 1\r\n\r\n$\x01\x00\x02hiPLAY".to_vec();
        assert!(next_message(&mut b).unwrap().starts_with(b"OPTIONS"));
        assert_eq!(next_message(&mut b).unwrap(), b"$\x01\x00\x02hi");
        assert!(next_message(&mut b).is_none());
        assert_eq!(b, b"PLAY");
    }
}
