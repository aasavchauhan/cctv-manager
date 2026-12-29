//! The app itself: the list of devices, background jobs, and the window around the pages.
use crate::find::{self, Found};
use crate::family::{InviteForm, JoinForm, People};
use crate::home::{still_file, Stills};
use crate::live::Live;
use crate::net::Fail;
use crate::old::Old;
use crate::onvif::{Camera, Channel, Info, Res, Stream};
use crate::settings::Setup;
use crate::store::{dir, log, protect, unprotect, Data, Saved};
use crate::theme::*;
use crate::video::Source;
use camcore::trust::Trust;
use eframe::egui::{self, Align, Color32, Context, Key, Layout, RichText, Ui};
use std::net::Ipv4Addr;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Act = Box<dyn FnOnce(&mut App) + Send>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Home,
    Live,
    Recordings,
    Family,
    Devices,
    /// The settings of one camera.
    Setup,
    /// The settings of the app.
    About,
    Help,
    Credits,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    Offline,
    /// Answers, but nobody signed in yet.
    Found,
    SigningIn,
    Ready,
    Refused,
    /// It does not look like the device from the first sign-in. It got no password.
    Changed,
    Trouble(String),
}

#[derive(Clone)]
pub struct Dev {
    pub id: u64,
    pub s: Saved,
    pub status: Status,
    pub cam: Option<Arc<Camera>>,
    pub info: Info,
    pub channels: Vec<Channel>,
    /// This PC is on the same local network.
    pub near: bool,
    /// How often in a row a signed-in device did not answer.
    missed: u8,
    /// Another device in the list has the same hardware address, as behind a Wi-Fi extender.
    twin: bool,
}

impl Dev {
    pub fn title(&self) -> &str {
        [&self.s.name, &self.s.model, &self.s.ip].into_iter().find(|s| !s.is_empty()).map(|s| s.as_str()).unwrap_or("Device")
    }
    pub fn recorder(&self) -> bool {
        self.s.guest || find::is_recorder(&self.s.model) || self.channels.len() > 1
    }
    /// Its place on the recorder, from 1.
    pub fn number(&self, i: usize) -> u32 {
        self.s.seats.get(i).map(|s| s.number).unwrap_or(i as u32 + 1)
    }
    pub fn channel_name(&self, i: usize) -> String {
        self.s.titles.get(i).filter(|t| !t.trim().is_empty()).cloned().unwrap_or_else(|| format!("Camera {}", self.number(i)))
    }
    pub fn channel_title(&self, i: usize) -> String {
        if self.channels.len() < 2 { self.title().into() } else { self.channel_name(i) }
    }
    /// What to play: live, or old video from a moment on.
    pub fn source(&self, ch: usize, big: bool, from: Option<String>) -> Option<Source> {
        let s = &self.channels.get(ch)?.streams;
        Some(Source { cam: self.cam.clone()?, profile: if big { s.first() } else { s.last() }?.profile.clone(), old: from.map(|t| (self.number(ch), t)) })
    }
    /// How to ask whether it is there: number, address and hardware address. The last one is left out when a certificate will show
    /// that it is the same device, because Wi-Fi extenders put their own hardware address in front of cameras.
    fn asked(&self) -> (u64, String, String) {
        let trust = Trust::from_text(&self.s.trust);
        let ip = if self.s.guest && self.s.port > 0 { format!("{}:{}", self.s.ip, self.s.port) }
            else if let Some(d) = trust.door() { format!("{}:+{}", self.s.ip, d.port) } // some have neither of the usual ports
            else { self.s.ip.clone() };
        (self.id, ip, if trust.sealed() { String::new() } else { self.s.mac.clone() })
    }
    /// A name for saved choices that survives an address change.
    pub fn key(&self) -> &str {
        if self.s.mac.is_empty() || self.twin { &self.s.ip } else { &self.s.mac }
    }
    /// It answers, so sign in. An invite without its password ended earlier, and there is nothing that this person could type.
    fn there(&self) -> Status {
        if self.s.guest && self.s.secret.is_empty() { Status::Refused } else { Status::Found }
    }
}

/// Which saved device each found one is. None: it is new.
fn matching(saved: &[Saved], found: &[Found]) -> Vec<Option<usize>> {
    let sure: Vec<Option<usize>> = found.iter().map(|f| {
        // With the same hardware address it may have moved. But a Wi-Fi extender shows its own for every camera behind it, and then it says nothing.
        let one = !f.mac.is_empty() && found.iter().filter(|x| x.mac == f.mac).count() == 1 && saved.iter().filter(|s| !s.guest && s.mac == f.mac).count() == 1;
        // Somebody whose hardware address is not known answers at the old place: it may still be the device itself.
        let moved = |s: &Saved| s.ip == f.ip || !found.iter().any(|x| x.ip == s.ip && x.mac.is_empty());
        saved.iter().position(|s| one && !s.guest && s.mac == f.mac && moved(s))
    }).collect();
    found.iter().zip(&sure).map(|(f, by_mac)| {
        // Whoever was recognised by its hardware address is not also the newcomer at its old place.
        let free = |i: usize| !sure.contains(&Some(i));
        let by_ip = || saved.iter().enumerate().position(|(i, s)| free(i) && s.ip == f.ip && !s.guest && (s.mac.is_empty() || f.mac.is_empty() || s.mac == f.mac || Trust::from_text(&s.trust).sealed()));
        by_mac.or_else(by_ip).or_else(|| saved.iter().position(|s| s.ip == f.ip && s.guest))
    }).collect()
}

pub enum Dialog {
    SignIn { id: u64, user: String, pass: String, show: bool, remember: bool, others: bool },
    AddIp { ip: String, error: String },
    Rename { id: u64, name: String },
    Confirm { title: String, text: String, yes: String, act: Option<Act> },
    Invite(InviteForm),
    Join(JoinForm),
}

pub struct App {
    pub ctx: Context,
    tx: Sender<Act>,
    rx: Receiver<Act>,
    pub data: Data,
    pub devs: Vec<Dev>,
    next_id: u64,
    pub page: Page,
    pub searching: bool,
    pub searched: bool,
    pub wifi: String,
    adapters: Vec<(Ipv4Addr, Ipv4Addr)>,
    checked: Instant,
    /// Asking the missing devices again.
    pub retrying: bool,
    notes: Vec<(String, bool, Instant)>,
    pub dialog: Option<Dialog>,
    fresh_dialog: bool,
    pub live: Live,
    pub setup: Setup,
    pub old: Old,
    pub family: People,
    pub stills: Stills,
    pub still_busy: bool,
    /// The part that plays video did not come along.
    pub no_video: bool,
    pub full: bool,
    /// The size of the screen was looked at.
    sized: bool,
    /// Since when the window is minimised, and whether video was stopped because of that.
    small: Option<Instant>,
    asleep: bool,
    /// What Windows was asked to keep on.
    awake: u32,
    /// When the signed-in devices were last asked whether they are still there.
    greeted: Instant,
    pub full_since: Instant,
    unsaved: bool,
    /// For the short fade between pages.
    shown: (Page, Instant),
    looked: Instant,
    #[cfg(feature = "selftest")]
    pub test: crate::selftest::Test,
}

impl App {
    pub fn new(ctx: &Context) -> App {
        style(ctx);
        let (tx, rx) = channel();
        let data = Data::load();
        let mut a = App {
            ctx: ctx.clone(), tx, rx, devs: vec![], next_id: 1, page: Page::Home, searching: false, searched: false, wifi: String::new(),
            adapters: vec![], checked: Instant::now(), retrying: false, notes: vec![], dialog: None, fresh_dialog: false, live: Live::default(), setup: Setup::default(), full: false, sized: false, small: None, asleep: false, awake: 0, greeted: Instant::now(), full_since: Instant::now(), unsaved: false, data,
            old: Old::default(), family: People::default(), stills: Stills::default(), still_busy: false, no_video: !crate::video::ffmpeg().exists(), shown: (Page::Home, Instant::now()), looked: Instant::now(),
            #[cfg(feature = "selftest")]
            test: Default::default(),
        };
        set_look(ctx, a.data.look);
        follow(ctx);
        for s in a.data.devices.clone() {
            a.add(s);
        }
        let keys = a.keys();
        a.rekey(keys);
        if a.data.damaged {
            a.note("Some saved cameras could not be read. Please add them again.", true);
        }
        a.search(false);
        a
    }

    // ---- background work ------------------------------------------------
    /// Run `work` on another thread, then `then` back here with the result.
    pub fn bg<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut App, T) + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let act: Act = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
                Ok(r) => Box::new(move |a| then(a, r)),
                Err(_) => Box::new(App::broke),
            };
            let _ = tx.send(act);
            ctx.request_repaint();
        });
    }

    /// Something in the background broke. Nothing may say "Searching" or "Signing in" for ever because of it.
    fn broke(&mut self) {
        (self.searching, self.retrying, self.still_busy, self.family) = (false, false, false, Default::default());
        self.setup.broke();
        for d in self.devs.iter_mut().filter(|d| d.status == Status::SigningIn) {
            d.status = Status::Trouble("Something went wrong in the app.".into());
        }
        if let Some(Dialog::Invite(InviteForm { busy: true, .. }) | Dialog::Join(JoinForm { busy: true, .. })) = self.dialog {
            self.dialog = None;
        }
        self.note("Something went wrong in the app. Please try again.", true);
    }

    pub fn sender(&self) -> (Sender<Act>, Context) {
        (self.tx.clone(), self.ctx.clone())
    }

    pub fn note(&mut self, text: impl Into<String>, bad: bool) {
        let text = text.into();
        self.notes.retain(|n| n.0 != text);
        self.notes.push((text, bad, Instant::now()));
    }

    pub fn dev(&self, id: u64) -> Option<&Dev> {
        self.devs.iter().find(|d| d.id == id)
    }

    pub fn dev_mut(&mut self, id: u64) -> Option<&mut Dev> {
        self.devs.iter_mut().find(|d| d.id == id)
    }

    pub fn add(&mut self, s: Saved) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.devs.push(Dev { id, s, status: Status::Offline, cam: None, info: Info::default(), channels: vec![], near: false, missed: 0, twin: false });
        id
    }

    fn keys(&self) -> Vec<(u64, String)> {
        self.devs.iter().map(|d| (d.id, d.key().to_string())).collect()
    }

    /// The names of the family and the choices for Live are saved under the key of a device. Take them along when it changed.
    fn rekey(&mut self, before: Vec<(u64, String)>) {
        let macs: Vec<String> = self.devs.iter().filter(|d| !d.s.guest && !d.s.mac.is_empty()).map(|d| d.s.mac.clone()).collect();
        for d in &mut self.devs {
            d.twin = !d.s.guest && macs.iter().filter(|m| **m == d.s.mac).count() > 1;
        }
        let now = self.keys();
        for (id, old) in before.into_iter().filter(|b| !b.1.is_empty()) {
            let Some(new) = now.iter().find(|n| n.0 == id).map(|n| n.1.clone()).filter(|n| *n != old) else { continue };
            self.data.people.iter_mut().filter(|p| p.device == old).for_each(|p| p.device = new.clone());
            let of = |k: &str| k.rsplit_once('/').is_some_and(|x| x.0 == old);
            let choices: Vec<(String, bool)> = self.data.shown.iter().filter(|(k, _)| of(k)).map(|(k, v)| (k.replacen(&old, &new, 1), *v)).collect();
            for (k, v) in choices {
                self.data.shown.entry(k).or_insert(v);
            }
        }
        // Another device may still use the old one.
        self.data.shown.retain(|k, _| k.rsplit_once('/').is_none_or(|(k, _)| now.iter().any(|n| n.1 == k)));
    }

    pub fn save(&mut self) {
        for d in &mut self.devs {
            if let Some(c) = &d.cam {
                d.s.trust = c.trust.text();
            }
        }
        self.data.devices = self.devs.iter().map(|d| d.s.clone()).collect();
        let ok = self.data.save();
        if !ok && !self.unsaved {
            self.note("The app could not save your changes on this PC. Is the disk full?", true);
        }
        self.unsaved = !ok;
    }

    // ---- finding --------------------------------------------------------
    pub fn search(&mut self, deep: bool) {
        if self.searching {
            return;
        }
        self.searching = true;
        self.checked = Instant::now();
        let known: Vec<_> = self.devs.iter().map(Dev::asked).collect();
        self.bg(move || {
            let adapters = find::adapters();
            // The test build stays away from real cameras: it signs in with made-up passwords.
            let found = if cfg!(feature = "selftest") { vec![] } else { find::search(deep) };
            let quiet = known.into_iter().filter(|k| !found.iter().any(|f| f.ip == k.1.split(':').next().unwrap_or(""))).collect();
            (found, find::answering(quiet), if cfg!(feature = "selftest") { "Home Wi-Fi".into() } else { find::wifi() }, adapters)
        }, |a, (found, up, wifi, adapters)| a.found(found, up, wifi, adapters));
    }

    fn found(&mut self, found: Vec<Found>, up: Vec<u64>, wifi: String, adapters: Vec<(Ipv4Addr, Ipv4Addr)>) {
        let mut here = up;
        let saved: Vec<Saved> = self.devs.iter().map(|d| d.s.clone()).collect();
        let ids: Vec<u64> = self.devs.iter().map(|d| d.id).collect();
        let keys = self.keys();
        for (f, at) in found.iter().zip(matching(&saved, &found)).map(|(f, at)| (f.clone(), at)) {
            let id = match at {
                Some(i) => ids[i],
                None => self.add(Saved::default()),
            };
            let d = self.dev_mut(id).unwrap();
            if d.s.guest {
                // It came with an invite, and only that says what it is. Here another device may have the same address.
                d.s.network = wifi.clone();
                here.extend(self.devs.iter().filter(|d| d.s.guest && d.s.ip == f.ip).map(|d| d.id));
                continue;
            }
            if !d.s.ip.is_empty() && d.s.ip != f.ip {
                let t = format!("{} moved from {} to {}.", d.title(), d.s.ip, f.ip);
                (d.status, d.cam) = (Status::Offline, None);
                self.note(t, false);
            }
            let d = self.dev_mut(id).unwrap();
            // It has the address of a saved device, but not its hardware address. The certificate decides whether it is that one, so do not mix them up before.
            let strange = !d.s.mac.is_empty() && !f.mac.is_empty() && d.s.mac != f.mac;
            let f = if strange { Found { ip: f.ip, ..Default::default() } } else { f };
            for (to, from) in [(&mut d.s.ip, f.ip), (&mut d.s.mac, f.mac), (&mut d.s.brand, f.brand), (&mut d.s.model, f.model), (&mut d.s.xaddr, f.xaddr)] {
                if !from.is_empty() {
                    *to = from;
                }
            }
            d.s.network = wifi.clone();
            // The same recorder can be in the list twice, once as a shared one.
            let (ip, mac) = (d.s.ip.clone(), d.s.mac.clone());
            here.push(id);
            here.extend(self.devs.iter().filter(|d| d.s.ip == ip && (d.s.mac.is_empty() || mac.is_empty() || d.s.mac == mac)).map(|d| d.id));
        }
        self.rekey(keys);
        let mut sign = vec![];
        for d in &mut self.devs {
            d.near = find::nearby(&d.s.ip);
            if !here.contains(&d.id) {
                if d.status != Status::SigningIn {
                    (d.status, d.cam) = (Status::Offline, None);
                }
            } else if matches!(d.status, Status::Offline | Status::Trouble(_)) {
                d.status = d.there();
                sign.push((d.id, d.s.user.clone(), unprotect(&d.s.secret)));
            }
        }
        for (id, user, pass) in sign {
            if !pass.is_empty() {
                self.sign_in(id, user, pass, true, false);
            }
        }
        (self.searching, self.searched, self.wifi, self.adapters) = (false, true, wifi, adapters);
        self.save();
    }

    /// Asks the missing devices again. `asked`: the user pressed the button, so say how it went.
    pub fn retry(&mut self, asked: bool) {
        let lost: Vec<_> = self.devs.iter().filter(|d| !d.s.user.is_empty() && (d.status == Status::Offline || asked && matches!(d.status, Status::Trouble(_))))
            .map(Dev::asked).collect();
        if self.retrying || self.searching || lost.is_empty() {
            return;
        }
        self.retrying = true;
        let names: Vec<String> = lost.iter().filter_map(|l| self.dev(l.0)).map(|d| d.title().to_string()).collect();
        self.bg(move || find::answering(lost), move |a, up| {
            a.retrying = false;
            if asked && up.is_empty() {
                a.note(format!("Still no answer from {}. Check the power and the cable.", names.join(", ")), true);
            }
            for id in up {
                let Some(d) = a.dev_mut(id).filter(|d| matches!(d.status, Status::Offline | Status::Trouble(_))) else { continue };
                (d.near, d.status) = (find::nearby(&d.s.ip), d.there());
                let (user, pass) = (d.s.user.clone(), unprotect(&d.s.secret));
                if !pass.is_empty() {
                    a.sign_in(id, user, pass, true, false);
                }
            }
        });
    }

    // ---- signing in -----------------------------------------------------
    /// One try only: cameras lock the account after several wrong passwords.
    pub fn sign_in(&mut self, id: u64, user: String, pass: String, remember: bool, others: bool) {
        let Some(d) = self.dev_mut(id) else { return };
        if d.status == Status::SigningIn || pass.is_empty() {
            return;
        }
        d.status = Status::SigningIn;
        let s = d.s.clone();
        let (u, p) = (user.clone(), pass.clone());
        self.bg(move || -> Res<_> {
            let trust = Trust::from_text(&s.trust);
            if s.guest {
                let first = s.seats.first().ok_or_else(|| Fail::Other("This invite is not complete.".into()))?;
                let cam = camcore::family::join(&s.ip, (s.port, s.tls), &u, &p, &first.small, &trust)?;
                let stream = |profile: &str, w, h| Stream { profile: profile.into(), w, h, ..Default::default() };
                let ch = s.seats.iter().map(|c| Channel { streams: vec![stream(&c.main, c.w, c.h), stream(&c.small, 704, 576)], ..Default::default() }).collect();
                return Ok((cam, Info { model: s.model, ..Default::default() }, ch, s.mac, s.titles));
            }
            let cam = Camera::connect(&s.ip, &s.xaddr, &u, &p, &trust)?;
            let (info, ch) = std::thread::scope(|t| {
                let info = t.spawn(|| cam.info());
                let ch = cam.channels();
                (info.join().unwrap_or_else(|_| Err(Fail::Other("Something went wrong in the app.".into()))), ch)
            });
            let (info, ch) = (info?, ch?);
            let titles = if ch.len() > 1 { camcore::recordings::names(&cam).unwrap_or(s.titles) } else { vec![] };
            Ok((cam, info, ch, if s.mac.is_empty() { find::mac_of(&s.ip) } else { s.mac }, titles))
        }, move |a, r| {
            let keys = a.keys();
            let Some(d) = a.dev_mut(id) else { return };
            match r {
                Ok((cam, info, ch, mac, titles)) => {
                    log(&format!("signed in: {} {} firmware {} channels {}", d.s.ip, info.model, info.firmware,
                                 ch.iter().map(|c| c.streams.iter().map(|s| format!("{}x{}", s.w, s.h)).collect::<Vec<_>>().join("/")).collect::<Vec<_>>().join(", ")));
                    (d.status, d.cam, d.channels) = (Status::Ready, Some(Arc::new(cam)), ch);
                    if d.s.model.is_empty() { d.s.model = info.model.clone(); }
                    if d.s.brand.is_empty() { d.s.brand = info.maker.clone(); }
                    (d.info, d.s.mac, d.s.user, d.s.titles) = (info, mac, user.clone(), titles);
                    d.s.secret = if remember { protect(&pass) } else { String::new() };
                    a.rekey(keys);
                    if others {
                        let rest: Vec<u64> = a.devs.iter().filter(|x| x.status == Status::Found).map(|x| x.id).collect();
                        rest.into_iter().for_each(|x| a.sign_in(x, user.clone(), pass.clone(), remember, false));
                    }
                }
                Err(e) => {
                    log(&format!("sign in {}: {e}", d.s.ip));
                    d.cam = None;
                    let t = format!("{}: {e}", d.title());
                    // A saved device that is still starting, for example after a power cut. No login was sent, so the app asks again by itself.
                    let quiet = matches!(e, Fail::Offline(_)) && !d.s.secret.is_empty();
                    d.status = match e {
                        Fail::Offline(_) => Status::Offline,
                        Fail::Login(_) => {
                            d.s.secret.clear(); // do not try a refused password again at the next start
                            Status::Refused
                        }
                        Fail::Changed(_) => Status::Changed,
                        e => Status::Trouble(e.to_string()),
                    };
                    if !quiet {
                        a.note(t, true);
                    }
                }
            }
            a.save();
        });
    }

    /// Video found out that the login does not work any more, or that this is another device.
    pub fn refused(&mut self, id: u64, why: &str) {
        let Some(d) = self.dev_mut(id) else { return };
        if d.status == Status::Ready {
            d.cam = None;
            let t = if why == "changed" {
                d.status = Status::Changed;
                format!("{} does not look like the same device any more.", d.title())
            } else {
                d.status = Status::Refused;
                d.s.secret.clear();
                format!("{} refused the login. Sign in again.", d.title())
            };
            self.note(t, true);
            self.save();
        }
    }

    /// Help with a device that refused the password or looks different.
    pub fn open_trouble(&mut self, id: u64) {
        let Some(d) = self.dev(id) else { return };
        if d.s.guest && d.status == Status::Changed {
            let text = format!("It has the same address as {}, but it is not the one from your invite. The app has not sent your login. Join the Wi-Fi of the person who invited you, or turn on the VPN to it. If they have a new recorder, ask for a new invite.", d.title());
            return self.ask("Another device answers here", text, "I have a new invite", |a| a.open_join());
        }
        if d.status != Status::Changed {
            if d.s.guest {
                // There is no password that this person could type.
                let title = format!("Your invite for {} does not work any more", d.title());
                return self.ask(&title, "The owner may have removed it. Ask them for a new invite.", "I have a new invite", |a| a.open_join());
            }
            return self.open_sign_in(id);
        }
        let title = format!("Is this still {}?", d.title());
        self.ask(&title, "Its digital ID is not the one from your first sign-in, so the app has not sent your password. This is normal after an update, a reset or a replacement. If none of that happened, press Cancel and check your network.", "Yes, it is mine", move |a| {
            let Some(d) = a.dev_mut(id) else { return };
            d.s.trust.clear();
            d.status = Status::Found;
            let (user, pass) = (d.s.user.clone(), unprotect(&d.s.secret));
            if pass.is_empty() { a.open_sign_in(id) } else { a.sign_in(id, user, pass, true, false) }
        });
    }

    pub fn forget(&mut self, d: &Dev) {
        let n = d.channels.len().max(d.s.titles.len()).max(1);
        (0..n).for_each(|i| { let _ = std::fs::remove_file(still_file(d, i)); });
        self.data.people.retain(|p| p.device != d.key());
        self.live.forget(d.id);
        self.devs.retain(|x| x.id != d.id);
    }

    pub fn sign_out(&mut self) {
        self.devs.clone().iter().for_each(|d| self.forget(d));
        self.live.close();
        (self.old, self.family, self.stills) = Default::default();
        (self.data.people, self.data.me) = Default::default();
        self.data.shown.clear();
        self.save();
        let _ = std::fs::remove_dir_all(dir().join("stills"));
        for f in ["settings.broken.json", "settings.tmp", "log.txt", "log.old.txt"] {
            let _ = std::fs::remove_file(dir().join(f));
        }
        self.page = Page::Home;
        self.search(false);
    }

    pub fn ask(&mut self, title: &str, text: impl Into<String>, yes: &str, act: impl FnOnce(&mut App) + Send + 'static) {
        self.open(Dialog::Confirm { title: title.into(), text: text.into(), yes: yes.into(), act: Some(Box::new(act)) });
    }

    pub fn open(&mut self, d: Dialog) {
        (self.dialog, self.fresh_dialog) = (Some(d), true);
    }

    pub fn open_sign_in(&mut self, id: u64) {
        let user = self.dev(id).map(|d| d.s.user.clone()).filter(|u| !u.is_empty()).unwrap_or("admin".into());
        // Never on by itself: anything on the network can say that it is a camera, and would get to see this login.
        self.open(Dialog::SignIn { id, user, pass: String::new(), show: false, remember: true, others: false });
    }

    // ---- window ---------------------------------------------------------
    fn dialogs(&mut self) {
        let Some(mut d) = self.dialog.take() else { return };
        let (first, mut keep, mut act): (_, _, Option<Act>) = (std::mem::take(&mut self.fresh_dialog), true, None);
        let ctx = self.ctx.clone();
        let r = egui::Modal::new("dialog".into()).show(&ctx, |ui| {
            ui.set_width(390.0);
            match &mut d {
                Dialog::SignIn { id, user, pass, show, remember, others } => {
                    let Some(dev) = self.dev(*id) else { keep = false; return };
                    ui.label(RichText::new(format!("Sign in to {}", dev.title())).size(18.0).strong());
                    ui.add(egui::Label::new(muted("This is the password of the recorder or camera itself, not of your Wi-Fi. The person who installed it usually chose it.")).wrap());
                    ui.add_space(8.0);
                    ui.label("User name");
                    ui.add(field(egui::TextEdit::singleline(user).desired_width(f32::INFINITY)));
                    ui.label("Password");
                    let p = ui.add(field(egui::TextEdit::singleline(pass).password(!*show).desired_width(f32::INFINITY)));
                    if first {
                        p.request_focus();
                    }
                    ui.checkbox(show, "Show password");
                    ui.checkbox(remember, "Remember on this PC");
                    let more = self.devs.iter().filter(|d| d.id != *id && d.status == Status::Found).count();
                    if more > 0 {
                        ui.checkbox(others, if more == 1 { "Use this login for the other device too".into() } else { format!("Use this login for the other {more} devices too") });
                    }
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(muted("After a few wrong tries most devices lock themselves for about half an hour.")).wrap());
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ok = !user.trim().is_empty() && !pass.is_empty();
                        if ui.add_enabled(ok, primary("Sign in")).clicked() || (ok && entered(ui)) {
                            let (id, u, p, r, o) = (*id, user.trim().to_string(), std::mem::take(pass), *remember, *others);
                            act = Some(Box::new(move |a| a.sign_in(id, u, p, r, o)));
                        }
                        keep &= !ui.button("Cancel").clicked();
                    });
                }
                Dialog::AddIp { ip, error } => {
                    ui.label(RichText::new("Type the address of your recorder or camera").size(18.0).strong());
                    ui.add_space(8.0);
                    let e = ui.add(field(egui::TextEdit::singleline(ip).hint_text("192.168.0.100").desired_width(f32::INFINITY)));
                    if first {
                        e.request_focus();
                    }
                    if !error.is_empty() {
                        ui.colored_label(bad(), error.as_str());
                    }
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(primary("Add")).clicked() || entered(ui) {
                            match ip.trim().parse::<Ipv4Addr>() {
                                Ok(v) => act = Some(Box::new(move |a| a.add_ip(v.to_string()))),
                                Err(_) => *error = "Type four numbers with dots, like 192.168.0.100".into(),
                            }
                        }
                        keep &= !ui.button("Cancel").clicked();
                    });
                }
                Dialog::Rename { id, name } => {
                    ui.label(RichText::new("Name for this device").size(18.0).strong());
                    ui.label(muted("For example: Front gate. This name is only used in this app."));
                    ui.add_space(8.0);
                    let e = ui.add(field(egui::TextEdit::singleline(name).char_limit(40).desired_width(f32::INFINITY)));
                    if first {
                        e.request_focus();
                    }
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(primary("Save")).clicked() || entered(ui) {
                            let (id, n) = (*id, name.trim().to_string());
                            act = Some(Box::new(move |a| {
                                if let Some(d) = a.dev_mut(id) {
                                    d.s.name = n;
                                }
                                a.save();
                            }));
                        }
                        keep &= !ui.button("Cancel").clicked();
                    });
                }
                Dialog::Invite(f) => keep = self.invite_ui(ui, f, first),
                Dialog::Join(f) => keep = self.join_ui(ui, f, first),
                Dialog::Confirm { title, text, yes, act: todo } => {
                    ui.label(RichText::new(title.as_str()).size(18.0).strong());
                    ui.add_space(6.0);
                    ui.label(text.as_str());
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(primary(yes)).clicked() {
                            act = todo.take();
                        }
                        keep &= !ui.button("Cancel").clicked();
                    });
                }
            }
        });
        if let Some(f) = act {
            f(self);
        } else if keep && !r.should_close() && self.dialog.is_none() {
            self.dialog = Some(d);
        }
    }

    fn add_ip(&mut self, ip: String) {
        let id = match self.devs.iter().find(|d| d.s.ip == ip && !d.s.guest) {
            Some(d) => d.id,
            None => self.add(Saved { ip: ip.clone(), ..Default::default() }),
        };
        let d = self.dev_mut(id).unwrap();
        d.near = find::nearby(&ip);
        if d.status == Status::Offline {
            d.status = Status::Found;
        }
        self.save();
        self.open_sign_in(id);
    }

    fn notes(&mut self) {
        if self.small.is_some() {
            return; // minimised: they wait until somebody can see them
        }
        const FADE: f32 = 0.2;
        // Long enough to read it. Bad news stays longer, and a click closes a note.
        let time = |n: &(String, bool, Instant)| if n.1 { 20.0 } else { 4.0 + 0.06 * n.0.chars().count() as f32 };
        self.notes.retain(|n| n.2.elapsed().as_secs_f32() < time(n));
        let many = self.notes.len().saturating_sub(3);
        self.notes.drain(..many);
        if self.notes.is_empty() {
            return;
        }
        let ctx = self.ctx.clone();
        let (mut closed, mut wait) = (None, 0.5);
        let width = (ctx.screen_rect().width() - 40.0).min(620.0);
        egui::Area::new("notes".into()).anchor(egui::Align2::CENTER_BOTTOM, [0.0, -18.0]).order(egui::Order::Tooltip).show(&ctx, |ui| {
            ui.set_max_width(width);
            for (i, n) in self.notes.iter().enumerate() {
                let (age, left) = (n.2.elapsed().as_secs_f32(), time(n) - n.2.elapsed().as_secs_f32());
                let seen = (age / FADE).min(left / FADE).clamp(0.0, 1.0);
                if seen < 1.0 { wait = 0.0 } else { wait = f32::min(wait, left - FADE) }
                ui.scope(|ui| {
                    ui.set_opacity(seen);
                    let r = egui::Frame::new().fill(if n.1 { Color32::from_rgb(92, 34, 34) } else { Color32::from_rgb(32, 74, 56) }).corner_radius(8).inner_margin(egui::Margin::symmetric(16, 10))
                        .show(ui, |ui| ui.add(egui::Label::new(RichText::new(&n.0).color(Color32::WHITE)).wrap().selectable(false))).response;
                    if r.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Click to close").clicked() {
                        closed = Some(i);
                    }
                });
            }
        });
        if let Some(i) = closed {
            self.notes.remove(i);
        }
        self.ctx.request_repaint_after(Duration::from_secs_f32(wait.max(0.0)));
    }

    fn nav(&mut self, ui: &mut Ui) {
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            ui.label(RichText::new("CCTV Manager").size(17.0).strong());
        });
        ui.add_space(14.0);
        for (p, icon, t) in [(Page::Home, "🏠", "Home"), (Page::Live, "📹", "Live view"), (Page::Recordings, "🕓", "Recordings"), (Page::Family, "👥", "Family"), (Page::Devices, "📷", "Cameras"), (Page::About, "⚙", "Settings")] {
            let now = match self.page { Page::Setup => Page::Devices, Page::Help | Page::Credits => Page::About, p => p };
            let on = now == p;
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), egui::Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, t));
            let pill = r.shrink2(egui::vec2(10.0, 2.0));
            let time = if still() { 0.0 } else { 1.0 };
            let lit = ui.ctx().animate_bool_with_time(resp.id.with("on"), on, 0.18 * time);
            let near = ui.ctx().animate_bool_with_time(resp.id.with("near"), !on && (resp.hovered() || resp.has_focus()), 0.12 * time);
            ui.painter().rect_filled(pill, 14, raised().gamma_multiply(near));
            ui.painter().rect_filled(pill, 14, AMBER.gamma_multiply(lit));
            let c = if lit > 0.5 { ON_AMBER } else { soft() };
            ui.painter().text(pill.left_center() + egui::vec2(24.0, 0.0), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(18.0), c);
            ui.painter().text(pill.left_center() + egui::vec2(46.0, 0.0), egui::Align2::LEFT_CENTER, t, egui::FontId::proportional(15.0), c);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.page = p;
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(12.0);
            for r in self.live.recording() {
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    ui.colored_label(bad(), format!("Recording {r}"));
                });
                self.ctx.request_repaint_after(Duration::from_secs(1)); // for the clock in it
            }
            // Windows does not always tell the name, so say nothing then.
            if !self.wifi.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    ui.add(egui::Label::new(muted(format!("Wi-Fi: {}", self.wifi))).truncate());
                });
            }
        });
    }

    fn devices(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            title(ui, "Cameras");
            if self.searching {
                ui.spinner();
                ui.label(muted("Searching..."));
            }
            if ui.available_width() > 560.0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.device_buttons(ui));
            }
        });
        if ui.available_width() < 700.0 {
            ui.horizontal_wrapped(|ui| self.device_buttons(ui));
        }
        ui.add_space(10.0);
        if let Some(t) = self.away() {
            banner(ui, &t);
        }
        if self.devs.is_empty() {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(if self.searching { "Looking for cameras..." } else { "No cameras found on this network" }).size(18.0));
                if !self.searching {
                    ui.label(muted("Check that this PC is on the same Wi-Fi or cable network as the cameras, then search again."));
                }
            });
            return;
        }
        let list = self.devs.clone();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for d in &list {
                card(ui, |ui| self.device_row(ui, d));
                ui.add_space(8.0);
            }
        });
    }

    fn device_buttons(&mut self, ui: &mut Ui) {
        if ui.add_enabled(!self.searching, primary("Search again")).clicked() {
            self.search(false);
        }
        if ui.add_enabled(!self.searching, egui::Button::new("Deep search")).on_hover_text("Checks every address on this network. Use it when a camera does not show up.").clicked() {
            self.search(true);
        }
        if ui.button("Type the address").clicked() {
            self.type_address();
        }
        if ui.button("I have an invite").clicked() {
            self.open_join();
        }
    }

    pub fn type_address(&mut self) {
        self.open(Dialog::AddIp { ip: String::new(), error: String::new() });
    }

    fn device_row(&mut self, ui: &mut Ui, d: &Dev) {
        let (color, text) = match &d.status {
            Status::Offline => (dim(), if d.near { "Not answering".to_string() } else { "Out of reach".into() }),
            Status::Found => (warn(), "Found - sign in to use it".into()),
            Status::SigningIn => (accent(), "Signing in...".into()),
            Status::Ready => (good(), if d.near { "Ready".into() } else { "Ready - connected from away".into() }),
            Status::Refused => (bad(), "Wrong user name or password".into()),
            Status::Changed => (bad(), "This does not look like the same device any more".into()),
            Status::Trouble(t) => (bad(), t.clone()),
        };
        let id = d.id;
        ui.horizontal(|ui| {
            ui.set_min_height(46.0);
            let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 5.0, color);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 300.0).max(200.0));
                ui.label(RichText::new(d.title()).size(16.0).strong());
                let kind = if d.s.guest { "Shared with you" } else if d.recorder() { "Recorder" } else { "Camera" };
                let parts = [kind, if d.s.name.is_empty() || d.s.guest { "" } else { &d.s.model }, &d.s.ip, &d.s.mac];
                ui.add(egui::Label::new(muted(parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("   "))).truncate());
                ui.add(egui::Label::new(RichText::new(text).color(color).size(13.0)).wrap());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("More", |ui| {
                    if ui.button("Rename").clicked() {
                        self.open(Dialog::Rename { id, name: d.s.name.clone() });
                        ui.close_menu();
                    }
                    if ui.button("Copy the address").clicked() {
                        ui.ctx().copy_text(d.s.ip.clone());
                        self.note(format!("Copied {}", d.s.ip), false);
                        ui.close_menu();
                    }
                    if ui.button("Open its web page").clicked() {
                        open_outside(&format!("https://{}/", d.s.ip));
                        ui.close_menu();
                    }
                    if d.status == Status::Ready && !d.s.guest && ui.button("Sign out").clicked() {
                        self.ask(&format!("Sign out of {}?", d.title()), "The saved password is removed from this PC. You need it to sign in again.", "Sign out", move |a| {
                            if let Some(d) = a.dev_mut(id) {
                                (d.status, d.cam) = (Status::Found, None);
                                d.s.secret.clear();
                            }
                            a.save();
                        });
                        ui.close_menu();
                    }
                    if ui.button("Remove from this list").clicked() {
                        self.ask("Remove this device?", format!("{} will be removed from this app, with its saved login. The camera itself is not changed.", d.title()), "Remove", move |a| {
                            if let Some(d) = a.dev(id).cloned() {
                                a.forget(&d);
                            }
                            a.save();
                        });
                        ui.close_menu();
                    }
                });
                if d.status == Status::Ready {
                    if !d.s.guest && ui.button("Settings").clicked() {
                        self.setup.choose(id, 0);
                        self.page = Page::Setup;
                    }
                    if ui.add(primary("Watch")).clicked() {
                        self.live.watch(d);
                        self.page = Page::Live;
                    }
                } else if matches!(d.status, Status::Trouble(_)) && !d.s.secret.is_empty() {
                    if ui.add_enabled(!self.retrying, primary("Try again")).clicked() {
                        self.retry(true);
                    }
                } else if d.status == Status::Changed || d.status == Status::Refused && d.s.guest {
                    if ui.add(primary("Look into it")).clicked() {
                        self.open_trouble(id);
                    }
                } else if !matches!(d.status, Status::SigningIn | Status::Offline) && ui.add(primary("Sign in")).clicked() {
                    self.open_sign_in(id);
                }
            });
        });
    }

    /// Twice a minute: are the devices that were fine a moment ago still there? Opens a connection, but sends no login.
    /// Without this, Home would go on saying that everything is ready after the recorder has lost its power.
    fn greet(&mut self) {
        if self.greeted.elapsed() < Duration::from_secs(if self.devs.iter().any(|d| d.missed > 0) { 8 } else { 30 }) {
            return;
        }
        self.greeted = Instant::now();
        let list: Vec<_> = self.devs.iter().filter(|d| d.status == Status::Ready && !self.live.uses(d.id)).map(|d| {
            // The door it was signed in through. That one was open for sure.
            let port = if d.s.guest { Some(d.s.port) } else { d.cam.as_ref().and_then(|c| c.trust.door()).map(|p| p.port) };
            (d.id, port.map_or(d.s.ip.clone(), |p| format!("{}:{p}", d.s.ip)), String::new())
        }).collect();
        if list.is_empty() {
            return;
        }
        let ids: Vec<u64> = list.iter().map(|l| l.0).collect();
        self.bg(move || find::answering(list), move |a, up| for id in ids {
            let watched = a.live.uses(id);
            let Some(d) = a.dev_mut(id).filter(|d| d.status == Status::Ready) else { continue };
            // One lost answer on a weak Wi-Fi is nothing.
            d.missed = if up.contains(&id) || watched { 0 } else { d.missed + 1 };
            if d.missed >= 2 {
                (d.status, d.cam, d.missed) = (Status::Offline, None, 0);
            }
        });
    }

    /// A PC that goes to sleep ends a recording, and a dark screen shows no cameras. Windows does not count video as work, so tell it.
    fn stay_awake(&mut self) {
        use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
        let small = self.ctx.input(|i| i.viewport().minimized == Some(true));
        let want = (if self.live.records() { ES_SYSTEM_REQUIRED } else { 0 }) | (if self.full && !small { ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { 0 });
        if want != self.awake {
            self.awake = want;
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | want) };
        }
    }

    /// Nobody sees a minimised window, so after a moment its video stops, and starts again when the window is back. Recordings go on.
    fn sleeps(&mut self) -> bool {
        if self.ctx.input(|i| i.viewport().minimized != Some(true)) {
            if self.small.take().is_some() {
                // Nobody could read the messages that came meanwhile, such as "The recording stopped". Show them now for their full time.
                self.notes.iter_mut().for_each(|n| n.2 = Instant::now());
            }
            if std::mem::take(&mut self.asleep) && self.page == Page::Live {
                if let Some(s) = self.live.woken() {
                    self.open_big(s);
                }
            }
            return false;
        }
        if self.small.get_or_insert_with(Instant::now).elapsed() < Duration::from_secs(30) || self.live.loud() {
            return false;
        }
        if !std::mem::replace(&mut self.asleep, true) {
            self.live.sleep();
            self.setup.pause();
            self.old.pause();
        }
        true
    }

    /// Every few seconds: ask the missing devices again, and search when this PC joins another network.
    fn watch_network(&mut self) {
        self.greet();
        if self.searching || self.checked.elapsed() < Duration::from_secs(10) {
            return self.ctx.request_repaint_after(Duration::from_secs(10));
        }
        self.checked = Instant::now();
        self.retry(false);
        self.bg(find::adapters, |a, now| {
            if now != a.adapters && !a.searching {
                a.search(false);
            }
        });
    }
}

pub fn open_outside(what: &str) {
    let _ = std::process::Command::new(find::windows("explorer.exe")).arg(what).spawn();
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        while let Ok(f) = self.rx.try_recv() {
            f(self);
        }
        follow(ctx);
        // On a small laptop screen the window would reach under the taskbar, with the messages and the last buttons.
        if let (false, Some(screen)) = (self.sized, ctx.input(|i| i.viewport().monitor_size)) {
            self.sized = true;
            if !cfg!(feature = "selftest") && (screen.x < 1300.0 || screen.y < 880.0) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
        }
        self.watch_network();
        // Video may have shown a new side of a device. Write that down now, not only at the end.
        if self.looked.elapsed() > Duration::from_secs(3) {
            self.looked = Instant::now();
            if self.devs.iter().any(|d| d.cam.as_ref().is_some_and(|c| c.trust.text() != d.s.trust)) {
                self.save();
            }
        }
        self.stay_awake();
        if self.sleeps() {
            #[cfg(feature = "selftest")]
            crate::selftest::step(self);
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::F11)) && self.page == Page::Live {
            self.set_full(!self.full);
        }
        if self.full && self.page != Page::Live {
            self.set_full(false);
        }
        if !self.full {
            egui::SidePanel::left("nav").exact_width(200.0).resizable(false).frame(egui::Frame::new().fill(nav())).show_separator_line(false).show(ctx, |ui| self.nav(ui));
        }
        if self.page != self.shown.0 {
            self.shown = (self.page, Instant::now());
        }
        let age = self.shown.1.elapsed().as_secs_f32() / 0.2;
        let pad = if self.full { 0 } else { 20 };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(back()).inner_margin(egui::Margin::same(pad))).show(ctx, |ui| {
            if age < 1.0 && !still() {
                ui.set_opacity(age * (2.0 - age));
                ctx.request_repaint();
            }
            match self.page {
                Page::Home => self.home_page(ui),
                Page::Live => self.live_page(ui),
                Page::Recordings => self.old_page(ui),
                Page::Family => self.family_page(ui),
                Page::Devices => self.devices(ui),
                Page::Setup => self.settings_page(ui),
                Page::About => self.about_page(ui),
                Page::Help => self.help_page(ui),
                Page::Credits => self.credits_page(ui),
            }
        });
        if self.page != Page::Live && self.shown.0 != Page::Live {
            self.live.pause();
        }
        if self.page != Page::Setup {
            self.setup.pause();
        }
        if self.page != Page::Recordings {
            self.old.leave();
        }
        self.dialogs();
        self.notes();
        #[cfg(feature = "selftest")]
        crate::selftest::step(self);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save();
        if self.live.close() {
            // Give FFmpeg a moment to finish the recordings properly.
            std::thread::sleep(Duration::from_millis(1500));
        }
    }
}

impl App {
    pub fn set_full(&mut self, on: bool) {
        (self.full, self.full_since) = (on, Instant::now());
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(ip: &str, mac: &str) -> Saved {
        Saved { ip: ip.into(), mac: mac.into(), ..Default::default() }
    }

    fn found(ip: &str, mac: &str) -> Found {
        Found { ip: ip.into(), mac: mac.into(), ..Default::default() }
    }

    #[test]
    fn follows_a_device_that_moved() {
        assert_eq!(matching(&[saved("10.0.0.1", "aa"), saved("10.0.0.2", "bb")], &[found("10.0.0.2", "aa"), found("10.0.0.3", "bb")]), [Some(0), Some(1)]);
        assert_eq!(matching(&[saved("10.0.0.1", "aa")], &[found("10.0.0.9", "cc")]), [None]);
    }

    #[test]
    fn cameras_behind_a_wifi_extender_stay_apart() {
        let both = [saved("10.0.0.1", "aa"), saved("10.0.0.2", "aa")];
        assert_eq!(matching(&both, &[found("10.0.0.2", "aa"), found("10.0.0.1", "aa")]), [Some(1), Some(0)]);
        // Only one of them answers. It is still itself, and not the other one.
        assert_eq!(matching(&both, &[found("10.0.0.2", "aa")]), [Some(1)]);
        assert_eq!(matching(&both[..1], &[found("10.0.0.1", "aa"), found("10.0.0.2", "aa")]), [Some(0), None]);
    }

    #[test]
    fn another_device_at_a_known_address_is_new() {
        assert_eq!(matching(&[saved("10.0.0.1", "aa")], &[found("10.0.0.1", "bb")]), [None]);
        // With a certificate the sign-in itself finds out, before a login is sent.
        let sealed = Saved { trust: format!("443 {}", "0".repeat(64)), ..saved("10.0.0.1", "aa") };
        assert_eq!(matching(&[sealed], &[found("10.0.0.1", "bb")]), [Some(0)]);
    }

    #[test]
    fn a_newcomer_at_the_old_address_is_not_the_device_that_moved() {
        let sealed = Saved { trust: format!("443 {}", "0".repeat(64)), ..saved("10.0.0.5", "aa") };
        assert_eq!(matching(&[sealed.clone()], &[found("10.0.0.6", "aa"), found("10.0.0.5", "bb")]), [Some(0), None]);
        assert_eq!(matching(&[sealed], &[found("10.0.0.5", "bb"), found("10.0.0.6", "aa")]), [None, Some(0)]);
    }

    #[test]
    fn a_shared_recorder_comes_after_ones_own() {
        let shared = Saved { guest: true, ..saved("10.0.0.1", "aa") };
        assert_eq!(matching(&[shared.clone(), saved("10.0.0.1", "")], &[found("10.0.0.1", "aa")]), [Some(1)]);
        assert_eq!(matching(&[shared.clone()], &[found("10.0.0.1", "zz")]), [Some(0)]);
        // An invite is never moved to another address by itself.
        assert_eq!(matching(&[shared], &[found("10.0.0.7", "aa")]), [None]);
    }
}
