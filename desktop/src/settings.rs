//! Settings of one camera: picture, video quality, text, network, clock.
use crate::app::{open_outside, App, Dev, Dialog, Page, Status};
use crate::find;
use crate::live::{Tile, FULL};
use camcore::mic::{self, Mic};
use crate::net::Fail;
use crate::onvif::{mask_of, now, Camera, Clock, Codec, Network, Res};
use crate::theme::*;
use crate::xml::{El, TT};
use eframe::egui::{self, ComboBox, RichText, Sense, Slider, TextEdit, Ui};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Tab {
    #[default]
    Picture,
    Video,
    Text,
    Network,
    Clock,
    Device,
}

#[derive(Default)]
pub enum Load<T> {
    #[default]
    Idle,
    Busy,
    Ready(T),
    Failed(String),
}

pub struct Pic {
    first: El,
    pub now: El,
    opt: El,
    /// Everything changed since this page was opened, for "Undo".
    touched: BTreeSet<String>,
    /// Changed on screen but not sent yet.
    waiting: BTreeSet<String>,
    at: Instant,
    sending: bool,
}

pub struct Enc {
    title: String,
    first: El,
    pub now: El,
    codecs: Vec<Codec>,
}

pub struct NetForm {
    first: Network,
    pub ip: String,
    mask: String,
    gateway: String,
    dns: [String; 2],
    pub dhcp: bool,
}

pub struct ClockForm {
    first: Clock,
    /// Device time minus PC time.
    pub gap: Option<i64>,
    pub auto: bool,
    pub server: String,
}

#[derive(Default)]
pub struct Setup {
    pub dev: Option<u64>,
    ch: usize,
    pub tab: Tab,
    /// Answers for an older choice are thrown away.
    turn: u64,
    saving: bool,
    preview: Option<((u64, usize), Tile)>,
    pub pic: Load<Pic>,
    pub vid: Load<Vec<Enc>>,
    /// What the camera said, and what is on the screen.
    pub mic: Load<(Mic, Mic)>,
    pub txt: Load<Vec<(El, El)>>,
    pub net: Load<NetForm>,
    pub clk: Load<ClockForm>,
}

impl Setup {
    pub fn choose(&mut self, dev: u64, ch: usize) {
        if self.dev != Some(dev) || self.ch != ch {
            *self = Setup { dev: Some(dev), ch, tab: self.tab, turn: self.turn + 1, ..Default::default() };
        }
    }
    pub fn pause(&mut self) {
        self.preview = None;
    }
    /// Loads everything again. For when work in the background broke.
    pub fn broke(&mut self) {
        self.forget();
    }
    fn forget(&mut self) {
        *self = Setup { dev: self.dev, ch: self.ch, tab: self.tab, turn: self.turn + 1, ..Default::default() };
    }
}

impl Pic {
    /// Go back to how the camera was when this page was opened.
    fn undo(&mut self) {
        self.now = self.first.clone();
        self.waiting = std::mem::take(&mut self.touched);
        self.at = Instant::now() - Duration::from_secs(1);
    }

    /// Test builds: move the brightness slider, or press Undo.
    #[cfg(feature = "selftest")]
    pub fn act(&mut self, brightness: Option<u32>) {
        let Some(b) = brightness else { return self.undo() };
        put(&mut self.now, "Brightness", b);
        self.waiting.insert("Brightness".into());
        self.touched.insert("Brightness".into());
        self.at = Instant::now();
    }
}

impl NetForm {
    fn new(n: Network) -> NetForm {
        let d = |i: usize| n.dns.get(i).cloned().unwrap_or_default();
        NetForm { ip: n.ip.clone(), mask: mask_of(n.prefix), gateway: n.gateway.clone(), dns: [d(0), d(1)], dhcp: n.dhcp, first: n }
    }

    pub fn check(&self) -> Result<Network, String> {
        Network::checked(&self.first, self.dhcp, &self.ip, &self.mask, &self.gateway, &self.dns)
    }
}

/// Cameras write their time zone the wrong way round: "IST-5:30" is UTC+5:30. None for rules that are more than that.
fn zone_text(z: &str) -> Option<String> {
    let at = z.find(['+', '-']).or(z.find(|c: char| c.is_ascii_digit()))?;
    let (sign, n) = match z.as_bytes()[at] { b'-' => ('+', &z[at + 1..]), b'+' => ('-', &z[at + 1..]), _ => ('-', &z[at..]) };
    let mut p = n.split(':').map(|x| x.parse::<u32>());
    let (h, m) = (p.next()?.ok()?, p.next().unwrap_or(Ok(0)).ok()?);
    if h > 14 || m > 59 || p.any(|x| x != Ok(0)) {
        return None;
    }
    Some(if (h, m) == (0, 0) { "UTC".into() } else { format!("UTC{sign}{h}:{m:02}") })
}

/// "3 min 20 s ahead" and similar.
pub fn gap_text(g: i64) -> String {
    let s = g.unsigned_abs();
    if s < 3 {
        return "The clock is correct.".into();
    }
    let t = match s {
        0..=59 => format!("{s} seconds"),
        60..=3599 => format!("{} min {} s", s / 60, s % 60),
        3600..=86399 => format!("{} h {} min", s / 3600, s % 3600 / 60),
        _ => format!("{} days", s / 86400),
    };
    format!("The clock is {t} {} this PC.", if g < 0 { "behind" } else { "ahead of" })
}

impl App {
    /// Run a request to the chosen camera. The result is dropped if another camera was chosen meanwhile.
    fn cam_job<T: Send + 'static>(&self, work: impl FnOnce(&Camera, &str, &str) -> Res<T> + Send + 'static, then: impl FnOnce(&mut App, Res<T>) + Send + 'static) {
        let Some((cam, ch)) = self.setup.dev.and_then(|id| self.dev(id)).and_then(|d| Some((d.cam.clone()?, d.channels.get(self.setup.ch).cloned().unwrap_or_default()))) else { return };
        let turn = self.setup.turn;
        self.bg(move || work(&cam, &ch.source, &ch.vsc), move |a, r| {
            if a.setup.turn == turn {
                then(a, r)
            }
        });
    }

    /// The window that asked "Change?" stays open while the page goes on. Meanwhile the camera may be gone, and the page may show another one.
    fn still_there(&mut self, id: u64) -> bool {
        let ok = self.setup.dev == Some(id) && self.dev(id).is_some_and(|d| d.cam.is_some());
        if !ok {
            self.note("This camera does not answer right now. Nothing was changed.", true);
        }
        ok
    }

    fn save_job(&mut self, text: &'static str, work: impl FnOnce(&Camera, &str, &str) -> Res<()> + Send + 'static, after: impl FnOnce(&mut App) + Send + 'static) {
        let Some(id) = self.setup.dev.filter(|_| !self.setup.saving) else { return };
        if !self.still_there(id) {
            return;
        }
        self.setup.saving = true;
        self.cam_job(work, move |a, r| {
            a.setup.saving = false;
            match r {
                Ok(()) => a.note(text, false),
                Err(e) => a.note(format!("Not saved. {e}"), true),
            }
            after(a);
        });
    }

    pub fn settings_page(&mut self, ui: &mut Ui) {
        let ready: Vec<Dev> = self.devs.iter().filter(|d| d.status == Status::Ready && !d.s.guest).cloned().collect();
        ui.horizontal(|ui| {
            if ui.button("Back").clicked() {
                self.page = Page::Devices;
            }
            title(ui, "Camera settings");
        });
        ui.add_space(8.0);
        if ready.is_empty() {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("No camera is signed in").size(18.0));
                ui.label(muted("Sign in to a camera first."));
                if ui.add(primary("Go to Cameras")).clicked() {
                    self.page = Page::Devices;
                }
            });
            return;
        }
        let d = ready.iter().find(|d| Some(d.id) == self.setup.dev).unwrap_or(&ready[0]).clone();
        self.setup.choose(d.id, self.setup.ch.min(d.channels.len().saturating_sub(1)));
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("device").width(270.0).selected_text(d.title()).show_ui(ui, |ui| {
                for x in &ready {
                    if ui.selectable_label(x.id == d.id, format!("{}   {}", x.title(), x.s.ip)).clicked() {
                        self.setup.choose(x.id, 0);
                    }
                }
            });
            if d.channels.len() > 1 {
                ComboBox::from_id_salt("channel").width(130.0).selected_text(d.channel_title(self.setup.ch)).show_ui(ui, |ui| {
                    for i in 0..d.channels.len() {
                        if ui.selectable_label(i == self.setup.ch, d.channel_title(i)).clicked() {
                            self.setup.choose(d.id, i);
                        }
                    }
                });
            }
            ui.label(muted(&d.s.ip));
        });
        ui.add_space(8.0);
        if self.setup.dev != Some(d.id) {
            return;
        }
        if !d.near {
            banner(ui, "Settings are locked because you are away from this camera's network. A mistake from far away could make the camera unreachable. You can still watch it in Live view.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (t, name) in [(Tab::Picture, "Picture"), (Tab::Video, "Video quality"), (Tab::Text, "Text on video"), (Tab::Network, "Network"), (Tab::Clock, "Date and time"), (Tab::Device, "Device")] {
                if ui.selectable_label(self.setup.tab == t, name).clicked() {
                    self.setup.tab = t;
                }
            }
        });
        ui.add_space(10.0);
        let wide = ui.available_width() > 860.0;
        ui.horizontal_top(|ui| {
            let left = if wide { 470.0 } else { ui.available_width() };
            ui.vertical(|ui| {
                ui.set_width(left);
                egui::ScrollArea::vertical().id_salt(self.setup.tab as u8).auto_shrink([false, true]).show(ui, |ui| match self.setup.tab {
                    Tab::Picture => self.tab_picture(ui),
                    Tab::Video => self.tab_video(ui, &d),
                    Tab::Text => self.tab_text(ui),
                    Tab::Network => self.tab_network(ui, &d),
                    Tab::Clock => self.tab_clock(ui),
                    Tab::Device => self.tab_device(ui, &d),
                });
            });
            if wide {
                ui.add_space(14.0);
                self.preview(ui, &d);
            } else {
                self.setup.preview = None;
            }
        });
    }

    fn preview(&mut self, ui: &mut Ui, d: &Dev) {
        let key = (d.id, self.setup.ch);
        if self.setup.preview.as_ref().is_none_or(|p| p.0 != key) {
            self.setup.preview = Tile::start(d, key.1, false, &self.ctx).map(|t| (key, t));
        }
        let mut refused = None;
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, (w * 9.0 / 16.0).min(ui.available_height())), Sense::hover());
        if let Some((_, t)) = &mut self.setup.preview {
            let st = t.refresh(&self.ctx);
            if let crate::video::State::Refused(why) = st {
                refused = Some(why);
            }
            t.draw(ui, r, FULL, &st);
        }
        if let Some(why) = refused {
            self.refused(d.id, why);
        }
    }

    /// Shows the waiting and error states. True when the page has something to show.
    fn gate<T>(ui: &mut Ui, l: &Load<T>) -> (bool, bool) {
        match l {
            Load::Ready(_) => (true, false),
            Load::Failed(e) => {
                ui.colored_label(bad(), e);
                (false, ui.button("Try again").clicked())
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(muted("Reading from the camera..."));
                });
                (false, false)
            }
        }
    }

    // ---- picture --------------------------------------------------------
    fn tab_picture(&mut self, ui: &mut Ui) {
        if let Load::Idle = self.setup.pic {
            self.setup.pic = Load::Busy;
            self.cam_job(|c, src, _| c.picture(src), |a, r| a.setup.pic = match r {
                Ok((s, o)) => Load::Ready(Pic { first: s.clone(), now: s, opt: o, touched: Default::default(), waiting: Default::default(), at: Instant::now(), sending: false }),
                Err(e) => Load::Failed(e.to_string()),
            });
        }
        let (ok, again) = Self::gate(ui, &self.setup.pic);
        if again {
            self.setup.pic = Load::Idle;
        }
        let Load::Ready(p) = &mut self.setup.pic else { return };
        if !ok {
            return;
        }
        let mut hit: Vec<&str> = vec![];
        egui::Grid::new("picture").num_columns(2).spacing([18.0, 12.0]).show(ui, |ui| {
            for (k, name) in [("Brightness", "Brightness"), ("Contrast", "Contrast"), ("ColorSaturation", "Colour"), ("Sharpness", "Sharpness")] {
                let Some(o) = p.opt.at(k) else { continue };
                let (lo, hi) = (o.num("Min"), o.num("Max"));
                if hi <= lo {
                    continue;
                }
                let mut v = p.now.num(k);
                ui.label(name);
                if ui.add(Slider::new(&mut v, lo..=hi).integer()).changed() {
                    put(&mut p.now, k, v.round());
                    hit.push(k);
                }
                ui.end_row();
            }
            let modes: Vec<String> = p.opt.all("IrCutFilterModes").map(|m| m.text.clone()).collect();
            if !modes.is_empty() {
                let label = |m: &str| match m.to_uppercase().as_str() { "ON" => "Always day (colour)", "OFF" => "Always night (black and white)", _ => "Automatic" };
                let cur = p.now.str("IrCutFilter").to_string();
                ui.label("Day and night");
                ComboBox::from_id_salt("ir").width(250.0).selected_text(label(&cur)).show_ui(ui, |ui| {
                    for m in &modes {
                        if ui.selectable_label(*m == cur, label(m)).clicked() && *m != cur {
                            put(&mut p.now, "IrCutFilter", m);
                            hit.push("IrCutFilter");
                        }
                    }
                });
                ui.end_row();
            }
            for (k, name, tip) in [("WideDynamicRange", "Bright and dark balance (WDR)", "Helps when part of the picture is very bright and part is dark"), ("BacklightCompensation", "Backlight correction", "Helps when people stand in front of a bright door or window")] {
                let Some(o) = p.opt.at(k) else { continue };
                if !o.all("Mode").any(|m| m.text.eq_ignore_ascii_case("ON")) || p.now.at(k).is_none() {
                    continue;
                }
                let mut on = p.now.str(&format!("{k}/Mode")).eq_ignore_ascii_case("ON");
                ui.label(name).on_hover_text(tip);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut on, "On").changed() {
                        p.now.set(&format!("{k}/Mode"), if on { "ON" } else { "OFF" });
                        hit.push(k);
                    }
                    let path = format!("{k}/Level");
                    let (lo, hi) = (o.num("Level/Min"), o.num("Level/Max"));
                    if on && hi > lo && p.now.at(&path).is_some() {
                        let mut v = p.now.num(&path);
                        ui.spacing_mut().slider_width = 120.0;
                        if ui.add(Slider::new(&mut v, lo..=hi).integer()).changed() {
                            p.now.set(&path, v.round());
                            hit.push(k);
                        }
                    }
                });
                ui.end_row();
            }
        });
        for k in hit {
            p.waiting.insert(k.into());
            p.touched.insert(k.into());
            p.at = Instant::now();
        }
        ui.add_space(12.0);
        let undo = ui.add_enabled(!p.touched.is_empty() && !p.sending, egui::Button::new("Undo my changes")).clicked();
        ui.label(muted("Changes are saved to the camera right away."));
        if undo {
            p.undo();
        }
        self.send_picture();
    }

    /// Wait until the slider rests, then send the changed parts together.
    fn send_picture(&mut self) {
        let Load::Ready(p) = &mut self.setup.pic else { return };
        if p.waiting.is_empty() || p.sending {
            return;
        }
        let rest = Duration::from_millis(350);
        if p.at.elapsed() < rest {
            return self.ctx.request_repaint_after(rest);
        }
        let names = std::mem::take(&mut p.waiting);
        let parts: Vec<El> = p.now.kids.iter().filter(|k| names.contains(&k.name)).cloned().collect();
        p.sending = true;
        self.cam_job(move |c, src, _| c.set_picture(src, &parts), |a, r| {
            if let Load::Ready(p) = &mut a.setup.pic {
                p.sending = false;
            }
            if let Err(e) = r {
                a.note(format!("Not saved. {e}"), true);
                a.setup.pic = Load::Idle; // show what the camera really has
            }
        });
    }

    // ---- video quality --------------------------------------------------
    fn tab_video(&mut self, ui: &mut Ui, d: &Dev) {
        if let Load::Idle = self.setup.vid {
            self.setup.vid = Load::Busy;
            let list: Vec<String> = d.channels.get(self.setup.ch).map(|c| c.streams.iter().map(|s| s.encoder.clone()).collect()).unwrap_or_default();
            self.cam_job(move |c, _, _| {
                let mut seen = BTreeSet::new();
                list.into_iter().filter(|e| seen.insert(e.clone())).enumerate().map(|(i, e)| {
                    let (cfg, codecs) = c.encoder(&e)?;
                    let title = match i { 0 => "Main video (full view and recording)".into(), 1 => "Small video (grid view and phone)".into(), n => format!("Extra video {n}") };
                    Ok(Enc { title, first: cfg.clone(), now: cfg, codecs })
                }).collect::<Res<Vec<_>>>()
            }, |a, r| a.setup.vid = match r { Ok(v) => Load::Ready(v), Err(e) => Load::Failed(e.to_string()) });
        }
        let (_, again) = Self::gate(ui, &self.setup.vid);
        if again {
            self.setup.vid = Load::Idle;
        }
        if let (Load::Idle, Load::Ready(_)) = (&self.setup.mic, &self.setup.vid) {
            self.setup.mic = Load::Busy;
            let n = d.number(self.setup.ch);
            self.cam_job(move |c, _, _| mic::mic(c, n), |a, r| a.setup.mic = match r { Ok(m) => Load::Ready((m.clone(), m)), Err(e) => Load::Failed(e.to_string()) });
        }
        let saving = self.setup.saving;
        let Load::Ready(list) = &mut self.setup.vid else { return };
        let mut send = None;
        for (i, e) in list.iter_mut().enumerate() {
            card(ui, |ui| {
                ui.label(RichText::new(&e.title).strong());
                ui.add_space(4.0);
                egui::Grid::new(("enc", i)).num_columns(2).spacing([18.0, 10.0]).show(ui, |ui| encoder_form(ui, i, e));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let changed = e.now != e.first;
                    if ui.add_enabled(changed && !saving, primary("Save")).clicked() {
                        send = Some(e.now.clone());
                    }
                    if ui.add_enabled(changed && !saving, egui::Button::new("Cancel changes")).clicked() {
                        e.now = e.first.clone();
                    }
                });
            });
            ui.add_space(8.0);
        }
        if let Some(cfg) = send {
            let id = d.id;
            self.save_job("Saved. The video restarts for a moment.", move |c, _, _| c.set_encoder(&cfg), move |a| {
                a.setup.vid = Load::Idle;
                a.setup.preview = None;
                a.live.drop_device(id);
                if let Some(cam) = a.dev(id).and_then(|d| d.cam.clone()) {
                    a.bg(move || cam.channels(), move |a, r| {
                        a.setup.preview = None;
                        if let (Ok(ch), Some(d)) = (r, a.dev_mut(id)) {
                            d.channels = ch;
                        }
                    });
                }
            });
        }
        // Many cameras have no microphone. Then there is simply nothing here.
        let Load::Ready((was, now)) = &mut self.setup.mic else { return };
        let mut send = None;
        card(ui, |ui| {
            ui.label(RichText::new("Sound").strong());
            ui.add_space(4.0);
            ui.checkbox(&mut now.on, "Microphone on, in live video and recordings");
            if let Some(v) = &mut now.volume {
                ui.add_enabled_ui(now.on, |ui| ui.horizontal(|ui| {
                    ui.label("Volume");
                    ui.add(Slider::new(v, 0..=100));
                }));
            }
            ui.add_space(6.0);
            if ui.add_enabled(now != was && !saving, primary("Save ")).clicked() {
                send = Some(((now.on != was.on).then_some(now.on), now.volume.filter(|_| now.volume != was.volume)));
            }
        });
        if let Some((on, volume)) = send {
            let n = d.number(self.setup.ch);
            self.save_job("Sound settings saved.", move |c, _, _| mic::set_mic(c, n, on, volume), |a| a.setup.mic = Load::Idle);
        }
    }

    // ---- text on the picture --------------------------------------------
    fn tab_text(&mut self, ui: &mut Ui) {
        if let Load::Idle = self.setup.txt {
            self.setup.txt = Load::Busy;
            self.cam_job(|c, _, vsc| c.texts(vsc), |a, r| a.setup.txt = match r {
                Ok(v) => Load::Ready(v.into_iter().map(|e| (e.clone(), e)).collect()),
                Err(e) => Load::Failed(e.to_string()),
            });
        }
        let (_, again) = Self::gate(ui, &self.setup.txt);
        if again {
            self.setup.txt = Load::Idle;
        }
        let saving = self.setup.saving;
        let Load::Ready(list) = &mut self.setup.txt else { return };
        ui.label("The camera draws this text on its video and recordings.");
        ui.add_space(6.0);
        let mut n = 0;
        for (_, e) in list.iter_mut() {
            if e.str("TextString/Type") == "Plain" {
                n += 1;
                ui.label(format!("Text {n}"));
                let mut t = e.str("TextString/PlainText").to_string();
                if ui.add(field(TextEdit::singleline(&mut t).char_limit(60).desired_width(320.0))).changed() {
                    put(e.at_mut("TextString").unwrap(), "PlainText", t);
                }
            } else {
                ui.label(muted("The date and time are shown as well."));
            }
        }
        if n == 0 {
            ui.label("This camera has no text that can be changed here. Use its web page to add some.");
            return;
        }
        ui.add_space(6.0);
        let changed: Vec<El> = list.iter().filter(|(a, b)| a != b).map(|x| x.1.clone()).collect();
        if ui.add_enabled(!changed.is_empty() && !saving, primary("Save")).clicked() {
            self.save_job("Text saved.", move |c, _, _| changed.iter().try_for_each(|e| c.set_text(e)), |a| a.setup.txt = Load::Idle);
        }
    }

    // ---- network --------------------------------------------------------
    fn tab_network(&mut self, ui: &mut Ui, d: &Dev) {
        if let Load::Idle = self.setup.net {
            self.setup.net = Load::Busy;
            self.cam_job(|c, _, _| c.network(), |a, r| a.setup.net = match r { Ok(n) => Load::Ready(NetForm::new(n)), Err(e) => Load::Failed(e.to_string()) });
        }
        let (_, again) = Self::gate(ui, &self.setup.net);
        if again {
            self.setup.net = Load::Idle;
        }
        let saving = self.setup.saving;
        let Load::Ready(f) = &mut self.setup.net else { return };
        ui.radio_value(&mut f.dhcp, false, "Fixed address (best for cameras)");
        ui.radio_value(&mut f.dhcp, true, "Automatic address from the router (DHCP)");
        ui.add_space(8.0);
        ui.add_enabled_ui(!f.dhcp, |ui| {
            egui::Grid::new("net").num_columns(2).spacing([18.0, 10.0]).show(ui, |ui| {
                let [d1, d2] = &mut f.dns;
                for (name, v) in [("IP address", &mut f.ip), ("Subnet mask", &mut f.mask), ("Router (gateway)", &mut f.gateway), ("DNS 1", d1), ("DNS 2", d2)] {
                    ui.label(name);
                    ui.add(field(TextEdit::singleline(v).desired_width(200.0)));
                    ui.end_row();
                }
            });
        });
        ui.add_space(8.0);
        let start = NetForm::new(f.first.clone());
        let same = (f.dhcp, &f.ip, &f.mask, &f.gateway, &f.dns) == (start.dhcp, &start.ip, &start.mask, &start.gateway, &start.dns);
        let check = if same { Ok(f.first.clone()) } else { f.check() };
        if let Err(e) = &check {
            ui.colored_label(bad(), e);
        }
        if ui.add_enabled(check.is_ok() && !same && !saving, primary("Save")).clicked() {
            let (n, id, old) = (check.unwrap(), d.id, f.first.clone());
            let mut t = if n.dhcp {
                "The router will choose a new address. This app will look for the camera again afterwards.".to_string()
            } else if n.ip != old.ip {
                format!("The address will change from {} to {}. This app will look for the camera again afterwards.", old.ip, n.ip)
            } else {
                "The network settings of this device will change.".into()
            };
            if n.ip != old.ip || n.dhcp != old.dhcp {
                t += if d.recorder() { "\n\nOther apps and phones that use the old address must be changed too." } else { "\n\nIf a recorder saves this camera, change the camera's address in the recorder too, or it will stop recording it." };
            }
            self.ask("Change the network settings?", t, "Change", move |a| a.save_network(id, n, old));
        }
    }

    fn save_network(&mut self, id: u64, n: Network, old: Network) {
        if !self.still_there(id) {
            return;
        }
        self.setup.saving = true;
        let to = n.clone();
        self.cam_job(move |c, _, _| {
            let new = !n.dhcp && n.ip != old.ip;
            if new && ([80, 443, 554].iter().any(|p| crate::net::is_open(&n.ip, *p, 700)) || (find::nearby(&n.ip) && !find::mac_of(&n.ip).is_empty())) {
                return Err(Fail::Other(format!("Another device already uses {}.", n.ip)));
            }
            c.set_network(&n)
        }, move |a, r| {
            a.setup.saving = false;
            match r {
                Err(e) => a.note(format!("Not saved. {e}"), true),
                Ok(restart) => {
                    a.note(if restart { "Saved. The device must restart to use the new address. You can do that on the Device tab." } else { "Network settings saved. Looking for the camera again..." }, false);
                    a.live.drop_device(id);
                    if restart {
                        a.setup.net = Load::Idle;
                        return;
                    }
                    if let Some(d) = a.dev_mut(id) {
                        if !to.dhcp {
                            d.s.ip = to.ip.clone();
                        }
                        // The saved web address may still hold the old IP; it is found again by the search.
                        d.s.xaddr = d.s.xaddr.replace(&format!("//{}", old_host(&d.s.xaddr)), &format!("//{}", d.s.ip));
                        (d.status, d.cam) = (Status::Offline, None);
                    }
                    a.setup.forget();
                    a.save();
                    a.page = Page::Devices;
                    a.bg(|| std::thread::sleep(Duration::from_secs(5)), |a, _| a.search(false));
                }
            }
        });
    }

    // ---- date and time --------------------------------------------------
    fn tab_clock(&mut self, ui: &mut Ui) {
        if let Load::Idle = self.setup.clk {
            self.setup.clk = Load::Busy;
            self.cam_job(|c, _, _| c.clock().map(|k| (k, now())), |a, r| a.setup.clk = match r {
                Ok((k, t)) => Load::Ready(ClockForm { gap: k.utc.map(|u| u - t), auto: k.auto, server: if k.server.is_empty() { "pool.ntp.org".into() } else { k.server.clone() }, first: k }),
                Err(e) => Load::Failed(e.to_string()),
            });
        }
        let (_, again) = Self::gate(ui, &self.setup.clk);
        if again {
            self.setup.clk = Load::Idle;
        }
        let saving = self.setup.saving;
        let Load::Ready(f) = &mut self.setup.clk else { return };
        let mut send = None;
        if let Some(g) = f.gap {
            ui.label(RichText::new(gap_text(g)).size(16.0).color(if g.abs() < 30 { good() } else { warn() }));
        }
        if let Some(z) = zone_text(&f.first.zone) {
            ui.label(muted(format!("Time zone on the camera: {z}")));
        }
        ui.add_space(8.0);
        if ui.add_enabled(!saving, primary("Set to this PC's time")).clicked() {
            send = Some(Clock { auto: false, ..f.first.clone() });
        }
        if f.first.auto {
            ui.label(muted("This also turns the automatic time off."));
        }
        ui.add_space(12.0);
        ui.checkbox(&mut f.auto, "Keep the time correct automatically from the internet");
        ui.add_enabled_ui(f.auto, |ui| ui.horizontal(|ui| {
            ui.label("Time server");
            ui.add(field(TextEdit::singleline(&mut f.server).desired_width(200.0)));
        }));
        let name = f.server.trim();
        let good = !name.is_empty() && name.len() < 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c));
        let changed = f.auto != f.first.auto || (f.auto && name != f.first.server);
        if ui.add_enabled(changed && (good || !f.auto) && !saving, egui::Button::new("Save")).clicked() {
            send = Some(Clock { auto: f.auto, server: name.into(), ..f.first.clone() });
        }
        if let Some(c) = send {
            self.save_job("Date and time saved.", move |cam, _, _| cam.set_clock(&c), |a| a.setup.clk = Load::Idle);
        }
    }

    // ---- device ---------------------------------------------------------
    fn tab_device(&mut self, ui: &mut Ui, d: &Dev) {
        egui::Grid::new("info").num_columns(2).spacing([24.0, 9.0]).show(ui, |ui| {
            for (k, v) in [("Name", d.title()), ("Maker", &d.info.maker), ("Model", &d.info.model), ("Firmware", &d.info.firmware), ("Serial number", &d.info.serial), ("IP address", &d.s.ip), ("Hardware address", &d.s.mac)] {
                if !v.is_empty() {
                    ui.label(muted(k));
                    ui.add(egui::Label::new(v).selectable(true));
                    ui.end_row();
                }
            }
        });
        ui.add_space(12.0);
        let id = d.id;
        ui.horizontal(|ui| {
            if ui.button("Rename").clicked() {
                self.open(Dialog::Rename { id, name: d.s.name.clone() });
            }
            if ui.button("Open its web page").clicked() {
                open_outside(&format!("https://{}/", d.s.ip));
            }
            if ui.button("Restart").clicked() {
                self.ask("Restart this device?", format!("{} will be off for about a minute. Nothing is recorded during that time.", d.title()), "Restart", move |a| {
                    if !a.still_there(id) {
                        return;
                    }
                    a.save_job("Restarting. It comes back in about a minute.", |c, _, _| c.restart(), move |a| {
                        a.live.drop_device(id);
                        a.setup.preview = None;
                    });
                });
            }
        });
        ui.add_space(8.0);
        ui.label(muted("To change the password, open the web page. If a recorder uses this camera, enter the new password there too."));
    }
}

fn old_host(xaddr: &str) -> String {
    xaddr.split("//").nth(1).unwrap_or("").split(['/', ':']).next().unwrap_or("").to_string()
}

/// Change a value, or add it when the camera offers the setting but did not report a value.
fn put(e: &mut El, name: &str, v: impl ToString) {
    let v = v.to_string();
    if !e.set(name, &v) {
        e.kids.push(El::leaf(TT, name, v));
    }
}

fn encoder_form(ui: &mut Ui, i: usize, e: &mut Enc) {
    let cur = e.now.str("Encoding").to_string();
    ui.label("Format");
    ComboBox::from_id_salt(("codec", i)).selected_text(nice(&cur)).show_ui(ui, |ui| {
        for c in &e.codecs {
            if ui.selectable_label(c.name == cur, nice(&c.name)).clicked() && c.name != cur {
                e.now.set("Encoding", &c.name);
                // A profile of the other format would be refused.
                if !c.profiles.is_empty() && !c.profiles.iter().any(|p| p == e.now.attr("Profile")) {
                    let p = c.profiles.iter().find(|p| *p == "Main").unwrap_or(&c.profiles[0]);
                    e.now.set_attr("Profile", p);
                }
            }
        }
    });
    ui.end_row();
    let cur = e.now.str("Encoding").to_string();
    let Some(c) = e.codecs.iter().find(|c| c.name == cur) else { return };
    let size = (e.now.num("Resolution/Width") as u32, e.now.num("Resolution/Height") as u32);
    ui.label("Picture size");
    ComboBox::from_id_salt(("size", i)).selected_text(format!("{} x {}", size.0, size.1)).show_ui(ui, |ui| {
        for s in &c.sizes {
            if ui.selectable_label(*s == size, format!("{} x {}", s.0, s.1)).clicked() {
                e.now.set("Resolution/Width", s.0);
                e.now.set("Resolution/Height", s.1);
            }
        }
    });
    ui.end_row();
    let fps = e.now.num("RateControl/FrameRateLimit");
    ui.label("Pictures per second");
    ComboBox::from_id_salt(("fps", i)).selected_text(format!("{fps}")).show_ui(ui, |ui| {
        for f in &c.fps {
            if ui.selectable_label(*f as f32 == fps, f.to_string()).clicked() && *f as f32 != fps {
                e.now.set("RateControl/FrameRateLimit", f);
            }
        }
    });
    ui.end_row();
    if c.rate.1 > c.rate.0 && e.now.at("RateControl/BitrateLimit").is_some() {
        let mut r = e.now.num("RateControl/BitrateLimit") as u32;
        ui.label("Data rate");
        if ui.add(egui::DragValue::new(&mut r).range(c.rate.0..=c.rate.1).speed(16).suffix(" kbit/s")).on_hover_text("Higher looks better but fills the recorder's disk faster").changed() {
            e.now.set("RateControl/BitrateLimit", r);
        }
        ui.end_row();
    }
}

fn nice(codec: &str) -> String {
    match codec { "H265" => "H.265 (smaller files)".into(), "H264" => "H.264 (plays everywhere)".into(), c => c.into() }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_mistakes_are_caught() {
        let base = || NetForm::new(Network { ip: "192.168.0.50".into(), prefix: 24, gateway: "192.168.0.1".into(), dns: vec!["8.8.8.8".into()], ..Default::default() });
        assert!(base().check().is_ok_and(|n| n == base().first));
        for (ip, gw) in [("192.168.0", "192.168.0.1"), ("192.168.0.255", "192.168.0.1"), ("192.168.0.0", ""), ("192.168.1.5", "192.168.0.1"), ("192.168.0.1", "192.168.0.1"), ("127.0.0.1", ""), ("192.168.0.9", "x")] {
            let mut f = base();
            (f.ip, f.gateway) = (ip.into(), gw.into());
            assert!(f.check().is_err(), "{ip} {gw} should be refused");
        }
    }

    #[test]
    fn clock_wording() {
        assert_eq!(["IST-5:30", "CST-8:00:00", "GMT0", "EST+5", "UTC+03:00"].map(|z| zone_text(z).unwrap()), ["UTC+5:30", "UTC+8:00", "UTC", "UTC-5:00", "UTC-3:00"]);
        assert!(["CET-1CEST,M3.5.0,M10.5.0/3", "", "India"].iter().all(|z| zone_text(z).is_none()));
        assert_eq!(gap_text(1), "The clock is correct.");
        assert_eq!(gap_text(-754), "The clock is 12 min 34 s behind this PC.");
        assert_eq!(gap_text(7260), "The clock is 2 h 1 min ahead of this PC.");
    }
}
