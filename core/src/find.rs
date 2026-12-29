//! Finds cameras and recorders on the networks this PC is connected to.
use crate::net::{answers, is_open};
use crate::xml::El;
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub ip: String,
    /// The hardware address, as the system sees it. Empty when it cannot tell.
    pub mac: String,
    /// The hardware address the device says it has. Good for a guess, but anybody can say anything.
    pub says: String,
    pub brand: String,
    pub model: String,
    pub xaddr: String,
    /// Only a guess, for a device that did not say what it is: looks like a recorder.
    pub recorder: bool,
}

/// (address, network mask) of each connected adapter.
pub fn adapters() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    if_addrs::get_if_addrs().unwrap_or_default().into_iter().filter_map(|i| match i.addr {
        if_addrs::IfAddr::V4(a) if !a.ip.is_loopback() => Some((a.ip, a.netmask)),
        _ => None,
    }).collect()
}

/// True when this PC is on the same local network as the address.
pub fn nearby(ip: &str) -> bool {
    let Ok(ip) = ip.parse::<Ipv4Addr>() else { return false };
    ip.is_loopback() || adapters().iter().any(|(a, m)| u32::from(*m) != u32::MAX && u32::from(*a) & u32::from(*m) == u32::from(ip) & u32::from(*m))
}

/// Ask Windows for the hardware address. It stays the same when the IP address changes.
#[cfg(windows)]
pub fn mac_of(ip: &str) -> String {
    use windows_sys::Win32::NetworkManagement::IpHelper::SendARP;
    let Ok(ip) = ip.parse::<Ipv4Addr>() else { return String::new() };
    let (mut mac, mut len) = ([0u8; 8], 6u32);
    let r = unsafe { SendARP(u32::from_ne_bytes(ip.octets()), 0, mac.as_mut_ptr().cast(), &mut len) };
    if r != 0 || len != 6 || mac[..6].iter().all(|b| *b == 0) {
        return String::new();
    }
    mac[..6].iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

pub fn is_recorder(model: &str) -> bool {
    let m = model.to_uppercase();
    ["UNR", "UVR", "NVR", "DVR", "XVR"].iter().any(|k| m.contains(k))
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        match (b[i], s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(if c == b'_' { b' ' } else { c });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).trim().to_string()
}

pub fn read_answer(text: &str, ip: &str) -> Option<Found> {
    let e = El::parse(text)?;
    let m = *e.deep("ProbeMatch").first()?;
    let scope = |k: &str| {
        let p = format!("onvif://www.onvif.org/{k}/");
        m.str("Scopes").split_whitespace().find_map(|s| s.strip_prefix(&p)).map(decode).unwrap_or_default()
    };
    let xaddr = m.str("XAddrs").split_whitespace().find(|u| u.contains(&format!("//{ip}/")) || u.contains(&format!("//{ip}:"))).unwrap_or("").to_string();
    Some(Found { ip: ip.into(), brand: scope("name"), model: scope("hardware"), xaddr, ..Default::default() })
}

const PROBE: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><e:Envelope xmlns:e=\"http://www.w3.org/2003/05/soap-envelope\" xmlns:w=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\" xmlns:d=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\" xmlns:dn=\"http://www.onvif.org/ver10/network/wsdl\"><e:Header><w:MessageID>uuid:ID</w:MessageID><w:To e:mustUnderstand=\"true\">urn:schemas-xmlsoap-org:ws:2005:04:discovery</w:To><w:Action e:mustUnderstand=\"true\">http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</w:Action></e:Header><e:Body><d:Probe><d:Types>dn:NetworkVideoTransmitter</d:Types></d:Probe></e:Body></e:Envelope>";

fn listen(ip: Ipv4Addr) -> std::io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.bind(&SockAddr::from(SocketAddrV4::new(ip, 0)))?;
    s.set_multicast_if_v4(&ip)?;
    s.set_nonblocking(true)?;
    Ok(s.into())
}

/// The question CP PLUS / Dahua devices answer even when only one of them is asked.
fn maker_probe() -> Vec<u8> {
    let body = br#"{"method":"DHDiscover.search","params":{"mac":"","uni":1}}"#;
    let n = (body.len() as u32).to_le_bytes();
    [&b"\x20\0\0\0DHIP\0\0\0\0\0\0\0\0"[..], &n, &[0; 4], &n, &[0; 4], body].concat()
}

/// Read their answer: a short header, then JSON.
fn read_maker(data: &[u8], ip: &str) -> Option<Found> {
    if data.get(4..8)? != b"DHIP" {
        return None;
    }
    let text = String::from_utf8_lossy(data.get(32..)?).to_string();
    let get = |k: &str| {
        let rest = text.split_once(&format!("\"{k}\""))?.1.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
        Some(rest.split('"').next()?.trim().to_string())
    };
    text.contains("deviceInfo").then(|| Found {
        ip: ip.into(),
        says: get("mac").unwrap_or_default().to_uppercase().replace('-', ":"),
        brand: get("Vendor").unwrap_or_default(),
        // The type is the name on the box; the class only says NVR or IPC.
        model: get("DeviceType").filter(|m| !m.is_empty()).or_else(|| get("DeviceClass")).unwrap_or_default(),
        ..Default::default()
    })
}

/// Every other address on the networks this device is part of, up to 254 for each.
fn neighbours() -> Vec<Ipv4Addr> {
    let own = adapters();
    let mut ips: Vec<Ipv4Addr> = own.iter().filter(|(ip, _)| !ip.is_link_local())
        .flat_map(|(ip, _)| (1..255u8).map(move |n| { let o = ip.octets(); Ipv4Addr::new(o[0], o[1], o[2], n) }))
        .filter(|ip| own.iter().all(|a| a.0 != *ip)).collect();
    ips.sort();
    ips.dedup();
    ips
}

/// More answers than this are not from a home.
const MOST: usize = 512;

/// Calls out to everyone at once, and also to each address by itself: Wi-Fi extenders often lose the first kind.
fn ask_everyone(time: Duration) -> BTreeMap<String, Found> {
    let (each, maker) = (neighbours(), maker_probe());
    let socks: Vec<UdpSocket> = adapters().iter().filter_map(|(ip, _)| listen(*ip).ok()).collect();
    let to = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 3702);
    let (mut out, start, mut sent, mut buf) = (BTreeMap::new(), Instant::now(), 0, vec![0u8; 65535]);
    while !socks.is_empty() && start.elapsed() < time {
        if sent < 3 && start.elapsed() >= Duration::from_millis(500) * sent {
            sent += 1;
            for s in &socks {
                let r = crate::net::random::<16>().iter().map(|b| format!("{b:02x}")).collect::<String>();
                let id = format!("{}-{}-{}-{}-{}", &r[..8], &r[8..12], &r[12..16], &r[16..20], &r[20..]);
                let probe = PROBE.replace("ID", &id);
                let _ = s.send_to(probe.as_bytes(), to);
                let _ = s.send_to(&maker, SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 251), 37810));
                let near = |ip: &Ipv4Addr| s.local_addr().is_ok_and(|a| matches!(a.ip(), std::net::IpAddr::V4(o) if o.octets()[..3] == ip.octets()[..3]));
                for (i, ip) in each.iter().filter(|ip| near(ip)).enumerate() {
                    let _ = s.send_to(probe.as_bytes(), SocketAddrV4::new(*ip, 3702));
                    let _ = s.send_to(&maker, SocketAddrV4::new(*ip, 37810));
                    if i % 32 == 31 {
                        std::thread::sleep(Duration::from_millis(8)); // small phones and routers drop a big burst
                    }
                }
            }
        }
        for s in &socks {
            while let Ok((n, SocketAddr::V4(a))) = s.recv_from(&mut buf) {
                if start.elapsed() >= time {
                    break; // a flood of answers must not keep the search going
                }
                let ip = a.ip().to_string();
                if out.len() >= MOST && !out.contains_key(&ip) {
                    continue;
                }
                // A sender's address is easy to fake. Without this, somebody on the Wi-Fi could send the app to a server on the internet.
                if !crate::invite::at_home(&ip) {
                    continue;
                }
                if let Some(f) = read_maker(&buf[..n], &ip) {
                    let e: &mut Found = out.entry(ip).or_insert_with(|| f.clone());
                    e.says = f.says;
                    if e.model.is_empty() {
                        e.model = f.model;
                    }
                } else if let Some(mut f) = read_answer(&String::from_utf8_lossy(&buf[..n]), &ip) {
                    f.says = out.get(&ip).map(|o| o.says.clone()).unwrap_or_default();
                    out.insert(ip, f);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    out
}

/// Run `f` on many addresses at once.
fn all_at_once<T: Send, R: Send>(items: Vec<T>, workers: usize, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let queue = std::sync::Mutex::new(items.into_iter());
    let out = std::sync::Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                let Some(x) = queue.lock().unwrap().next() else { return };
                let r = f(x);
                out.lock().unwrap().push(r);
            });
        }
    });
    out.into_inner().unwrap()
}

/// The first page of a device's own website, which needs no login.
fn first_page(ip: &str) -> String {
    use std::io::Write;
    let ask = |port, tls| {
        let mut c = crate::net::Conn::open(ip, port, tls, Duration::from_secs(2)).ok()?;
        write!(c, "GET / HTTP/1.1\r\nHost: {ip}\r\nConnection: close\r\n\r\n").ok()?;
        let r = crate::net::read_reply(&mut c, &mut vec![], Duration::from_secs(3)).ok()?;
        (r.status == 200).then(|| String::from_utf8_lossy(&r.body).to_string())
    };
    ask(443, true).or_else(|| ask(80, false)).unwrap_or_default()
}

/// CP PLUS and Dahua recorders call their page "WEB SERVICE". Newer cameras of the same make leave the title empty.
fn is_recorder_page(html: &str) -> bool {
    html.to_ascii_uppercase().contains("<TITLE>WEB SERVICE")
}

/// `deep` also checks every address nearby for a video port, for cameras that stay silent.
pub fn search(deep: bool) -> Vec<Found> {
    // A lost first try is repeated by the system after one second, and once more after three. On a weak Wi-Fi that is often needed.
    let doors = std::thread::spawn(move || if deep { all_at_once(neighbours(), 256, |ip| is_open(&ip.to_string(), 554, 2600).then(|| ip.to_string())) } else { vec![] });
    let mut found = ask_everyone(Duration::from_secs(3));
    for ip in doors.join().unwrap_or_default().into_iter().flatten() {
        found.entry(ip.clone()).or_insert(Found { ip, ..Default::default() });
    }
    let quiet: Vec<String> = found.values().filter(|f| f.model.is_empty()).map(|f| f.ip.clone()).collect();
    let n = quiet.len();
    let boxes: Vec<String> = all_at_once(quiet, 16, |ip| is_recorder_page(&first_page(&ip)).then_some(ip)).into_iter().flatten().collect();
    if boxes.len() < n || n == 1 {
        boxes.iter().for_each(|ip| found.get_mut(ip).unwrap().recorder = true);
    }
    // Saved cameras are recognised by it, so only the system's own word counts, not what a device says about itself.
    all_at_once(found.into_values().collect(), 16, |f: Found| Found { mac: mac_of(&f.ip), ..f })
}

/// Which saved devices answer right now. Works away from home too, through a VPN.
/// On the local network the hardware address must match, so a login is never offered to a stranger.
pub fn answering(list: Vec<(u64, String, String)>) -> Vec<u64> {
    all_at_once(list, 16, |(id, ip, mac)| {
        // "192.168.1.9:8443" stands for a device on an unusual port, and "192.168.1.9:+8080" for one that may also be on that port.
        let (ip, port) = ip.rsplit_once(':').and_then(|(h, p)| Some((h.to_string(), Some((p.starts_with('+'), p.trim_start_matches('+').parse::<u16>().ok()?))))).unwrap_or((ip.clone(), None));
        let up = match port { Some((false, p)) => answers(&ip, &[p]), Some((true, p)) => answers(&ip, &[554, 443, p]), None => answers(&ip, &[554, 443]) };
        let same = || mac.is_empty() || !nearby(&ip) || Some(mac_of(&ip)).filter(|m| !m.is_empty()).is_none_or(|m| m == mac);
        (up && same()).then_some(id)
    }).into_iter().flatten().collect()
}

#[cfg(not(windows))]
pub fn mac_of(_: &str) -> String {
    String::new() // phones do not let apps read this
}

/// Wi-Fi name, so the app can say which network the cameras were on.
#[cfg(windows)]
pub fn wifi() -> String {
    let mut c = std::process::Command::new(windows("System32\\netsh.exe"));
    c.args(["wlan", "show", "interfaces"]);
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    let out = c.output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    out.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim() == "SSID").map(|(_, v)| v.trim().to_string()).unwrap_or_default()
}

/// The full address of a program that comes with Windows. A bare name could start a copy that somebody put next to this app.
#[cfg(windows)]
pub fn windows(program: &str) -> std::path::PathBuf {
    std::path::Path::new(&std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join(program)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_a_device_on_an_unusual_port() {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = door.local_addr().unwrap().port();
        assert_eq!(answering(vec![(7, format!("127.0.0.1:{port}"), String::new())]), [7]);
        drop(door);
        assert!(answering(vec![(7, format!("127.0.0.1:{port}"), String::new())]).is_empty());
    }

    #[test]
    fn guesses_a_recorder_from_its_page() {
        assert!(is_recorder_page("<html><head><title>WEB SERVICE</title>"));
        assert!(!is_recorder_page("<html><head><title></title>") && !is_recorder_page(""));
    }

    #[test]
    fn reads_the_makers_own_answer() {
        let p = maker_probe();
        assert_eq!((p.len(), p[16] as usize), (32 + 58, 58));
        let mut a = p[..32].to_vec();
        a.extend(br#"{"mac":"02:00:00:00:00:0a","method":"client.notifyDevInfo","params":{"deviceInfo":{"DeviceClass":"NVR","DeviceType":"CP-UNR-104F1","IPv4Address":{"IPAddress":"192.168.1.60"},"Vendor":"CPPLUS"}}}"#);
        let f = read_maker(&a, "192.168.1.60").unwrap();
        assert_eq!((f.says.as_str(), f.model.as_str(), f.brand.as_str()), ("02:00:00:00:00:0A", "CP-UNR-104F1", "CPPLUS"));
        assert!(read_maker(&p, "192.168.1.60").is_none(), "our own question is not an answer");
        assert!(read_maker(b"DHIP", "x").is_none());
    }

    #[test]
    fn reads_a_real_camera_answer() {
        let t = r#"<?xml version="1.0" encoding="utf-8" standalone="yes" ?><s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:d="http://schemas.xmlsoap.org/ws/2005/04/discovery"><s:Body><d:ProbeMatches><d:ProbeMatch><d:Scopes>onvif://www.onvif.org/location/country/India onvif://www.onvif.org/name/CPPLUS onvif://www.onvif.org/hardware/CP-UNC-TA21L3B-LQ</d:Scopes><d:XAddrs>https://192.168.1.50/onvif/device_service</d:XAddrs></d:ProbeMatch></d:ProbeMatches></s:Body></s:Envelope>"#;
        let f = read_answer(t, "192.168.1.50").unwrap();
        assert_eq!((f.brand.as_str(), f.model.as_str()), ("CPPLUS", "CP-UNC-TA21L3B-LQ"));
        assert_eq!(f.xaddr, "https://192.168.1.50/onvif/device_service");
        assert_eq!(read_answer(t, "192.168.1.99").unwrap().xaddr, "", "must not follow an address that belongs to another device");
        assert!(is_recorder("CP-UNR-104F1") && !is_recorder("CP-UNC-TA41L3B-D-LQ"));
    }

    #[test]
    fn decodes_names() {
        assert_eq!(decode("Front%20Door_1"), "Front Door 1");
        assert_eq!(decode("50%"), "50%");
        assert_eq!(decode("%zz%41é"), "%zzAé");
    }
}
