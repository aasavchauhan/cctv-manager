//! The app itself: the list of devices, background jobs, and the window around the pages.
use crate::find::{self, Found};
use crate::live::Live;
use crate::net::Fail;
use crate::onvif::{Camera, Channel, Info, Res};
use crate::settings::Setup;
use crate::store::{log, protect, unprotect, Data, Saved};
use crate::theme::*;
use eframe::egui::{self, Align, Color32, Context, Key, Layout, RichText, Ui};
use std::net::Ipv4Addr;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Act = Box<dyn FnOnce(&mut App) + Send>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Devices,
    Live,
    Settings,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    Offline,
    /// Answers, but nobody signed in yet.
    Found,
    SigningIn,
    Ready,
    Refused,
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
}

impl Dev {
    pub fn title(&self) -> &str {
        [&self.s.name, &self.s.model, &self.s.ip].into_iter().find(|s| !s.is_empty()).map(|s| s.as_str()).unwrap_or("Device")
    }
    pub fn recorder(&self) -> bool {
        find::is_recorder(&self.s.model) || self.channels.len() > 1
    }
    pub fn channel_title(&self, i: usize) -> String {
        if self.channels.len() < 2 { self.title().into() } else { format!("{} - channel {}", self.title(), i + 1) }
    }
    /// A name for saved choices that survives an address change.
    pub fn key(&self) -> &str {
        if self.s.mac.is_empty() { &self.s.ip } else { &self.s.mac }
    }
}

pub enum Dialog {
    SignIn { id: u64, user: String, pass: String, show: bool, remember: bool, others: bool },
    AddIp { ip: String, error: String },
    Rename { id: u64, name: String },
    Confirm { title: String, text: String, yes: String, act: Option<Act> },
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
    searched: bool,
    wifi: String,
    adapters: Vec<(Ipv4Addr, Ipv4Addr)>,
    checked: Instant,
    notes: Vec<(String, bool, Instant)>,
    pub dialog: Option<Dialog>,
    fresh_dialog: bool,
    pub live: Live,
    pub setup: Setup,
    pub full: bool,
    #[cfg(feature = "selftest")]
    pub test: crate::selftest::Test,
}

impl App {
    pub fn new(ctx: &Context) -> App {
        style(ctx);
        let (tx, rx) = channel();
        let data = Data::load();
        let mut a = App {
            ctx: ctx.clone(), tx, rx, devs: vec![], next_id: 1, page: Page::Devices, searching: false, searched: false, wifi: String::new(),
            adapters: vec![], checked: Instant::now(), notes: vec![], dialog: None, fresh_dialog: false, live: Live::default(), setup: Setup::default(), full: false, data,
            #[cfg(feature = "selftest")]
            test: Default::default(),
        };
        for s in a.data.devices.clone() {
            a.add(s);
        }
        a.search(false);
        a
    }

    // ---- background work ------------------------------------------------
    /// Run `work` on another thread, then `then` back here with the result.
    pub fn bg<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut App, T) + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = work();
            let _ = tx.send(Box::new(move |a| then(a, r)));
            ctx.request_repaint();
        });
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

    fn add(&mut self, s: Saved) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.devs.push(Dev { id, s, status: Status::Offline, cam: None, info: Info::default(), channels: vec![], near: false });
        id
    }

    pub fn save(&mut self) {
        self.data.devices = self.devs.iter().map(|d| d.s.clone()).collect();
        self.data.save();
    }

    // ---- finding --------------------------------------------------------
    pub fn search(&mut self, deep: bool) {
        if self.searching {
            return;
        }
        self.searching = true;
        self.checked = Instant::now();
        let known: Vec<_> = self.devs.iter().map(|d| (d.id, d.s.ip.clone(), d.s.mac.clone())).collect();
        self.bg(move || {
            let adapters = find::adapters();
            let found = find::search(deep);
            let quiet = known.into_iter().filter(|k| !found.iter().any(|f| f.ip == k.1)).collect();
            (found, find::answering(quiet), if cfg!(feature = "selftest") { "Home Wi-Fi".into() } else { find::wifi() }, adapters)
        }, |a, (found, up, wifi, adapters)| a.found(found, up, wifi, adapters));
    }

    fn found(&mut self, found: Vec<Found>, up: Vec<u64>, wifi: String, adapters: Vec<(Ipv4Addr, Ipv4Addr)>) {
        let mut here = up;
        for f in found {
            let same_mac = self.devs.iter().position(|d| !f.mac.is_empty() && d.s.mac == f.mac);
            let same_ip = || self.devs.iter().position(|d| d.s.ip == f.ip && (d.s.mac.is_empty() || f.mac.is_empty()));
            let id = match same_mac.or_else(same_ip) {
                Some(i) => self.devs[i].id,
                None => self.add(Saved::default()),
            };
            let d = self.dev_mut(id).unwrap();
            if !d.s.ip.is_empty() && d.s.ip != f.ip {
                let t = format!("{} moved from {} to {}.", d.title(), d.s.ip, f.ip);
                (d.status, d.cam) = (Status::Offline, None);
                self.note(t, false);
            }
            let d = self.dev_mut(id).unwrap();
            for (to, from) in [(&mut d.s.ip, f.ip), (&mut d.s.mac, f.mac), (&mut d.s.brand, f.brand), (&mut d.s.model, f.model), (&mut d.s.xaddr, f.xaddr)] {
                if !from.is_empty() {
                    *to = from;
                }
            }
            d.s.network = wifi.clone();
            here.push(id);
        }
        let mut sign = vec![];
        for d in &mut self.devs {
            d.near = find::nearby(&d.s.ip);
            if !here.contains(&d.id) {
                if d.status != Status::SigningIn {
                    (d.status, d.cam) = (Status::Offline, None);
                }
            } else if matches!(d.status, Status::Offline | Status::Trouble(_)) {
                d.status = Status::Found;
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

    // ---- signing in -----------------------------------------------------
    /// One try only: cameras lock the account after several wrong passwords.
    pub fn sign_in(&mut self, id: u64, user: String, pass: String, remember: bool, others: bool) {
        let Some(d) = self.dev_mut(id) else { return };
        if d.status == Status::SigningIn || pass.is_empty() {
            return;
        }
        d.status = Status::SigningIn;
        let (ip, xaddr, mac) = (d.s.ip.clone(), d.s.xaddr.clone(), d.s.mac.clone());
        let (u, p) = (user.clone(), pass.clone());
        self.bg(move || -> Res<_> {
            let cam = Camera::connect(&ip, &xaddr, &u, &p)?;
            let info = cam.info()?;
            let ch = cam.channels()?;
            Ok((cam, info, ch, if mac.is_empty() { find::mac_of(&ip) } else { mac }))
        }, move |a, r| {
            let Some(d) = a.dev_mut(id) else { return };
            match r {
                Ok((cam, info, ch, mac)) => {
                    log(&format!("signed in: {} {} firmware {} channels {}", d.s.ip, info.model, info.firmware,
                                 ch.iter().map(|c| c.streams.iter().map(|s| format!("{}x{}", s.w, s.h)).collect::<Vec<_>>().join("/")).collect::<Vec<_>>().join(", ")));
                    (d.status, d.cam, d.channels) = (Status::Ready, Some(Arc::new(cam)), ch);
                    if d.s.model.is_empty() { d.s.model = info.model.clone(); }
                    if d.s.brand.is_empty() { d.s.brand = info.maker.clone(); }
                    (d.info, d.s.mac, d.s.user) = (info, mac, user.clone());
                    d.s.secret = if remember { protect(&pass) } else { String::new() };
                    if others {
                        let rest: Vec<u64> = a.devs.iter().filter(|x| x.status == Status::Found).map(|x| x.id).collect();
                        rest.into_iter().for_each(|x| a.sign_in(x, user.clone(), pass.clone(), remember, false));
                    }
                }
                Err(e) => {
                    log(&format!("sign in {}: {e}", d.s.ip));
                    d.cam = None;
                    let t = format!("{}: {e}", d.title());
                    if let Fail::Login(_) = e {
                        d.status = Status::Refused;
                        d.s.secret.clear(); // do not try a refused password again at the next start
                    } else {
                        d.status = Status::Trouble(e.to_string());
                    }
                    a.note(t, true);
                }
            }
            a.save();
        });
    }

    pub fn refused(&mut self, id: u64) {
        let Some(d) = self.dev_mut(id) else { return };
        if d.status == Status::Ready {
            (d.status, d.cam) = (Status::Refused, None);
            d.s.secret.clear();
            let t = format!("{} refused the login. Sign in again.", d.title());
            self.note(t, true);
            self.save();
        }
    }

    pub fn ask(&mut self, title: &str, text: impl Into<String>, yes: &str, act: impl FnOnce(&mut App) + Send + 'static) {
        self.open(Dialog::Confirm { title: title.into(), text: text.into(), yes: yes.into(), act: Some(Box::new(act)) });
    }

    pub fn open(&mut self, d: Dialog) {
        (self.dialog, self.fresh_dialog) = (Some(d), true);
    }

    pub fn open_sign_in(&mut self, id: u64) {
        let user = self.dev(id).map(|d| d.s.user.clone()).filter(|u| !u.is_empty()).unwrap_or("admin".into());
        let others = self.devs.iter().any(|d| d.id != id && d.status == Status::Found);
        self.open(Dialog::SignIn { id, user, pass: String::new(), show: false, remember: true, others });
    }

    // ---- window ---------------------------------------------------------
    fn dialogs(&mut self) {
        let Some(mut d) = self.dialog.take() else { return };
        let (first, mut keep, mut act): (_, _, Option<Act>) = (std::mem::take(&mut self.fresh_dialog), true, None);
        let ctx = self.ctx.clone();
        let r = egui::Modal::new("dialog".into()).show(&ctx, |ui| {
            ui.set_width(390.0);
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            match &mut d {
                Dialog::SignIn { id, user, pass, show, remember, others } => {
                    let Some(dev) = self.dev(*id) else { keep = false; return };
                    ui.label(RichText::new(format!("Sign in to {}", dev.title())).size(18.0).strong());
                    ui.label(muted("Use the user name and password of the camera itself."));
                    ui.add_space(8.0);
                    ui.label("User name");
                    ui.add(egui::TextEdit::singleline(user).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 7.0)));
                    ui.label("Password");
                    let p = ui.add(egui::TextEdit::singleline(pass).password(!*show).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 7.0)));
                    if first {
                        p.request_focus();
                    }
                    ui.checkbox(show, "Show password");
                    ui.checkbox(remember, "Remember on this PC");
                    if self.devs.iter().any(|d| d.id != *id && d.status == Status::Found) {
                        ui.checkbox(others, "Use the same login for my other devices");
                    }
                    ui.add_space(4.0);
                    ui.label(muted("Several wrong passwords can lock the camera for a while."));
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ok = !user.trim().is_empty() && !pass.is_empty();
                        if ui.add_enabled(ok, primary("Sign in")).clicked() || (ok && enter) {
                            let (id, u, p, r, o) = (*id, user.trim().to_string(), std::mem::take(pass), *remember, *others);
                            act = Some(Box::new(move |a| a.sign_in(id, u, p, r, o)));
                        }
                        keep &= !ui.button("Cancel").clicked();
                    });
                }
                Dialog::AddIp { ip, error } => {
                    ui.label(RichText::new("Add a camera by its IP address").size(18.0).strong());
                    ui.add_space(8.0);
                    let e = ui.add(egui::TextEdit::singleline(ip).hint_text("192.168.0.100").desired_width(f32::INFINITY).margin(egui::vec2(8.0, 7.0)));
                    if first {
                        e.request_focus();
                    }
                    if !error.is_empty() {
                        ui.colored_label(BAD, error.as_str());
                    }
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(primary("Add")).clicked() || enter {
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
                    let e = ui.add(egui::TextEdit::singleline(name).char_limit(40).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 7.0)));
                    if first {
                        e.request_focus();
                    }
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(primary("Save")).clicked() || enter {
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
        let id = match self.devs.iter().find(|d| d.s.ip == ip) {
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
        self.notes.retain(|n| n.2.elapsed() < Duration::from_secs(if n.1 { 9 } else { 5 }));
        if self.notes.is_empty() {
            return;
        }
        self.ctx.request_repaint_after(Duration::from_millis(500));
        let ctx = self.ctx.clone();
        egui::Area::new("notes".into()).anchor(egui::Align2::CENTER_BOTTOM, [0.0, -18.0]).order(egui::Order::Tooltip).show(&ctx, |ui| {
            for (t, bad, _) in &self.notes {
                egui::Frame::new().fill(if *bad { Color32::from_rgb(92, 34, 34) } else { Color32::from_rgb(32, 74, 56) }).corner_radius(8).inner_margin(egui::Margin::symmetric(16, 10))
                    .show(ui, |ui| ui.add(egui::Label::new(RichText::new(t).color(Color32::WHITE)).extend()));
            }
        });
    }

    fn nav(&mut self, ui: &mut Ui) {
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.label(RichText::new("CCTV Manager").size(16.0).strong().color(Color32::WHITE));
        });
        ui.add_space(14.0);
        for (p, t) in [(Page::Devices, "Devices"), (Page::Live, "Live view"), (Page::Settings, "Camera settings")] {
            let on = self.page == p;
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, t));
            if on || resp.hovered() || resp.has_focus() {
                ui.painter().rect_filled(r, 0, if on { Color32::from_rgb(36, 40, 45) } else { Color32::from_rgb(25, 28, 32) });
            }
            if on {
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(3.0, r.height())), 0, ACCENT);
            }
            ui.painter().text(r.left_center() + egui::vec2(18.0, 0.0), egui::Align2::LEFT_CENTER, t, egui::FontId::proportional(15.0), if on { Color32::WHITE } else { SOFT });
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.page = p;
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(12.0);
            for r in self.live.recording() {
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    ui.colored_label(BAD, format!("Recording {r}"));
                });
            }
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                ui.label(muted(if self.wifi.is_empty() { "Wired network".into() } else { format!("Wi-Fi: {}", self.wifi) }));
            });
        });
    }

    fn devices(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Devices").size(23.0).strong());
            if self.searching {
                ui.spinner();
                ui.label(muted("Searching..."));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!self.searching, primary("Search again")).clicked() {
                    self.search(false);
                }
                if ui.add_enabled(!self.searching, egui::Button::new("Deep search")).on_hover_text("Checks every address on this network. Use it when a camera does not show up.").clicked() {
                    self.search(true);
                }
                if ui.button("Add by IP").clicked() {
                    self.open(Dialog::AddIp { ip: String::new(), error: String::new() });
                }
            });
        });
        ui.add_space(10.0);
        let lost: Vec<&Dev> = self.devs.iter().filter(|d| d.status == Status::Offline).collect();
        if self.searched && !lost.is_empty() && lost.iter().all(|d| !d.near) && lost.len() == self.devs.len() {
            let home = lost.iter().map(|d| d.s.network.as_str()).find(|n| !n.is_empty() && *n != self.wifi);
            let t = match home {
                Some(n) => format!("You are away from your cameras. They were last found on the Wi-Fi \"{n}\". Connect to it, or turn on your home VPN to watch from here."),
                None => "You are away from your cameras. Connect to their network, or turn on your home VPN to watch from here.".into(),
            };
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

    fn device_row(&mut self, ui: &mut Ui, d: &Dev) {
        let (color, text) = match &d.status {
            Status::Offline => (DIM, if d.near { "Not answering".to_string() } else { "Out of reach".into() }),
            Status::Found => (WARN, "Found - sign in to use it".into()),
            Status::SigningIn => (ACCENT, "Signing in...".into()),
            Status::Ready => (GOOD, if d.near { "Ready".into() } else { "Ready - connected from away".into() }),
            Status::Refused => (BAD, "Wrong user name or password".into()),
            Status::Trouble(t) => (BAD, t.clone()),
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
                let kind = if d.recorder() { "Recorder" } else { "Camera" };
                let parts = [kind, if d.s.name.is_empty() { "" } else { &d.s.model }, &d.s.ip, &d.s.mac];
                ui.add(egui::Label::new(muted(parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("   "))).truncate());
                ui.add(egui::Label::new(RichText::new(text).color(color).size(13.0)).wrap());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("More", |ui| {
                    if ui.button("Rename").clicked() {
                        self.open(Dialog::Rename { id, name: d.s.name.clone() });
                        ui.close_menu();
                    }
                    if ui.button("Copy IP address").clicked() {
                        ui.ctx().copy_text(d.s.ip.clone());
                        self.note(format!("Copied {}", d.s.ip), false);
                        ui.close_menu();
                    }
                    if ui.button("Open its web page").clicked() {
                        open_outside(&format!("https://{}/", d.s.ip));
                        ui.close_menu();
                    }
                    if d.status == Status::Ready && ui.button("Sign out").clicked() {
                        if let Some(d) = self.dev_mut(id) {
                            (d.status, d.cam) = (Status::Found, None);
                            d.s.secret.clear();
                        }
                        self.save();
                        ui.close_menu();
                    }
                    if ui.button("Remove from this list").clicked() {
                        self.ask("Remove this device?", format!("{} will be removed from this app, with its saved login. The camera itself is not changed.", d.title()), "Remove", move |a| {
                            a.devs.retain(|x| x.id != id);
                            a.save();
                        });
                        ui.close_menu();
                    }
                });
                if d.status == Status::Ready {
                    if ui.button("Settings").clicked() {
                        self.setup.choose(id, 0);
                        self.page = Page::Settings;
                    }
                    if ui.add(primary("Watch")).clicked() {
                        self.live.watch(d);
                        self.page = Page::Live;
                    }
                } else if !matches!(d.status, Status::SigningIn | Status::Offline) && ui.add(primary("Sign in")).clicked() {
                    self.open_sign_in(id);
                }
            });
        });
    }

    /// Search again when this PC joins another network.
    fn watch_network(&mut self) {
        if self.searching || self.checked.elapsed() < Duration::from_secs(10) {
            return self.ctx.request_repaint_after(Duration::from_secs(10));
        }
        self.checked = Instant::now();
        self.bg(find::adapters, |a, now| {
            if now != a.adapters && !a.searching {
                a.search(false);
            }
        });
    }
}

pub fn open_outside(what: &str) {
    let _ = std::process::Command::new("explorer.exe").arg(what).spawn();
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        while let Ok(f) = self.rx.try_recv() {
            f(self);
        }
        self.watch_network();
        if ctx.input(|i| i.key_pressed(Key::F11)) && self.page == Page::Live {
            self.set_full(!self.full);
        }
        if self.full && self.page != Page::Live {
            self.set_full(false);
        }
        if !self.full {
            egui::SidePanel::left("nav").exact_width(190.0).resizable(false).frame(egui::Frame::new().fill(NAV)).show(ctx, |ui| self.nav(ui));
        }
        let pad = if self.full { 0 } else { 18 };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BACK).inner_margin(egui::Margin::same(pad))).show(ctx, |ui| match self.page {
            Page::Devices => self.devices(ui),
            Page::Live => self.live_page(ui),
            Page::Settings => self.settings_page(ui),
        });
        if self.page != Page::Live {
            self.live.pause();
        }
        if self.page != Page::Settings {
            self.setup.pause();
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
        self.full = on;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }
}
