//! Connections to cameras: plain or encrypted sockets, web requests and the digest login.
use md5::{Digest, Md5};
use crate::trust::Trust;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub enum Fail {
    /// The user name or password was refused.
    Login(String),
    /// The device does not have this feature.
    Unsupported(String),
    /// The connection broke or nothing answered. No login was on its way, so asking again is harmless.
    Offline(String),
    /// The line broke after the login was sent. Some devices do that instead of refusing it, so asking again may count as one more wrong password.
    Cut(String),
    /// Another device answers, or the device has a new certificate. No login was sent.
    Changed(String),
    /// Anything else the device said.
    Other(String),
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Fail::Login(s) | Fail::Unsupported(s) | Fail::Offline(s) | Fail::Cut(s) | Fail::Changed(s) | Fail::Other(s) => f.write_str(s),
        }
    }
}

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        if e.get_ref().is_some_and(|r| r.is::<Changed>()) {
            return Fail::Changed("This does not look like the device you signed in to before.".into());
        }
        Fail::Offline("The device stopped answering.".into())
    }
}

/// Travels inside an io::Error: the certificate is not the one from the first sign-in.
#[derive(Debug)]
struct Changed;

impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("another certificate than before")
    }
}
impl std::error::Error for Changed {}

/// Cameras use certificates they made themselves, so there is no authority to check them with.
/// Instead, a device that was signed in to before has to show the same certificate again (see trust.rs).
#[derive(Debug)]
struct SameAsBefore {
    provider: Arc<CryptoProvider>,
    /// None while searching: nothing secret is sent then.
    known: Option<(Trust, u16)>,
    seen: Mutex<String>,
}

impl SameAsBefore {
    fn mark(&self) -> Option<String> {
        self.known.as_ref().and_then(|(t, port)| t.mark(*port))
    }

    fn signature(&self, r: Result<HandshakeSignatureValid, rustls::Error>) -> Result<HandshakeSignatureValid, rustls::Error> {
        r.or_else(|e| match self.mark() {
            // It worked before, so now somebody shows a copied certificate.
            Some(m) if !m.ends_with('?') => Err(e),
            // Very old certificates cannot be checked at all.
            _ => {
                self.seen.lock().unwrap().push('?');
                Ok(HandshakeSignatureValid::assertion())
            }
        })
    }
}

impl ServerCertVerifier for SameAsBefore {
    fn verify_server_cert(&self, cert: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let now = hex(&sha2::Sha256::digest(cert));
        if self.mark().is_some_and(|m| m.trim_end_matches('?') != now) {
            return Err(rustls::Error::General("changed".into()));
        }
        *self.seen.lock().unwrap() = now;
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.signature(rustls::crypto::verify_tls12_signature(m, c, d, &self.provider.signature_verification_algorithms))
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.signature(rustls::crypto::verify_tls13_signature(m, c, d, &self.provider.signature_verification_algorithms))
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

#[allow(deprecated)] // only warns about missing post-quantum support, which cameras do not have either
fn tls_config(known: Option<(Trust, u16)>) -> (ClientConfig, Arc<SameAsBefore>) {
    static P: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
    let provider = P.get_or_init(|| Arc::new(rustls::crypto::ring::default_provider())).clone();
    let check = Arc::new(SameAsBefore { provider: provider.clone(), known, seen: Default::default() });
    let mut c = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().expect("tls versions").dangerous().with_custom_certificate_verifier(check.clone()).with_no_client_auth();
    // A shortcut to an earlier connection would skip the certificate.
    c.resumption = rustls::client::Resumption::disabled();
    (c, check)
}

/// Reads until a fixed moment. The limit of the socket counts for each byte again, so somebody who sends one byte per second could hold the app for hours.
struct Until<'a> {
    s: &'a mut TcpStream,
    each: Duration,
    end: Instant,
}

impl Read for Until<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.s.set_read_timeout(Some(left.min(self.each)))?;
        self.s.read(b)
    }
}

impl Write for Until<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.s.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.s.flush()
    }
}

pub enum Conn {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Conn {
    /// A connection to any device. Never send a login over it; use `to` for that.
    pub fn open(host: &str, port: u16, tls: bool, timeout: Duration) -> io::Result<Conn> {
        Self::make(host, port, tls, timeout, None)
    }

    /// A connection to a device that the user signs in to. It must be the same one as before.
    pub fn to(trust: &Trust, host: &str, port: u16, tls: bool, timeout: Duration) -> io::Result<Conn> {
        if !tls && trust.encrypted(port) == Some(true) {
            return Err(io::Error::other(Changed));
        }
        Self::make(host, port, tls, timeout, Some(trust))
    }

    fn make(host: &str, port: u16, tls: bool, timeout: Duration, trust: Option<&Trust>) -> io::Result<Conn> {
        let addr: SocketAddr = (host, port).to_socket_addrs()?.next().ok_or(io::ErrorKind::NotFound)?;
        let s = TcpStream::connect_timeout(&addr, timeout)?;
        s.set_read_timeout(Some(timeout))?;
        s.set_write_timeout(Some(timeout))?;
        s.set_nodelay(true)?;
        if !tls {
            return Ok(Conn::Plain(s));
        }
        let name = ServerName::try_from(host.to_string()).map_err(|_| io::ErrorKind::InvalidInput)?;
        let (config, check) = tls_config(trust.map(|t| (t.clone(), port)));
        let c = ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?;
        let mut t = StreamOwned::new(c, s);
        let end = Instant::now() + timeout * 3;
        while t.conn.is_handshaking() {
            if let Err(e) = t.conn.complete_io(&mut Until { s: &mut t.sock, each: timeout, end }) {
                // Not a broken line, but a certificate that was looked at and turned down.
                let refused = check.mark().is_some() && e.get_ref().and_then(|r| r.downcast_ref::<rustls::Error>()).is_some_and(|r| matches!(r, rustls::Error::General(_) | rustls::Error::InvalidCertificate(_)));
                return Err(if refused { io::Error::other(Changed) } else { e });
            }
        }
        t.sock.set_read_timeout(Some(timeout))?;
        if let Some(k) = trust {
            k.remember(port, &check.seen.lock().unwrap());
        }
        Ok(Conn::Tls(Box::new(t)))
    }

    pub fn socket(&self) -> &TcpStream {
        match self {
            Conn::Plain(s) => s,
            Conn::Tls(t) => &t.sock,
        }
    }
}

impl Read for Conn {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(s) => s.read(b),
            Conn::Tls(t) => t.read(b),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(s) => s.write(b),
            Conn::Tls(t) => t.write(b),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Conn::Plain(s) => s.flush(),
            Conn::Tls(t) => t.flush(),
        }
    }
}

/// Is the device at this address the one that `trust` remembers? Compares the certificate and sends no login.
pub fn same_device(trust: &Trust, host: &str) -> bool {
    trust.sealed_port().is_some_and(|p| Conn::to(trust, host, p, true, Duration::from_secs(4)).is_ok())
}

/// Status code, headers (names in lower case) and body of a web or RTSP reply.
pub struct Reply {
    pub status: u16,
    pub head: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.head.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    /// The digest login question, if the device asked one.
    pub fn challenge(&self) -> Option<&str> {
        self.head.iter().find(|(k, v)| k == "www-authenticate" && v.to_lowercase().starts_with("digest")).map(|(_, v)| v.as_str())
    }
}

const MAX_BODY: usize = 8 * 1024 * 1024;

pub fn split_head(raw: &str) -> (u16, Vec<(String, String)>) {
    let mut lines = raw.split("\r\n");
    let status = lines.next().and_then(|l| l.split(' ').nth(1)).and_then(|s| s.parse().ok()).unwrap_or(0);
    let head = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string())).collect();
    (status, head)
}

/// Read one reply. `buf` keeps bytes that arrived after it.
pub fn read_reply(c: &mut Conn, buf: &mut Vec<u8>, limit: Duration) -> io::Result<Reply> {
    let end = Instant::now() + limit;
    let fill = |c: &mut Conn, buf: &mut Vec<u8>| -> io::Result<usize> {
        if Instant::now() > end {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let mut t = [0u8; 16384];
        let n = match c.read(&mut t) {
            // Some cameras close without the proper TLS goodbye.
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => 0,
            r => r?,
        };
        buf.extend_from_slice(&t[..n]);
        Ok(n)
    };
    let at = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > 65536 || fill(c, buf)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    };
    let (status, head) = split_head(&String::from_utf8_lossy(&buf[..at]));
    buf.drain(..at + 4);
    let get = |n: &str| head.iter().find(|(k, _)| k == n).map(|(_, v)| v.to_lowercase());
    let mut body = vec![];
    if get("transfer-encoding").is_some_and(|v| v.contains("chunked")) {
        loop {
            let i = loop {
                if let Some(i) = buf.windows(2).position(|w| w == b"\r\n") {
                    break i;
                }
                if buf.len() > 4096 {
                    return Err(io::ErrorKind::InvalidData.into()); // this line only holds a number
                }
                if fill(c, buf)? == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
            };
            let line = String::from_utf8_lossy(&buf[..i]).to_string();
            let n = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16).map_err(|_| io::ErrorKind::InvalidData)?;
            if n > MAX_BODY || body.len() + n > MAX_BODY {
                return Err(io::ErrorKind::InvalidData.into());
            }
            while buf.len() < i + 2 + n + 2 {
                if fill(c, buf)? == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
            }
            body.extend_from_slice(&buf[i + 2..i + 2 + n]);
            buf.drain(..i + 2 + n + 2);
            if n == 0 {
                break;
            }
        }
    } else if let Some(n) = get("content-length").and_then(|v| v.parse::<usize>().ok()) {
        if n > MAX_BODY {
            return Err(io::ErrorKind::InvalidData.into());
        }
        while buf.len() < n {
            if fill(c, buf)? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
        body = buf.drain(..n).collect();
    } else if get("connection").is_some_and(|v| v == "close") {
        while buf.len() < MAX_BODY && fill(c, buf)? > 0 {}
        body = std::mem::take(buf);
    }
    Ok(Reply { status, head, body })
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn random<const N: usize>() -> [u8; N] {
    use ring::rand::SecureRandom;
    let mut b = [0u8; N];
    ring::rand::SystemRandom::new().fill(&mut b).expect("random numbers");
    b
}

/// Read `key="value"` or `key=value` out of a digest question.
fn field(q: &str, key: &str) -> Option<String> {
    let mut rest = q.trim_start_matches(|c: char| c.is_alphabetic()).trim();
    while let Some((k, after)) = rest.split_once('=') {
        let (v, next) = match after.strip_prefix('"') {
            Some(a) => a.split_once('"').unwrap_or((a, "")),
            None => after.split_once(',').unwrap_or((after, "")),
        };
        if k.trim_matches(|c: char| c == ',' || c.is_whitespace()).eq_ignore_ascii_case(key) {
            return Some(v.trim().to_string());
        }
        rest = next;
    }
    None
}

/// Answer a digest question. The password itself is never sent.
pub fn digest(q: &str, method: &str, uri: &str, user: &str, pass: &str) -> String {
    digest_again(q, 1, method, uri, user, pass)
}

/// The same for the `n`th request that answers one question. That saves asking for a new question each time.
pub fn digest_again(q: &str, n: u32, method: &str, uri: &str, user: &str, pass: &str) -> String {
    digest_with(q, n, method, uri, user, pass, &hex(&random::<8>()))
}

fn digest_with(q: &str, n: u32, method: &str, uri: &str, user: &str, pass: &str, cnonce: &str) -> String {
    let algo = field(q, "algorithm");
    let sha = algo.as_deref().is_some_and(|a| a.to_uppercase().starts_with("SHA-256"));
    let h = |s: String| if sha { hex(&sha2::Sha256::digest(s.as_bytes())) } else { hex(&Md5::digest(s.as_bytes())) };
    let (realm, nonce) = (field(q, "realm").unwrap_or_default(), field(q, "nonce").unwrap_or_default());
    let (a1, a2) = (h(format!("{user}:{realm}:{pass}")), h(format!("{method}:{uri}")));
    let quoted = user.replace('\\', "\\\\").replace('"', "\\\"");
    let mut out = format!("Digest username=\"{quoted}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{uri}\"");
    if field(q, "qop").is_some_and(|v| v.split(',').any(|x| x.trim() == "auth")) {
        let r = h(format!("{a1}:{nonce}:{n:08x}:{cnonce}:auth:{a2}"));
        out += &format!(", response=\"{r}\", qop=auth, nc={n:08x}, cnonce=\"{cnonce}\"");
    } else {
        out += &format!(", response=\"{}\"", h(format!("{a1}:{nonce}:{a2}")));
    }
    if let Some(a) = algo {
        out += &format!(", algorithm={a}");
    }
    if let Some(o) = field(q, "opaque") {
        out += &format!(", opaque=\"{o}\"");
    }
    out
}

pub fn is_open(host: &str, port: u16, ms: u64) -> bool {
    (host, port).to_socket_addrs().ok().and_then(|mut a| a.next())
        .is_some_and(|a| TcpStream::connect_timeout(&a, Duration::from_millis(ms)).is_ok())
}

/// Does the device answer on any of these ports? A weak Wi-Fi loses a question now and then, so each port is asked three times
/// before the device counts as gone. The first answer ends the wait.
pub fn answers(host: &str, ports: &[u16]) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    for (round, port) in (0..3u64).flat_map(|r| ports.iter().map(move |p| (r, *p))) {
        let (tx, host) = (tx.clone(), host.to_string());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(round * 1100));
            if is_open(&host, port, 2500) {
                let _ = tx.send(());
            }
        });
    }
    drop(tx);
    rx.recv().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_matches_the_example_in_rfc_2617() {
        let q = r#"Digest realm="testrealm@host.com", qop="auth,auth-int", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#;
        let a = digest_with(q, 1, "GET", "/dir/index.html", "Mufasa", "Circle Of Life", "0a4f113b");
        assert!(a.contains(r#"response="6629fae49393a05397450978507c4ef1""#), "{a}");
        assert!(a.contains(r#"opaque="5ccc069c403ebaf9f0171e9517f40e41""#));
    }

    #[test]
    fn reads_the_question_these_cameras_send() {
        let q = r#"Digest realm="Login to 0123456789ABCDEF", qop="auth", algorithm="MD5", nonce="3A1D", opaque="", stale="false""#;
        assert_eq!(field(q, "realm").unwrap(), "Login to 0123456789ABCDEF");
        assert_eq!(field(q, "nonce").unwrap(), "3A1D");
        assert_eq!(field(q, "algorithm").unwrap(), "MD5");
        assert_eq!(field(q, "opaque").unwrap(), "");
        assert_eq!(field("Digest realm=\"a, b=c\", nonce=xyz", "nonce").unwrap(), "xyz");
    }

    #[test]
    fn a_device_that_answers_late_is_not_gone() {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert!(!answers("127.0.0.1", &[free]));
        let late = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            let l = std::net::TcpListener::bind(("127.0.0.1", free)).unwrap();
            let _ = l.accept();
        });
        assert!(answers("127.0.0.1", &[free]));
        late.join().unwrap();
    }
}
