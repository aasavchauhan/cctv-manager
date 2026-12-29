//! ONVIF: the common language IP cameras use for their settings.
use crate::net::{digest_again, is_open, random, read_reply, Conn, Fail, Reply};
use crate::trust::{Door, Trust};
use crate::xml::{declarations, escape, El, TDS, TIMG, TR2, TRT};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub type Res<T> = Result<T, Fail>;

#[derive(Clone, Debug, PartialEq)]
struct Base {
    tls: bool,
    port: u16,
    path: String,
}

#[derive(Clone)]
pub struct Camera {
    pub host: String,
    user: String,
    pass: String,
    base: Base,
    services: BTreeMap<String, String>,
    /// Device clock minus PC clock, in seconds.
    pub clock_gap: i64,
    web: Arc<OnceLock<(u16, bool)>>,
    pub trust: Trust,
    login: Arc<Mutex<Logins>>,
    /// Whoever holds this may try the login. See `careful`.
    turn: Arc<Mutex<()>>,
    /// The same for the web page, until it has taken the login once.
    web_turn: Arc<Mutex<()>>,
    /// Port and path of each video stream, once asked. A busy camera can take seconds to say it again.
    doors: Arc<Mutex<BTreeMap<String, (u16, String)>>>,
}

/// Without the login, so that it can never end up in a log.
impl std::fmt::Debug for Camera {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Camera({}:{})", self.host, self.base.port)
    }
}

/// What a login is used for. Some brands keep separate accounts for the two, so one says little about the other.
#[derive(Clone, Copy)]
pub(crate) enum For {
    Settings,
    Video,
}

/// How each door wants to be answered. Known answers save one round trip and one handshake for every request.
#[derive(Debug, Default)]
struct Logins {
    ways: BTreeMap<(u16, bool), Way>,
    /// Known answers that were turned down. After two, every request asks for a fresh question.
    misses: u32,
    /// When the device last accepted this login, for settings and for video.
    accepted: [Option<Instant>; 2],
    /// The device refused this login. It is not sent again; signing in again makes a new `Camera`.
    refused: bool,
    /// When somebody last waited in vain for the device, and whether the login was on its way then.
    silent: Option<(Instant, bool)>,
    /// Requests that the web page turned down although the login is right, and whether it ever took one.
    barred: BTreeSet<String>,
    web_works: bool,
}

impl Logins {
    fn proven(&self, what: For) -> bool {
        self.accepted[what as usize].is_some_and(|t| t.elapsed() < LATELY)
    }
}

/// For this long after a good login, requests may carry it side by side. After that, somebody may have changed the password.
const LATELY: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
enum Way {
    /// The question, and how often it was answered already.
    Digest(String, u32),
    /// A signed line inside the message itself.
    Token,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stream {
    pub profile: String,
    pub encoder: String,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channel {
    pub source: String,
    pub vsc: String,
    /// Biggest picture first.
    pub streams: Vec<Stream>,
}

#[derive(Clone, Debug, Default)]
pub struct Info {
    pub maker: String,
    pub model: String,
    pub firmware: String,
    pub serial: String,
}

#[derive(Clone, Debug, Default)]
pub struct Codec {
    pub name: String,
    pub sizes: Vec<(u32, u32)>,
    pub fps: Vec<u32>,
    pub rate: (u32, u32),
    pub profiles: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub token: String,
    pub dhcp: bool,
    pub ip: String,
    pub prefix: u8,
    pub gateway: String,
    pub dns: Vec<String>,
}

pub fn mask_of(prefix: u8) -> String {
    Ipv4Addr::from(u32::MAX.checked_shl(32 - prefix.min(32) as u32).unwrap_or(0)).to_string()
}

pub fn prefix_of(mask: &str) -> Option<u8> {
    let m = u32::from(mask.trim().parse::<Ipv4Addr>().ok()?);
    (m.leading_ones() + m.trailing_zeros() == 32 && (8..=30).contains(&m.leading_ones())).then_some(m.leading_ones() as u8)
}

impl Network {
    /// Check everything before it is sent. A typing mistake here could make a camera unreachable.
    pub fn checked(old: &Network, dhcp: bool, ip: &str, mask: &str, gateway: &str, dns: &[String]) -> Result<Network, String> {
        let mut n = Network { dhcp, ..old.clone() };
        if dhcp {
            return Ok(n);
        }
        let ip: Ipv4Addr = ip.trim().parse().map_err(|_| "The IP address needs four numbers with dots, like 192.168.0.100.")?;
        n.prefix = prefix_of(mask).ok_or("The subnet mask is not valid. It is usually 255.255.255.0.")?;
        let m = u32::MAX << (32 - n.prefix);
        let host = u32::from(ip) & !m;
        if ip.is_loopback() || ip.is_multicast() || ip.is_unspecified() || host == 0 || host == !m {
            return Err("This IP address cannot be used for a camera.".into());
        }
        if !gateway.trim().is_empty() {
            let g: Ipv4Addr = gateway.trim().parse().map_err(|_| "The router address is not valid.")?;
            if u32::from(g) & m != u32::from(ip) & m {
                return Err("The router address and the camera address must be on the same network.".into());
            }
            if g == ip {
                return Err("The camera cannot use the same address as the router.".into());
            }
        }
        n.dns = dns.iter().map(|d| d.trim().to_string()).filter(|d| !d.is_empty()).collect();
        if n.dns.iter().any(|d| d.parse::<Ipv4Addr>().is_err()) {
            return Err("A DNS address is not valid.".into());
        }
        (n.ip, n.gateway) = (ip.to_string(), gateway.trim().into());
        Ok(n)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clock {
    /// Device time in seconds since 1970, UTC.
    pub utc: Option<i64>,
    pub auto: bool,
    pub zone: String,
    pub dst: bool,
    pub server: String,
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Days since 1970 for a calendar date, and back.
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

pub fn date(t: i64) -> (i64, i64, i64, i64, i64, i64) {
    let (z, s) = (t.div_euclid(86400) + 719468, t.rem_euclid(86400));
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y, m, doy - (153 * mp + 2) / 5 + 1, s / 3600, s % 3600 / 60, s % 60)
}

/// Split "scheme://host:port/path?query" into (scheme, port, path with query).
pub fn split_url(u: &str) -> Option<(String, Option<u16>, String)> {
    let (scheme, rest) = u.trim().split_once("://")?;
    let (auth, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let host = auth.rsplit('@').next()?;
    let port = host.rsplit_once(':').and_then(|(_, p)| p.parse().ok());
    Some((scheme.to_lowercase(), port, path.to_string()))
}

fn token(user: &str, pass: &str, gap: i64) -> String {
    let (y, mo, d, h, mi, s) = date(now() + gap);
    let created = format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z");
    let nonce = random::<16>();
    let mut sha = Sha1::new();
    sha.update(nonce);
    sha.update(created.as_bytes());
    sha.update(pass.as_bytes());
    let w = "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-";
    format!(
        "<Security s:mustUnderstand=\"1\" xmlns=\"{w}wssecurity-secext-1.0.xsd\"><UsernameToken><Username>{}</Username>\
         <Password Type=\"{w}username-token-profile-1.0#PasswordDigest\">{}</Password>\
         <Nonce EncodingType=\"{w}soap-message-security-1.0#Base64Binary\">{}</Nonce>\
         <Created xmlns=\"{w}wssecurity-utility-1.0.xsd\">{created}</Created></UsernameToken></Security>",
        escape(user), B64.encode(sha.finalize()), B64.encode(nonce))
}

/// Turn a reply into the element inside its body, or a clear error.
fn open_reply(r: &Reply) -> Res<El> {
    if r.status == 401 {
        return Err(Fail::Login("Wrong user name or password.".into()));
    }
    let text = String::from_utf8_lossy(&r.body);
    let odd = || {
        crate::log(&format!("odd reply, code {}, {} bytes", r.status, r.body.len()));
        Fail::Other("The device gave an answer that this app does not understand.".into())
    };
    let env = El::parse(text.trim_start_matches('\u{feff}').trim()).ok_or_else(odd)?;
    let body = env.at("Body").ok_or_else(odd)?;
    if let Some(f) = body.at("Fault") {
        let codes: String = f.deep("Value").iter().map(|v| v.text.as_str()).collect::<Vec<_>>().join(" ");
        let why = f.deep("Text").first().map(|t| t.text.clone()).unwrap_or_default();
        return Err(if codes.contains("NotAuthorized") || why.to_lowercase().contains("not authorized") {
            Fail::Login("This user name is not allowed to do that.".into())
        } else if codes.contains("NotSupported") || codes.contains("NotImplemented") {
            Fail::Unsupported("This device does not support that setting.".into())
        } else {
            crate::log(&format!("the device said no: {codes} {why}"));
            Fail::Other("The device did not accept this.".into())
        });
    }
    if r.status != 200 {
        return Err(odd());
    }
    body.kids.first().cloned().ok_or_else(odd)
}

impl Camera {
    fn blank(host: &str, base: Base, trust: &Trust) -> Camera {
        let services = [(TDS.to_string(), base.path.clone())].into();
        Camera { host: host.into(), user: String::new(), pass: String::new(), base, services, clock_gap: 0, web: Default::default(), trust: trust.clone(), login: Default::default(), turn: Default::default(), web_turn: Default::default(), doors: Default::default() }
    }

    /// See whether ONVIF answers here. The clock is the one thing that everybody may ask.
    fn knock(mut self, tries: u32) -> Res<Camera> {
        let mut last = Fail::Offline("No answer from this device. Check that it has power and is on the same network.".into());
        for _ in 0..tries {
            match self.post(&self.base.path, "<tds:GetSystemDateAndTime/>", Duration::from_secs(4)).and_then(|r| open_reply(&r)) {
                Ok(e) => {
                    self.clock_gap = utc(&e).map(|t| t - now()).unwrap_or(0);
                    return Ok(self);
                }
                Err(Fail::Login(_)) => return Ok(self),
                Err(e @ Fail::Changed(_)) => return Err(e),
                Err(Fail::Offline(_)) => {}
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Try all usual doors at once. An encrypted one is preferred, but some recorders open that door
    /// and never answer behind it, so it gets only a short head start.
    fn look(host: &str, xaddr: &str, trust: &Trust) -> Res<Camera> {
        let path = "/onvif/device_service".to_string();
        let mut tries = vec![];
        if let Some((scheme, port, p)) = split_url(xaddr) {
            let tls = scheme == "https";
            tries.push(Base { tls, port: port.unwrap_or(if tls { 443 } else { 80 }), path: p });
        }
        // 2020 is TP-Link's port, 8899 is common in cheap Wi-Fi cameras.
        let usual = [(true, 443), (false, 80), (false, 2020), (false, 8080), (false, 8899)];
        for b in usual.map(|(tls, port)| Base { tls, port, path: path.clone() }) {
            if !tries.contains(&b) {
                tries.push(b);
            }
        }
        tries.retain(|b| b.tls || trust.encrypted(b.port) != Some(true));
        let (tx, rx) = std::sync::mpsc::channel();
        let mut sealed = tries.iter().filter(|b| b.tls).count();
        for b in tries {
            let (tx, cam) = (tx.clone(), Self::blank(host, b, trust));
            std::thread::spawn(move || tx.send((cam.base.tls, cam.knock(2))));
        }
        drop(tx);
        let (mut open, mut why, mut end) = (None, None, None);
        loop {
            let left = end.map(|e: Instant| e.saturating_duration_since(Instant::now())).unwrap_or(Duration::from_secs(20));
            let Ok((tls, r)) = rx.recv_timeout(left) else { break };
            sealed -= tls as usize;
            match r {
                Ok(c) if tls => return Ok(c),
                Ok(c) => {
                    end = end.or(Some(Instant::now() + Duration::from_millis(1200)));
                    open = open.or(Some(c));
                }
                Err(e @ Fail::Changed(_)) => return Err(e),
                Err(e) => why = why.or(Some(e)),
            }
            if sealed == 0 && open.is_some() {
                break;
            }
        }
        open.ok_or_else(|| why.unwrap_or(Fail::Offline("No answer from this device. Check that it has power and is on the same network.".into())))
    }

    /// Sign in. `trust` is what is known about the device from before; it is filled in the first time.
    pub fn connect(host: &str, xaddr: &str, user: &str, pass: &str, trust: &Trust) -> Res<Camera> {
        let began = Instant::now();
        // The settings of some recorders are not encrypted, but their web page is. Its certificate shows that this is still the same device.
        if let (Some(false), Some(port)) = (trust.door().map(|d| d.tls), trust.sealed_port()) {
            Conn::to(trust, host, port, true, Duration::from_secs(5))?;
        }
        let known = trust.door().map(|d| (d.tls, Self::blank(host, Base { tls: d.tls, port: d.port, path: d.path }, trust).knock(2)));
        let mut cam = match known {
            Some((_, Ok(c))) => c,
            Some((_, Err(e @ Fail::Changed(_)))) => return Err(e),
            // Never swap an encrypted door for an open one: somebody could block it to make that happen.
            Some((true, Err(e))) => return Err(e),
            _ => Self::look(host, xaddr, trust)?,
        };
        if !cam.base.tls && trust.sealed_port().is_none() && is_open(host, 443, 700) {
            let _ = Conn::to(trust, host, 443, true, Duration::from_secs(3));
        }
        if !cam.base.tls {
            trust.remember(cam.base.port, "plain");
        }
        trust.set_door(Door { tls: cam.base.tls, port: cam.base.port, path: cam.base.path.clone() });
        let ask = "<tds:GetServices><tds:IncludeCapability>false</tds:IncludeCapability></tds:GetServices>";
        let first = cam.call(TDS, ask);
        (cam.user, cam.pass) = (user.into(), pass.into());
        let list = match first {
            Err(Fail::Login(_)) => cam.call(TDS, ask)?,
            r => r?,
        };
        for s in list.all("Service") {
            if let Some((_, _, p)) = split_url(s.str("XAddr")) {
                cam.services.insert(s.str("Namespace").into(), p);
            }
        }
        crate::log(&format!("connected in {} ms", began.elapsed().as_millis()));
        Ok(cam)
    }

    fn wrong() -> Fail {
        Fail::Login("Wrong user name or password.".into())
    }

    fn cut() -> Fail {
        Fail::Cut("The device broke off the sign-in. Try again in a moment. If this keeps happening, the password may have changed.".into())
    }

    /// Cameras lock the account after a few wrong passwords, and an app that shows eight cameras asks eight things at once.
    /// So while nobody knows whether the login still works, one request goes alone. The others wait for its result,
    /// and after a refusal nothing with this login is sent any more. Only for questions that every account may ask.
    pub(crate) fn careful<T>(&self, what: For, ask: impl FnOnce() -> Res<T>) -> Res<T> {
        let came = Instant::now();
        let turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        {
            let l = self.login.lock().unwrap();
            if l.refused {
                return Err(Self::wrong());
            }
            if let Some((_, cut)) = l.silent.filter(|s| s.0 > came) {
                return Err(if cut { Self::cut() } else { Fail::Offline("The device stopped answering.".into()) });
            }
            if l.proven(what) {
                drop(l);
                drop(turn);
                let r = ask();
                if matches!(r, Err(Fail::Login(_))) {
                    self.login.lock().unwrap().accepted[what as usize] = None; // from now on one at a time again
                }
                return r;
            }
        }
        let r = ask();
        let mut l = self.login.lock().unwrap();
        match &r {
            Ok(_) => l.accepted[what as usize] = Some(Instant::now()),
            Err(Fail::Login(_)) => l.refused = true,
            Err(e @ (Fail::Offline(_) | Fail::Cut(_))) => l.silent = Some((Instant::now(), matches!(e, Fail::Cut(_)))),
            Err(_) => {}
        }
        drop(turn);
        r
    }

    /// Make sure that the login still works before several things, or something that not every account may do, are asked.
    fn prove(&self) -> Res<()> {
        let known = { let l = self.login.lock().unwrap(); l.proven(For::Settings) && !l.refused };
        // An account from an invite may often not ask this. It asks one thing at a time anyway.
        if known || self.services.is_empty() { Ok(()) } else { self.info().map(|_| ()) }
    }

    /// A refusal right after the login was accepted is about this one thing. The password is fine.
    fn not_allowed() -> Fail {
        Fail::Other("This login may not do that on the device. The admin login may.".into())
    }

    /// Ask for something that not every account may do.
    fn ask(&self, ns: &str, body: &str) -> Res<El> {
        self.prove()?;
        self.call(ns, body).map_err(|e| if let Fail::Login(_) = e { Self::not_allowed() } else { e })
    }

    /// Ask one thing over the web. `make` builds the request around the login: a header line, or a part of the message.
    fn send(&self, (port, tls): (u16, bool), (method, path): (&str, &str), wait: Duration, make: &dyn Fn(&str, &str) -> String) -> Res<Reply> {
        let began = Instant::now();
        let r = self.send_now((port, tls), (method, path), wait, make);
        let ms = began.elapsed().as_millis();
        if ms > 1500 && r.is_ok() {
            // Without the question itself: it can hold names.
            crate::log(&format!("slow: {method} {} took {ms} ms", path.split('?').next().unwrap_or("")));
        }
        r
    }

    fn send_now(&self, (port, tls): (u16, bool), (method, path): (&str, &str), wait: Duration, make: &dyn Fn(&str, &str) -> String) -> Res<Reply> {
        let open = || Conn::to(&self.trust, &self.host, port, tls, wait);
        let (mut c, mut buf) = (open()?, vec![]);
        let mut go = |c: &mut Conn, auth: &str, head: &str| -> Res<Reply> {
            c.write_all(make(auth, head).as_bytes())?;
            c.flush()?;
            Ok(read_reply(c, &mut buf, wait)?)
        };
        if self.user.is_empty() {
            return go(&mut c, "", "");
        }
        let key = (port, method == "POST");
        let sign = |q: &str, n: u32| format!("Authorization: {}\r\n", digest_again(q, n, method, path, &self.user, &self.pass));
        let token = || token(&self.user, &self.pass, self.clock_gap);
        // Some cameras refuse with a fault inside a good answer. The word alone could also be somebody's name on the recorder.
        let refused = |r: &Reply| r.status == 401 || method == "POST" && { let t = String::from_utf8_lossy(&r.body); t.contains("NotAuthorized") && t.contains("Fault") };
        let closing = |r: &Reply| r.header("connection").is_some_and(|v| v.eq_ignore_ascii_case("close"));
        let known = {
            let mut l = self.login.lock().unwrap();
            // An old answer that is turned down could count as a wrong password, so use it only while the login is known to work.
            let w = (l.misses < 2 && l.proven(For::Settings)).then(|| l.ways.get_mut(&key)).flatten();
            w.map(|w| {
                if let Way::Digest(_, n) = w {
                    *n += 1;
                }
                w.clone()
            })
        };
        let r = match &known {
            Some(Way::Digest(q, n)) => go(&mut c, &sign(q, *n), "")?,
            Some(Way::Token) => go(&mut c, "", &token())?,
            None => go(&mut c, "", "")?,
        };
        if !refused(&r) {
            if known.is_some() {
                self.login.lock().unwrap().accepted[For::Settings as usize] = Some(Instant::now());
            }
            return Ok(r);
        }
        if known.is_some() {
            let mut l = self.login.lock().unwrap();
            l.ways.remove(&key);
            l.misses += 1;
        }
        // Answer one fresh question, so a wrong password is only counted once.
        let ask = r.challenge().map(str::to_string).filter(|_| r.status == 401);
        if matches!(known, Some(Way::Token)) && ask.is_none() {
            return Ok(r); // there was no question, so the same answer again would only be one more wrong try
        }
        if closing(&r) {
            c = open()?;
        }
        let sure = self.login.lock().unwrap().proven(For::Settings);
        let cut = |e: Fail| if !sure && matches!(e, Fail::Offline(_)) { Self::cut() } else { e };
        let (r, way) = match ask {
            Some(q) => (go(&mut c, &sign(&q, 1), "").map_err(cut)?, Way::Digest(q, 1)),
            None => (go(&mut c, "", &token()).map_err(cut)?, Way::Token),
        };
        if !refused(&r) {
            let mut l = self.login.lock().unwrap();
            l.ways.insert(key, way);
            l.accepted[For::Settings as usize] = Some(Instant::now());
        }
        Ok(r)
    }

    fn post(&self, path: &str, body: &str, wait: Duration) -> Res<Reply> {
        self.send((self.base.port, self.base.tls), ("POST", path), wait, &|auth, head| {
            let xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><s:Envelope{}><s:Header>{head}</s:Header><s:Body>{body}</s:Body></s:Envelope>", declarations());
            format!("POST {path} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/soap+xml; charset=utf-8\r\nContent-Length: {}\r\n{auth}\r\n{xml}", self.host, xml.len())
        })
    }

    fn call(&self, ns: &str, body: &str) -> Res<El> {
        match self.once(ns, body, 8) {
            Err(Fail::Offline(_)) => {
                std::thread::sleep(Duration::from_millis(400));
                self.once(ns, body, 8)
            }
            r => r,
        }
    }

    fn once(&self, ns: &str, body: &str, secs: u64) -> Res<El> {
        let path = self.services.get(ns).ok_or_else(|| Fail::Unsupported("This device does not offer these settings.".into()))?;
        open_reply(&self.post(path, body, Duration::from_secs(secs))?)
    }

    pub fn info(&self) -> Res<Info> {
        let r = self.careful(For::Settings, || self.call(TDS, "<tds:GetDeviceInformation/>"))?;
        let g = |k: &str| r.str(k).to_string();
        Ok(Info { maker: g("Manufacturer"), model: g("Model"), firmware: g("FirmwareVersion"), serial: g("SerialNumber") })
    }

    pub fn channels(&self) -> Res<Vec<Channel>> {
        self.careful(For::Settings, || self.read_channels())
    }

    fn read_channels(&self) -> Res<Vec<Channel>> {
        let mut out: Vec<Channel> = vec![];
        let mut add = |p: &El, vs: Option<&El>, ve: Option<&El>| {
            let (Some(vs), Some(ve)) = (vs, ve) else { return };
            let src = vs.str("SourceToken");
            let i = out.iter().position(|c| c.source == src).unwrap_or_else(|| {
                out.push(Channel { source: src.into(), vsc: vs.attr("token").into(), streams: vec![] });
                out.len() - 1
            });
            out[i].streams.push(Stream { profile: p.attr("token").into(), encoder: ve.attr("token").into(),
                w: ve.num("Resolution/Width") as u32, h: ve.num("Resolution/Height") as u32 });
        };
        let new = self.call(TR2, "<tr2:GetProfiles><tr2:Type>All</tr2:Type></tr2:GetProfiles>");
        match new {
            Ok(r) => r.all("Profiles").for_each(|p| add(p, p.at("Configurations/VideoSource"), p.at("Configurations/VideoEncoder"))),
            Err(e @ (Fail::Login(_) | Fail::Cut(_))) => return Err(e),
            Err(_) => self.call(TRT, "<trt:GetProfiles/>")?.all("Profiles").for_each(|p| add(p, p.at("VideoSourceConfiguration"), p.at("VideoEncoderConfiguration"))),
        }
        out.iter_mut().for_each(|c| c.streams.sort_by_key(|s| std::cmp::Reverse(s.w * s.h)));
        Ok(out)
    }

    /// Port and path of a video stream.
    pub fn stream(&self, profile: &str) -> Res<(u16, String)> {
        if let Some(d) = self.doors.lock().unwrap().get(profile) {
            return Ok(d.clone());
        }
        let d = self.careful(For::Settings, || self.read_stream(profile))?;
        self.doors.lock().unwrap().insert(profile.into(), d.clone());
        Ok(d)
    }

    /// Ask for the address again next time. True when there was one to forget.
    pub(crate) fn forget_stream(&self, profile: &str) -> bool {
        self.doors.lock().unwrap().remove(profile).is_some()
    }

    fn read_stream(&self, profile: &str) -> Res<(u16, String)> {
        let t = escape(profile);
        let uri = match self.call(TR2, &format!("<tr2:GetStreamUri><tr2:Protocol>RTSP</tr2:Protocol><tr2:ProfileToken>{t}</tr2:ProfileToken></tr2:GetStreamUri>")) {
            Ok(r) => r.str("Uri").to_string(),
            Err(e @ (Fail::Login(_) | Fail::Offline(_) | Fail::Cut(_))) => return Err(e),
            Err(_) => self.call(TRT, &format!("<trt:GetStreamUri><trt:StreamSetup><tt:Stream>RTP-Unicast</tt:Stream><tt:Transport><tt:Protocol>RTSP</tt:Protocol></tt:Transport></trt:StreamSetup><trt:ProfileToken>{t}</trt:ProfileToken></trt:GetStreamUri>"))?
                .str("MediaUri/Uri").to_string(),
        };
        match split_url(&uri) {
            Some((s, p, path)) if s == "rtsp" || s == "rtsps" => Ok((p.unwrap_or(if s == "rtsps" { 322 } else { 554 }), path)),
            _ => Err(Fail::Other("The device did not give a video address.".into())),
        }
    }

    /// Current picture settings and what values are allowed.
    pub fn picture(&self, source: &str) -> Res<(El, El)> {
        let t = format!("<timg:VideoSourceToken>{}</timg:VideoSourceToken>", escape(source));
        let s = self.ask(TIMG, &format!("<timg:GetImagingSettings>{t}</timg:GetImagingSettings>"))?;
        let o = self.ask(TIMG, &format!("<timg:GetOptions>{t}</timg:GetOptions>"))?;
        match (s.at("ImagingSettings"), o.at("ImagingOptions")) {
            (Some(s), Some(o)) => Ok((s.clone(), o.clone())),
            _ => Err(Fail::Unsupported("This device does not offer picture settings.".into())),
        }
    }

    /// Sends only the parts that changed, so nothing else on the camera is touched.
    pub fn set_picture(&self, source: &str, parts: &[El]) -> Res<()> {
        let inner: String = parts.iter().map(El::write).collect();
        self.ask(TIMG, &format!("<timg:SetImagingSettings><timg:VideoSourceToken>{}</timg:VideoSourceToken><timg:ImagingSettings>{inner}</timg:ImagingSettings><timg:ForcePersistence>true</timg:ForcePersistence></timg:SetImagingSettings>", escape(source))).map(|_| ())
    }

    pub fn encoder(&self, id: &str) -> Res<(El, Vec<Codec>)> {
        let t = format!("<tr2:ConfigurationToken>{}</tr2:ConfigurationToken>", escape(id));
        let r = self.ask(TR2, &format!("<tr2:GetVideoEncoderConfigurations>{t}</tr2:GetVideoEncoderConfigurations>"))?;
        let mut cfg = r.all("Configurations").find(|c| c.attr("token") == id).cloned()
            .ok_or_else(|| Fail::Unsupported("This device did not report its video settings.".into()))?;
        cfg.name = "Configuration".into();
        let o = self.ask(TR2, &format!("<tr2:GetVideoEncoderConfigurationOptions>{t}</tr2:GetVideoEncoderConfigurationOptions>"))?;
        let codecs = o.all("Options").map(|e| {
            let mut sizes: Vec<_> = e.all("ResolutionsAvailable").map(|s| (s.num("Width") as u32, s.num("Height") as u32)).collect();
            sizes.sort_by_key(|s| std::cmp::Reverse((s.0 * s.1, s.0)));
            sizes.dedup();
            let mut fps: Vec<u32> = e.attr("FrameRatesSupported").split_whitespace().filter_map(|x| x.parse::<f32>().ok()).filter(|x| *x >= 1.0).map(|x| x as u32).collect();
            fps.sort();
            fps.dedup();
            Codec { name: e.str("Encoding").into(), sizes, fps, rate: (e.num("BitrateRange/Min") as u32, e.num("BitrateRange/Max") as u32),
                    profiles: e.attr("ProfilesSupported").split_whitespace().map(String::from).collect() }
        }).collect();
        Ok((cfg, codecs))
    }

    pub fn set_encoder(&self, cfg: &El) -> Res<()> {
        self.ask(TR2, &format!("<tr2:SetVideoEncoderConfiguration>{}</tr2:SetVideoEncoderConfiguration>", cfg.write())).map(|_| ())
    }

    /// Text drawn on the picture by the camera.
    pub fn texts(&self, vsc: &str) -> Res<Vec<El>> {
        let r = self.ask(TR2, &format!("<tr2:GetOSDs><tr2:ConfigurationToken>{}</tr2:ConfigurationToken></tr2:GetOSDs>", escape(vsc)))?;
        Ok(r.all("OSDs").filter(|o| o.str("Type") == "Text").cloned().map(|mut o| { o.name = "OSD".into(); o }).collect())
    }

    pub fn set_text(&self, osd: &El) -> Res<()> {
        self.ask(TR2, &format!("<tr2:SetOSD>{}</tr2:SetOSD>", osd.write())).map(|_| ())
    }

    pub fn network(&self) -> Res<Network> {
        let r = self.ask(TDS, "<tds:GetNetworkInterfaces/>")?;
        let read = |f: &El| {
            let c = f.at("IPv4/Config")?;
            let dhcp = c.str("DHCP") == "true";
            let a = c.at(if dhcp { "FromDHCP" } else { "Manual" }).or_else(|| c.at("Manual"));
            Some(Network { token: f.attr("token").into(), dhcp, ip: a.map(|a| a.str("Address")).unwrap_or("").into(),
                           prefix: a.map(|a| a.num("PrefixLength") as u8).filter(|p| *p > 0).unwrap_or(24), ..Default::default() })
        };
        let all: Vec<Network> = r.all("NetworkInterfaces").filter_map(read).collect();
        let mut n = all.iter().find(|n| n.ip == self.host).or(all.first()).cloned()
            .ok_or_else(|| Fail::Unsupported("This device did not report its network settings.".into()))?;
        n.gateway = self.ask(TDS, "<tds:GetNetworkDefaultGateway/>")?.str("NetworkGateway/IPv4Address").into();
        n.dns = self.ask(TDS, "<tds:GetDNS/>")?.deep("IPv4Address").iter().map(|e| e.text.clone()).filter(|s| !s.is_empty()).collect();
        Ok(n)
    }

    /// Router and DNS go first, because the connection drops once the address changes.
    /// Returns true when the device says it must restart.
    pub fn set_network(&self, n: &Network) -> Res<bool> {
        self.prove()?;
        let mut manual = String::new();
        if !n.dhcp {
            if !n.gateway.is_empty() {
                self.ask(TDS, &format!("<tds:SetNetworkDefaultGateway><tds:IPv4Address>{}</tds:IPv4Address></tds:SetNetworkDefaultGateway>", escape(&n.gateway)))?;
            }
            if !n.dns.is_empty() {
                let d: String = n.dns.iter().map(|x| format!("<tds:DNSManual><tt:Type>IPv4</tt:Type><tt:IPv4Address>{}</tt:IPv4Address></tds:DNSManual>", escape(x))).collect();
                self.ask(TDS, &format!("<tds:SetDNS><tds:FromDHCP>false</tds:FromDHCP>{d}</tds:SetDNS>"))?;
            }
            manual = format!("<tt:Manual><tt:Address>{}</tt:Address><tt:PrefixLength>{}</tt:PrefixLength></tt:Manual>", escape(&n.ip), n.prefix);
        }
        let r = self.once(TDS, &format!("<tds:SetNetworkInterfaces><tds:InterfaceToken>{}</tds:InterfaceToken><tds:NetworkInterface><tt:Enabled>true</tt:Enabled><tt:IPv4><tt:Enabled>true</tt:Enabled>{manual}<tt:DHCP>{}</tt:DHCP></tt:IPv4></tds:NetworkInterface></tds:SetNetworkInterfaces>", escape(&n.token), n.dhcp), 6);
        match r {
            Ok(r) => Ok(r.str("RebootNeeded") == "true"),
            Err(Fail::Offline(_)) => Ok(false), // it moved before it could answer
            Err(Fail::Login(_)) => Err(Self::not_allowed()),
            Err(e) => Err(e),
        }
    }

    pub fn clock(&self) -> Res<Clock> {
        let r = self.ask(TDS, "<tds:GetSystemDateAndTime/>")?;
        let g = |p: &str| r.str(&format!("SystemDateAndTime/{p}")).to_string();
        let server = match self.ask(TDS, "<tds:GetNTP/>") {
            Ok(n) => n.at("NTPInformation/NTPManual").map(|m| if m.str("DNSname").is_empty() { m.str("IPv4Address") } else { m.str("DNSname") }.to_string()).unwrap_or_default(),
            Err(e @ (Fail::Login(_) | Fail::Offline(_) | Fail::Cut(_))) => return Err(e),
            Err(_) => String::new(),
        };
        Ok(Clock { utc: utc(&r), auto: g("DateTimeType") == "NTP", zone: g("TimeZone/TZ"), dst: g("DaylightSavings") == "true", server })
    }

    /// Copy this PC's time, or let the device ask a time server when `auto` is on.
    pub fn set_clock(&self, c: &Clock) -> Res<()> {
        let mut when = String::new();
        if c.auto {
            let (kind, el) = if c.server.parse::<std::net::Ipv4Addr>().is_ok() { ("IPv4", "IPv4Address") } else { ("DNS", "DNSname") };
            self.ask(TDS, &format!("<tds:SetNTP><tds:FromDHCP>false</tds:FromDHCP><tds:NTPManual><tt:Type>{kind}</tt:Type><tt:{el}>{}</tt:{el}></tds:NTPManual></tds:SetNTP>", escape(&c.server)))?;
        }
        let zone = if c.zone.is_empty() { String::new() } else { format!("<tds:TimeZone><tt:TZ>{}</tt:TZ></tds:TimeZone>", escape(&c.zone)) };
        if !c.auto {
            let (y, mo, d, h, mi, s) = date(now());
            when = format!("<tds:UTCDateTime><tt:Time><tt:Hour>{h}</tt:Hour><tt:Minute>{mi}</tt:Minute><tt:Second>{s}</tt:Second></tt:Time><tt:Date><tt:Year>{y}</tt:Year><tt:Month>{mo}</tt:Month><tt:Day>{d}</tt:Day></tt:Date></tds:UTCDateTime>");
        }
        self.ask(TDS, &format!("<tds:SetSystemDateAndTime><tds:DateTimeType>{}</tds:DateTimeType><tds:DaylightSavings>{}</tds:DaylightSavings>{zone}{when}</tds:SetSystemDateAndTime>", if c.auto { "NTP" } else { "Manual" }, c.dst)).map(|_| ())
    }

    /// A device to watch without asking for its settings, such as a recorder from an invite.
    pub fn direct(host: &str, port: u16, tls: bool, user: &str, pass: &str, trust: &Trust) -> Camera {
        Camera { user: user.into(), pass: pass.into(), services: BTreeMap::new(), ..Self::blank(host, Base { tls, port, path: String::new() }, trust) }
    }

    /// Ask a CP PLUS / Dahua device something over its web interface. Plain text comes back.
    pub fn get(&self, path: &str) -> Res<String> {
        self.get_from(path, false)
    }

    /// The same, but only over an encrypted connection.
    pub fn get_private(&self, path: &str) -> Res<String> {
        self.get_from(path, true)
    }

    /// Port and encryption of the web interface, once it is known.
    pub fn web(&self) -> Option<(u16, bool)> {
        self.web.get().copied()
    }

    fn get_from(&self, path: &str, private: bool) -> Res<String> {
        let page = path.split(['?', '&']).next().unwrap_or("").to_string();
        let turn = self.web_turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut turn = Some(turn);
        // Just accepted for the settings: a refusal here is about the web page, or about this one thing. Asked only now, because waiting takes time.
        self.prove()?;
        let sure = {
            let l = self.login.lock().unwrap();
            // Every refused try counts on the recorder. Two different ones are enough to know that its web page never takes this login.
            if l.barred.contains(&page) || !l.web_works && l.barred.len() >= 2 {
                return Err(Self::not_allowed());
            }
            if l.web_works {
                turn = None;
            }
            l.proven(For::Settings)
        };
        let wait = Duration::from_secs(10);
        // Some recorders show their settings on http, but also have an encrypted door. Prefer that one.
        let mut ports = vec![];
        for p in self.web().into_iter().chain([(self.base.port, self.base.tls)].into_iter().filter(|p| p.1)).chain([(443, true), (self.base.port, self.base.tls), (80, false)]) {
            if !ports.contains(&p) && (p.1 || !private && !self.base.tls && self.trust.encrypted(443) != Some(true)) {
                ports.push(p);
            }
        }
        let mut last = Fail::Offline("The device stopped answering.".into());
        for (port, tls) in ports {
            if self.web().is_none() && !is_open(&self.host, port, 1500) {
                continue;
            }
            match self.get_on(path, port, tls, wait) {
                Err(e @ Fail::Offline(_)) => last = e,
                Err(e @ Fail::Cut(_)) => return Err(e),
                Err(Fail::Login(_)) if sure => {
                    self.login.lock().unwrap().barred.insert(page);
                    crate::log("the web page of the device does not take this login");
                    return Err(Self::not_allowed());
                }
                r => {
                    let _ = self.web.set((port, tls));
                    self.login.lock().unwrap().web_works |= r.is_ok();
                    return r;
                }
            }
        }
        if private && !self.base.tls && is_open(&self.host, self.base.port, 700) {
            return Err(Fail::Other("This recorder has no encrypted web page, so the app does not send it a new password. Switch on HTTPS in the network menu of the recorder, then try again.".into()));
        }
        drop(turn);
        Err(last)
    }

    fn get_on(&self, path: &str, port: u16, tls: bool, wait: Duration) -> Res<String> {
        let r = self.send((port, tls), ("GET", path), wait, &|auth, _| format!("GET {path} HTTP/1.1\r\nHost: {}\r\n{auth}\r\n", self.host))?;
        match r.status {
            200 => Ok(String::from_utf8_lossy(&r.body).into()),
            401 => Err(Fail::Login("Wrong user name or password.".into())),
            404 => Err(Fail::Unsupported("This device does not share its recordings.".into())),
            s => {
                crate::log(&format!("web page answered {s}"));
                Err(Fail::Other("The device did not accept this.".into()))
            }
        }
    }

    pub fn restart(&self) -> Res<()> {
        self.prove()?;
        self.once(TDS, "<tds:SystemReboot/>", 8).map(|_| ()).map_err(|e| if let Fail::Login(_) = e { Self::not_allowed() } else { e })
    }

    pub fn login(&self) -> (&str, &str) {
        (&self.user, &self.pass)
    }
}

fn utc(e: &El) -> Option<i64> {
    let u = e.at("SystemDateAndTime/UTCDateTime")?;
    let n = |p: &str| u.str(p).parse::<i64>().ok();
    Some(days(n("Date/Year")?, n("Date/Month")?, n("Date/Day")?) * 86400 + n("Time/Hour")? * 3600 + n("Time/Minute")? * 60 + n("Time/Second")?)
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::TT;

    #[test]
    fn masks() {
        assert_eq!((mask_of(24).as_str(), mask_of(16).as_str()), ("255.255.255.0", "255.255.0.0"));
        assert_eq!((prefix_of("255.255.255.0"), prefix_of("255.255.254.0")), (Some(24), Some(23)));
        for bad in ["255.0.255.0", "0.0.0.0", "255.255.255.255", "24", ""] {
            assert_eq!(prefix_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn dates_go_both_ways() {
        assert_eq!(date(1_798_452_930), (2026, 12, 28, 10, 15, 30));
        assert_eq!(days(2026, 12, 28) * 86400 + 10 * 3600 + 15 * 60 + 30, 1_798_452_930);
        for d in (0..40000).step_by(17) {
            let (y, m, dd, ..) = date(d * 86400);
            assert_eq!(days(y, m, dd), d);
        }
    }

    #[test]
    fn splits_addresses() {
        assert_eq!(split_url("https://192.168.1.50/onvif/device_service"), Some(("https".into(), None, "/onvif/device_service".into())));
        assert_eq!(split_url("rtsp://u:p@1.2.3.4:554/cam?channel=1&subtype=0"), Some(("rtsp".into(), Some(554), "/cam?channel=1&subtype=0".into())));
        assert_eq!(split_url("nonsense"), None);
    }

    #[test]
    fn elements_survive_a_round_trip() {
        let src = format!("<a:Box xmlns:a=\"{TT}\" token=\"x&amp;y\"><a:Text>one &lt; two</a:Text><b xmlns=\"urn:z\">3</b></a:Box>");
        let mut e = El::parse(&src).unwrap();
        assert!(e.set("Text", "a & b"));
        assert!(!e.set("Missing", 1));
        let back = El::parse(&e.write().replacen("<tt:Box", &format!("<tt:Box xmlns:tt=\"{TT}\""), 1)).unwrap();
        assert_eq!(back, e);
        assert_eq!(back.str("Text"), "a & b");
        assert_eq!(back.attr("token"), "x&y");
    }
}
