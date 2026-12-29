//! The bridge between the Android app and the camera code.
//!
//! Everything goes through one function: a name and a JSON text go in, a JSON text comes out.
//! Only video uses a second, faster way: `next` writes pictures straight into the app's buffer.
use camcore::media::{Session, Stopper};
use camcore::invite::{Invite, Seat};
use camcore::net::Fail;
use camcore::onvif::{now, Camera, Clock, Network};
use camcore::trust::Trust;
use camcore::xml::{El, TT};
use camcore::{family, find, invite, mic, recordings, rtsp};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use jni::objects::{JByteBuffer, JClass, JLongArray, JString};
use jni::sys::{jint, jlong, jstring};
use jni::JNIEnv;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

type Res<T> = Result<T, Fail>;

struct Open {
    session: Mutex<Session>,
    stop: Stopper,
}

#[derive(Default)]
struct State {
    cams: Mutex<HashMap<i64, Arc<Camera>>>,
    streams: Mutex<HashMap<i64, Arc<Open>>>,
    last: AtomicI64,
    log: Mutex<Vec<String>>,
}

fn state() -> &'static State {
    static S: OnceLock<State> = OnceLock::new();
    S.get_or_init(State::default)
}

/// Times also go to the phone's own log, because the app's log is closed to developers in a release. They hold no names.
#[cfg(target_os = "android")]
fn show(line: &str) {
    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(level: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
    }
    if let Ok(t) = std::ffi::CString::new(line) {
        unsafe { __android_log_write(4, c"cctv".as_ptr(), t.as_ptr()) };
    }
}

fn note(line: &str) {
    #[cfg(target_os = "android")]
    if line.starts_with("slow: ") || line.starts_with("connected in ") {
        show(line);
    }
    let mut l = state().log.lock().unwrap();
    if l.len() > 200 {
        l.remove(0);
    }
    l.push(line.into());
}

fn text<'a>(a: &'a Value, k: &str) -> &'a str {
    a[k].as_str().unwrap_or("")
}

fn cam(a: &Value) -> Res<Arc<Camera>> {
    state().cams.lock().unwrap().get(&a["cam"].as_i64().unwrap_or(0)).cloned().ok_or_else(|| Fail::Offline("This camera is not connected.".into()))
}

/// Change a value, or add it when the camera offers the setting but did not report a value.
fn put(e: &mut El, name: &str, v: impl ToString) {
    let v = v.to_string();
    if !e.set(name, &v) {
        e.kids.push(El::leaf(TT, name, v));
    }
}

fn picture(c: &Camera, source: &str) -> Res<Value> {
    let (now, opt) = c.picture(source)?;
    let range = |o: &El, v: f32| json!({"min": o.num("Min"), "max": o.num("Max"), "value": v});
    let mut out = Map::new();
    for k in ["Brightness", "Contrast", "ColorSaturation", "Sharpness"] {
        if let Some(o) = opt.at(k).filter(|o| o.num("Max") > o.num("Min")) {
            out.insert(k.into(), range(o, now.num(k)));
        }
    }
    let modes: Vec<&str> = opt.all("IrCutFilterModes").map(|m| m.text.as_str()).collect();
    if !modes.is_empty() {
        out.insert("IrCutFilter".into(), json!({"modes": modes, "value": now.str("IrCutFilter")}));
    }
    for k in ["WideDynamicRange", "BacklightCompensation"] {
        let Some(o) = opt.at(k) else { continue };
        if o.all("Mode").any(|m| m.text.eq_ignore_ascii_case("ON")) && now.at(k).is_some() {
            let level = o.at("Level").filter(|l| l.num("Max") > l.num("Min") && now.at(&format!("{k}/Level")).is_some());
            out.insert(k.into(), json!({"on": now.str(&format!("{k}/Mode")).eq_ignore_ascii_case("ON"), "level": level.map(|l| range(l, now.num(&format!("{k}/Level"))))}));
        }
    }
    Ok(Value::Object(out))
}

/// `set` holds only what changed: {"Brightness": 60, "WideDynamicRange": {"on": true, "level": 40}}.
fn set_picture(c: &Camera, source: &str, set: &Value) -> Res<Value> {
    let (mut now, _) = c.picture(source)?;
    let Some(set) = set.as_object() else { return Ok(json!({})) };
    for (k, v) in set {
        if let Some(on) = v["on"].as_bool() {
            now.set(&format!("{k}/Mode"), if on { "ON" } else { "OFF" });
            if let Some(l) = v["level"].as_f64() {
                now.set(&format!("{k}/Level"), l.round());
            }
        } else if let Some(n) = v.as_f64() {
            put(&mut now, k, n.round());
        } else if let Some(s) = v.as_str() {
            put(&mut now, k, s);
        }
    }
    let parts: Vec<El> = now.kids.into_iter().filter(|e| set.contains_key(&e.name)).collect();
    c.set_picture(source, &parts).map(|_| json!({}))
}

fn encoder(c: &Camera, id: &str) -> Res<Value> {
    let (e, codecs) = c.encoder(id)?;
    Ok(json!({"id": id, "codec": e.str("Encoding"), "w": e.num("Resolution/Width"), "h": e.num("Resolution/Height"),
        "fps": e.num("RateControl/FrameRateLimit"), "rate": e.num("RateControl/BitrateLimit"),
        "options": codecs.iter().map(|c| json!({"codec": c.name, "sizes": c.sizes, "fps": c.fps, "min": c.rate.0, "max": c.rate.1})).collect::<Vec<_>>()}))
}

fn set_encoder(c: &Camera, a: &Value) -> Res<Value> {
    let (mut e, codecs) = c.encoder(text(a, "id"))?;
    let want = text(a, "codec");
    if let Some(o) = codecs.iter().find(|c| c.name == want) {
        e.set("Encoding", want);
        // A profile of the other format would be refused.
        if !o.profiles.is_empty() && !o.profiles.iter().any(|p| p == e.attr("Profile")) {
            let p = o.profiles.iter().find(|p| *p == "Main").unwrap_or(&o.profiles[0]).clone();
            e.set_attr("Profile", &p);
        }
    }
    for (k, path) in [("w", "Resolution/Width"), ("h", "Resolution/Height"), ("fps", "RateControl/FrameRateLimit"), ("rate", "RateControl/BitrateLimit")] {
        if let Some(v) = a[k].as_f64().filter(|v| *v > 0.0) {
            e.set(path, v.round());
        }
    }
    c.set_encoder(&e).map(|_| json!({}))
}

/// What the app knows about this device from before.
fn trust(a: &Value) -> Trust {
    Trust::from_text(text(a, "trust"))
}

fn keep(c: Camera) -> i64 {
    let id = state().last.fetch_add(1, Relaxed) + 1;
    state().cams.lock().unwrap().insert(id, Arc::new(c));
    id
}

fn join(a: &Value) -> Res<Value> {
    let door = (a["port"].as_u64().unwrap_or(443) as u16, a["tls"].as_bool().unwrap_or(true));
    let c = family::join(text(a, "ip"), door, text(a, "user"), text(a, "pass"), text(a, "profile"), &trust(a))?;
    Ok(json!({"near": find::nearby(text(a, "ip")), "trust": c.trust.text(), "cam": keep(c)}))
}

fn read_invite(a: &Value) -> Res<Invite> {
    Invite::read(text(a, "link")).ok_or_else(|| Fail::Other("This is not a complete invite.".into()))
}

fn play(a: &Value) -> Res<Value> {
    let c = cam(a)?;
    let d = match a["from"].as_str() {
        Some(t) => {
            let path = recordings::address(a["channel"].as_u64().unwrap_or(1) as u32, t).ok_or_else(|| Fail::Other("This time is not valid.".into()))?;
            // Old video comes from the same door as live video.
            rtsp::dial_path(&c, rtsp::door(&c, text(a, "profile"))?.0, &path)?
        }
        None => rtsp::dial(&c, text(a, "profile"))?,
    };
    let s = Session::open(d, a["sound"].as_bool().unwrap_or(false))?;
    let track = |t: &camcore::media::Track| json!({"mime": t.kind.mime(), "clock": t.clock, "channels": t.channels, "setup": B64.encode(&t.setup)});
    let mut out = json!({"video": track(&s.video), "sound": s.sound.as_ref().map(track), "trust": c.trust.text()});
    let id = state().last.fetch_add(1, Relaxed) + 1;
    let open = Open { stop: s.stopper()?, session: Mutex::new(s) };
    state().streams.lock().unwrap().insert(id, Arc::new(open));
    out["stream"] = json!(id);
    Ok(out)
}

fn stop(id: i64) {
    let s = state().streams.lock().unwrap().remove(&id);
    if let Some(s) = s {
        s.stop.stop();
    }
}

pub fn run(op: &str, a: &Value) -> Res<Value> {
    let done = |_| json!({});
    Ok(match op {
        "search" => json!(find::search(a["deep"].as_bool().unwrap_or(false)).iter().map(|f| json!({"ip": f.ip, "brand": f.brand, "model": f.model, "xaddr": f.xaddr, "recorder": f.recorder})).collect::<Vec<_>>()),
        "answering" => {
            let ips: Vec<String> = a["ips"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            let up = find::answering(ips.iter().enumerate().map(|(i, ip)| (i as u64, ip.clone(), String::new())).collect());
            json!(ips.iter().enumerate().map(|(i, ip)| json!({"ip": ip, "up": up.contains(&(i as u64)), "near": find::nearby(ip.split(':').next().unwrap_or(""))})).collect::<Vec<_>>())
        }
        "same" => json!(camcore::net::same_device(&trust(a), text(a, "ip"))),
        "connect" => {
            let c = Camera::connect(text(a, "ip"), text(a, "xaddr"), text(a, "user"), text(a, "pass"), &trust(a))?;
            let (i, ch) = std::thread::scope(|t| {
                let i = t.spawn(|| c.info());
                let ch = c.channels();
                (i.join().unwrap_or_else(|_| Err(Fail::Other("Something went wrong in the app.".into()))), ch)
            });
            let (i, ch) = (i?, ch?);
            json!({"trust": c.trust.text(), "cam": keep(c), "near": find::nearby(text(a, "ip")), "recorder": find::is_recorder(&i.model) || ch.len() > 1, "maker": i.maker, "model": i.model, "firmware": i.firmware, "serial": i.serial,
                "channels": ch.iter().map(|c| json!({"source": c.source, "vsc": c.vsc, "streams": c.streams.iter().map(|s| json!({"profile": s.profile, "encoder": s.encoder, "w": s.w, "h": s.h})).collect::<Vec<_>>()})).collect::<Vec<_>>()})
        }
        "join" => join(a)?,
        "members" => json!(family::members(&*cam(a)?)?.iter().map(|m| json!({"name": m.name, "memo": m.memo, "admin": m.admin})).collect::<Vec<_>>()),
        "invite" => {
            let c = cam(a)?;
            let (user, pass) = family::invite(&c, text(a, "name"))?;
            let (port, tls) = c.web().unwrap_or((443, true));
            json!({"user": user, "pass": pass, "port": port, "tls": tls, "rtsp": rtsp::door(&c, text(a, "profile"))?.0})
        }
        "make_link" => {
            let num = |k: &str| a[k].as_u64().unwrap_or(0) as u16;
            let i = Invite { name: text(a, "name").into(), host: text(a, "ip").into(), port: num("port"), tls: a["tls"].as_bool().unwrap_or(true), rtsp: num("rtsp"), user: text(a, "user").into(), to: text(a, "to").into(), trust: text(a, "trust").into(),
                cameras: a["cameras"].as_array().into_iter().flatten().map(|c| { let n = |k: &str| c[k].as_u64().unwrap_or(0) as u32; Seat { number: n("number"), name: text(c, "name").into(), w: n("w"), h: n("h") } }).collect(), ..Default::default() };
            // A new link with a longer code would hold the same password as the old link, so it would not lock that one.
            if text(a, "code").len() == 6 {
                return Err(Fail::Other("This invite was made with an older version. Remove this person and invite them again.".into()));
            }
            let code = Some(text(a, "code").to_string()).filter(|c| c.len() == 8).unwrap_or_else(invite::new_code);
            json!({"link": i.link(text(a, "pass"), &code), "code": code})
        }
        "read_link" => {
            let i = read_invite(a)?;
            json!({"name": i.name, "ip": i.host, "port": i.port, "tls": i.tls, "user": i.user, "to": i.to, "trust": i.trust, "digits": i.digits,
                "cameras": i.cameras.iter().map(|c| json!({"number": c.number, "name": c.name, "w": c.w, "h": c.h, "main": i.profile(c.number, false), "small": i.profile(c.number, true)})).collect::<Vec<_>>()})
        }
        "open_link" => json!(read_invite(a)?.open(text(a, "code"))?),
        "uninvite" => family::remove(&*cam(a)?, text(a, "user")).map(done)?,
        "qr" => {
            let q = qrcode::QrCode::with_error_correction_level(text(a, "text"), qrcode::EcLevel::L).map_err(|_| Fail::Other("This text is too long for a QR code.".into()))?;
            json!({"size": q.width(), "dots": q.to_colors().iter().map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' }).collect::<String>()})
        }
        "disconnect" => {
            state().cams.lock().unwrap().remove(&a["cam"].as_i64().unwrap_or(0));
            json!({})
        }
        "play" => play(a)?,
        "stop" => {
            stop(a["stream"].as_i64().unwrap_or(0));
            json!({})
        }
        "picture" => picture(&*cam(a)?, text(a, "source"))?,
        "set_picture" => set_picture(&*cam(a)?, text(a, "source"), &a["set"])?,
        "encoder" => encoder(&*cam(a)?, text(a, "id"))?,
        "set_encoder" => set_encoder(&*cam(a)?, a)?,
        "mic" => {
            let m = mic::mic(&*cam(a)?, a["channel"].as_u64().unwrap_or(1) as u32)?;
            json!({"on": m.on, "volume": m.volume})
        }
        "set_mic" => mic::set_mic(&*cam(a)?, a["channel"].as_u64().unwrap_or(1) as u32, a["on"].as_bool(), a["volume"].as_f64().map(|v| v.round() as u8)).map(done)?,
        "texts" => json!(cam(a)?.texts(text(a, "vsc"))?.iter().filter(|e| e.str("TextString/Type") == "Plain").map(|e| e.str("TextString/PlainText")).collect::<Vec<_>>()),
        "set_text" => {
            let c = cam(a)?;
            let mut all: Vec<El> = c.texts(text(a, "vsc"))?.into_iter().filter(|e| e.str("TextString/Type") == "Plain").collect();
            let e = all.get_mut(a["index"].as_u64().unwrap_or(0) as usize).ok_or_else(|| Fail::Other("This text is gone from the camera.".into()))?;
            put(e.at_mut("TextString").unwrap(), "PlainText", text(a, "text"));
            c.set_text(e).map(done)?
        }
        "network" => {
            let n = cam(a)?.network()?;
            json!({"dhcp": n.dhcp, "ip": n.ip, "mask": camcore::onvif::mask_of(n.prefix), "gateway": n.gateway, "dns": n.dns})
        }
        "set_network" => {
            let c = cam(a)?;
            let old = c.network()?;
            let n = Network::checked(&old, a["dhcp"].as_bool().unwrap_or(old.dhcp), text(a, "ip"), text(a, "mask"), text(a, "gateway"),
                &a["dns"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default()).map_err(Fail::Other)?;
            if !n.dhcp && n.ip != old.ip && [80, 443, 554].iter().any(|p| camcore::net::is_open(&n.ip, *p, 700)) {
                return Err(Fail::Other(format!("Another device already uses {}.", n.ip)));
            }
            json!({"restart": c.set_network(&n)?})
        }
        "clock" => {
            let k = cam(a)?.clock()?;
            json!({"gap": k.utc.map(|u| u - now()), "auto": k.auto, "zone": k.zone, "server": k.server})
        }
        "set_clock" => {
            let c = cam(a)?;
            let old = c.clock()?;
            let auto = a["auto"].as_bool().unwrap_or(false);
            let server = Some(text(a, "server")).filter(|s| !s.is_empty()).unwrap_or(if old.server.is_empty() { "pool.ntp.org" } else { &old.server }).to_string();
            c.set_clock(&Clock { auto, server, ..old.clone() }).map(done)?
        }
        "restart" => cam(a)?.restart().map(done)?,
        "help" => json!(camcore::help("a").iter().map(|(t, l)| json!({"title": t, "list": l.iter().map(|(q, a)| json!({"q": q, "a": a})).collect::<Vec<_>>()})).collect::<Vec<_>>()),
        "names" => json!(recordings::names(&*cam(a)?)?),
        "recordings" => json!(recordings::day(&*cam(a)?, a["channel"].as_u64().unwrap_or(1) as u32, text(a, "day"))?.iter().map(|p| json!({"start": p.start, "end": p.end, "motion": p.motion})).collect::<Vec<_>>()),
        "log" => json!(std::mem::take(&mut *state().log.lock().unwrap())),
        _ => return Err(Fail::Other(format!("Unknown request {op}"))),
    })
}

/// The answer, or {"error": "...", "kind": "login" | "offline" | "cut" | "unsupported" | "changed" | "other"}.
pub fn answer(op: &str, args: &str) -> String {
    let a = serde_json::from_str(args).unwrap_or(Value::Null);
    let began = Instant::now();
    let r = std::panic::catch_unwind(|| run(op, &a)).unwrap_or_else(|_| Err(Fail::Other("Something went wrong in the app.".into())));
    if began.elapsed().as_millis() > 1000 && op != "search" {
        note(&format!("slow: {op} took {} ms", began.elapsed().as_millis()));
    }
    match r {
        Ok(v) => json!({ "ok": v }).to_string(),
        Err(e) => {
            let kind = match e { Fail::Login(_) => "login", Fail::Offline(_) => "offline", Fail::Cut(_) => "cut", Fail::Unsupported(_) => "unsupported", Fail::Changed(_) => "changed", Fail::Other(_) => "other" };
            note(&format!("{op}: {e}"));
            json!({"error": e.to_string(), "kind": kind}).to_string()
        }
    }
}

/// Wait for the next picture. Returns its size, or -1 at the end and -2 when `buf` is too small.
/// `meta` receives the time in microseconds, 1 for video or 0 for sound, and 1 for a key picture.
pub fn next(id: i64, buf: &mut [u8], meta: &mut [i64; 3]) -> i32 {
    let s = state().streams.lock().unwrap().get(&id).cloned();
    let Some(s) = s else { return -1 };
    let r = s.session.lock().unwrap().next();
    match r {
        Ok(p) if p.data.len() > buf.len() => -2,
        Ok(p) => {
            buf[..p.data.len()].copy_from_slice(&p.data);
            *meta = [p.time, p.video as i64, p.key as i64];
            p.data.len() as i32
        }
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "system" fn Java_app_cctvmanager_Core_call<'a>(mut env: JNIEnv<'a>, _: JClass<'a>, op: JString<'a>, args: JString<'a>) -> jstring {
    camcore::set_log(note);
    let get = |env: &mut JNIEnv, s: &JString| env.get_string(s).map(String::from).unwrap_or_default();
    let (op, args) = (get(&mut env, &op), get(&mut env, &args));
    env.new_string(answer(&op, &args)).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_app_cctvmanager_Core_next<'a>(env: JNIEnv<'a>, _: JClass<'a>, id: jlong, buf: JByteBuffer<'a>, meta: JLongArray<'a>) -> jint {
    let (Ok(p), Ok(n)) = (env.get_direct_buffer_address(&buf), env.get_direct_buffer_capacity(&buf)) else { return -1 };
    // The app keeps this buffer for one stream and does not touch it during the call.
    let data = unsafe { std::slice::from_raw_parts_mut(p, n) };
    let mut m = [0i64; 3];
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| next(id, data, &mut m))).unwrap_or(-1);
    let _ = env.set_long_array_region(&meta, 0, &m);
    r
}
