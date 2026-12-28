//! Family: who may watch, who watched, and invites. The recorder keeps the accounts and the history.
use crate::app::{App, Dev, Dialog, Page, Status};
use crate::net::Fail;
use crate::old::{day, MONTHS};
use crate::onvif::{Camera, Res};
use crate::settings::Load;
use crate::store::{protect, unprotect, Person, Saved, Seat};
use crate::theme::*;
use camcore::family::{self, Login, Member};
use camcore::invite::{new_code, Invite, Seat as Place};
use camcore::rtsp;
use eframe::egui::{self, Align, Color32, Layout, Rect, RichText, Sense, Ui, Vec2};
use std::sync::Arc;
use std::time::Instant;

#[derive(Default)]
pub struct People {
    dev: Option<u64>,
    pub list: Load<Vec<Member>>,
    visits: Vec<Login>,
    /// All 30 days are there.
    whole: bool,
    /// This recorder keeps no history, or does not share it.
    mute: bool,
    busy: u8,
    asked: Option<Instant>,
}

impl People {
    #[cfg(feature = "selftest")]
    pub fn loading(&self) -> bool {
        self.busy > 0
    }
}

/// An invite that was made: the link, the code, and the QR code as rows of dots.
#[derive(Clone)]
pub struct Made {
    pub link: String,
    pub code: String,
    side: usize,
    dots: Vec<bool>,
}

#[derive(Default)]
pub struct InviteForm {
    dev: u64,
    pub name: String,
    pub made: Option<Made>,
    pub busy: bool,
    error: String,
}

#[derive(Default)]
pub struct JoinForm {
    pub text: String,
    pub invite: Option<Invite>,
    pub code: String,
    pub busy: bool,
    pub error: String,
}

/// "today 21:14". The recorder writes its own local time.
fn ago(time: &str) -> String {
    let (Some(d), Some(clock)) = (time.get(..10), time.get(11..16)) else { return time.into() };
    if d == day(0) {
        return format!("today {clock}");
    }
    if d == day(1) {
        return format!("yesterday {clock}");
    }
    let n = |r: std::ops::Range<usize>| time.get(r).and_then(|x| x.parse::<usize>().ok()).unwrap_or(1);
    format!("{} {} {clock}", n(8..10), MONTHS[n(5..7).clamp(1, 12) - 1])
}

fn shade(user: &str, owner: bool) -> Color32 {
    let c = [(127, 182, 168), (227, 154, 123), (157, 178, 224), (197, 155, 201), (143, 191, 116)];
    let (r, g, b) = if owner { (245, 184, 61) } else { c[user.bytes().map(usize::from).sum::<usize>() % c.len()] };
    Color32::from_rgb(r, g, b)
}

fn avatar(ui: &mut Ui, name: &str, c: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 20.0, c);
    let l = name.trim().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or("?".into());
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, l, egui::FontId::proportional(18.0), Color32::from_rgb(21, 23, 26));
}

fn make(d: &Dev, p: &Person) -> Option<(Made, String)> {
    let secret = unprotect(&p.secret);
    let [pass, port, code] = secret.split(' ').collect::<Vec<_>>()[..] else { return None };
    let code = if code.len() == 8 { code.to_string() } else { new_code() };
    let cameras = d.channels.iter().enumerate().filter_map(|(i, c)| c.streams.first().map(|s| Place { number: d.number(i), name: d.channel_title(i), w: s.w, h: s.h })).collect();
    let i = Invite { name: d.title().into(), host: d.s.ip.clone(), port: d.s.port, tls: d.s.tls, rtsp: port.parse().ok()?, user: p.user.clone(), to: p.name.clone(), cameras,
        trust: d.cam.as_ref().map(|c| c.trust.text()).unwrap_or(d.s.trust.clone()), ..Default::default() };
    let link = i.link(pass, &code);
    let q = qrcode::QrCode::with_error_correction_level(&link, qrcode::EcLevel::L).ok()?;
    let keep = format!("{pass} {port} {code}");
    Some((Made { link, code, side: q.width(), dots: q.to_colors().iter().map(|c| *c == qrcode::Color::Dark).collect() }, keep))
}

impl App {
    fn owner_dev(&self) -> Option<&Dev> {
        self.devs.iter().find(|d| d.recorder() && !d.s.guest && d.status == Status::Ready)
    }

    fn person_name(&self, d: &Dev, m: &Member) -> String {
        if m.name == d.s.user && !self.data.me.trim().is_empty() {
            return self.data.me.trim().into();
        }
        let known = self.data.people.iter().find(|p| p.user == m.name && p.device == d.key()).map(|p| p.name.clone());
        known.or(Some(m.memo.clone()).filter(|x| m.name.starts_with("cm_") && !x.trim().is_empty())).unwrap_or(m.name.clone())
    }

    /// Ask for the accounts, and for the history from the newest day back. Each part shows as soon as it is there.
    pub fn family_load(&mut self) {
        let Some((id, Some(cam))) = self.owner_dev().map(|d| (d.id, d.cam.clone())) else { return };
        if self.family.dev != Some(id) {
            self.family = People { dev: Some(id), ..Default::default() };
        }
        if self.family.busy > 0 {
            return;
        }
        (self.family.busy, self.family.asked) = (2, Some(Instant::now()));
        if !matches!(self.family.list, Load::Ready(_)) {
            self.family.list = Load::Busy;
        }
        let (c, soon, late) = (cam.clone(), format!("{} 23:59:59", day(-1)), format!("{} 00:00:00", day(2)));
        self.bg(move || family::members(&c), move |a, r| {
            a.family.busy -= 1;
            match r {
                Ok(l) => a.family.list = Load::Ready(l),
                Err(e) if !matches!(a.family.list, Load::Ready(_)) => a.family.list = Load::Failed(e.to_string()),
                Err(e) => a.note(e.to_string(), true),
            }
        });
        let c = cam.clone();
        self.bg(move || family::logins(&c, &late, &soon), move |a, r| {
            match a.visits(r) {
                true if !a.family.whole => a.bg(move || family::logins(&cam, &format!("{} 00:00:00", day(30)), &format!("{} 00:00:00", day(2))), |a, r| {
                    a.family.busy -= 1;
                    a.family.whole = a.visits(r);
                }),
                _ => a.family.busy -= 1,
            }
        });
    }

    fn visits(&mut self, r: Res<Vec<Login>>) -> bool {
        match r {
            Ok(new) => {
                let (f, first) = (&mut self.family, day(30));
                f.visits.extend(new);
                f.visits.retain(|v| v.time.as_str() >= first.as_str());
                f.visits.sort_by(|a, b| b.time.cmp(&a.time));
                // Several logins within ten minutes are one visit.
                let mut seen = std::collections::HashSet::new();
                f.visits.retain(|v| seen.insert((v.user.clone(), v.time.get(..15).unwrap_or("").to_string())));
                true
            }
            Err(Fail::Unsupported(_)) => { self.family.mute = true; false }
            Err(_) => false,
        }
    }

    /// For the home page: who else watched last.
    pub fn last_visitor(&mut self) -> Option<String> {
        if self.family.asked.is_none() {
            self.family_load();
        }
        let (d, Load::Ready(l)) = (self.owner_dev()?, &self.family.list) else { return None };
        self.family.visits.iter().filter(|v| v.user != d.s.user).find_map(|v| l.iter().find(|m| m.name == v.user).map(|m| format!("{} watched {}", self.person_name(d, m), ago(&v.time))))
    }

    pub fn family_page(&mut self, ui: &mut Ui) {
        let Some(d) = self.owner_dev().cloned() else {
            title(ui, "Family");
            let wait = self.searching || self.devs.iter().any(|d| d.status == Status::SigningIn);
            let away = self.away();
            let (h, t, b) = if self.devs.iter().any(|d| d.s.guest) { ("Shared with you", "Only the owner of the recorder can invite people.", "") }
                else if let Some(t) = &away { ("Your recorder is out of reach", t.as_str(), "") }
                else if wait { ("Looking for your recorder", "This takes a few seconds.", "") }
                else { ("Share with your family", "Sign in to your recorder first. Then everyone gets a login of their own that can only watch.", "Find my recorder") };
            if empty(ui, h, t, b) {
                self.page = Page::Devices;
            }
            return;
        };
        if self.family.dev != Some(d.id) || matches!(self.family.list, Load::Idle) {
            self.family_load();
        }
        let mut invite = false;
        ui.horizontal(|ui| {
            title(ui, "Family");
            if self.family.busy > 0 {
                ui.spinner();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                invite = ui.add_enabled(d.near, primary("Invite someone")).on_disabled_hover_text("You can invite people when you are on the home network.").clicked();
                if ui.add_enabled(self.family.busy == 0, egui::Button::new("Refresh")).clicked() {
                    self.family.whole = false;
                    self.family_load();
                }
            });
        });
        ui.label(muted("Each person gets a login of their own. It can watch, but not change anything, and you can take it back at any time."));
        ui.add_space(10.0);
        let mut list = match &self.family.list {
            Load::Ready(l) => l.clone(),
            Load::Failed(e) => return drop(ui.colored_label(bad(), e)),
            _ => return,
        };
        list.sort_by_key(|m| !m.admin);
        let visits = self.family.visits.clone();
        let mut open = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(760.0);
            for m in &list {
                let name = self.person_name(&d, m);
                let last = visits.iter().find(|v| v.user == m.name);
                let text = match last {
                    _ if m.online == Some(true) => "Watching now".to_string(),
                    Some(v) => format!("Last seen {}", ago(&v.time)),
                    None if self.family.mute || !self.family.whole => if m.admin { "Owner".into() } else { "Can watch".into() },
                    None if self.data.people.iter().any(|p| p.user == m.name) => "Has not joined yet".into(),
                    None => "Not seen in the last 30 days".into(),
                };
                card(ui, |ui| ui.horizontal(|ui| {
                    avatar(ui, &name, shade(&m.name, m.admin));
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 240.0).max(160.0));
                        ui.add_space(1.0);
                        ui.label(RichText::new(&name).size(16.0).strong());
                        ui.label(RichText::new(text).size(13.0).color(if m.online == Some(true) { good() } else { dim() }));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if m.admin {
                            ui.label(muted("Can change everything"));
                            return;
                        }
                        if ui.add_enabled(d.near, egui::Button::new("Remove")).clicked() {
                            open = Some((m.name.clone(), name.clone(), true));
                        }
                        if self.data.people.iter().any(|p| p.user == m.name && p.device == d.key()) && ui.button("Show invite").clicked() {
                            open = Some((m.name.clone(), name.clone(), false));
                        }
                    });
                }));
                ui.add_space(8.0);
            }
            if self.family.mute {
                ui.label(muted("This recorder does not share its login history."));
            } else if !visits.is_empty() {
                ui.add_space(8.0);
                ui.label(muted("Activity in the last 30 days"));
                for v in visits.iter().take(60) {
                    let m = list.iter().find(|m| m.name == v.user);
                    let name = m.map(|m| self.person_name(&d, m)).unwrap_or_else(|| format!("{} (removed)", camcore::family::name_of(&v.user)));
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(16.0, 22.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.5, shade(&v.user, m.is_some_and(|m| m.admin)));
                        ui.label(name);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(muted(ago(&v.time))));
                    });
                }
            }
        });
        if invite {
            self.open(Dialog::Invite(InviteForm { dev: d.id, ..Default::default() }));
        }
        match open {
            Some((user, name, true)) => {
                let id = d.id;
                self.ask(&format!("Remove {name}?"), "Their login stops working. You can invite them again later.", "Remove", move |a| a.uninvite(id, user, name));
            }
            Some((user, name, false)) => {
                self.open(Dialog::Invite(InviteForm { dev: d.id, name, busy: true, ..Default::default() }));
                self.show_invite(d.id, user);
            }
            None => {}
        }
    }

    fn uninvite(&mut self, id: u64, user: String, name: String) {
        let Some(cam) = self.dev(id).and_then(|d| d.cam.clone()) else { return };
        let u = user.clone();
        self.bg(move || family::remove(&cam, &u), move |a, r| {
            match r {
                Ok(()) => {
                    a.data.people.retain(|p| p.user != user);
                    if let Load::Ready(l) = &mut a.family.list {
                        l.retain(|m| m.name != user);
                    }
                    a.note(format!("{name} was removed."), false);
                    a.save();
                }
                Err(e) => a.note(format!("{name} was not removed. {e}"), true),
            }
        });
    }

    fn show_invite(&mut self, id: u64, user: String) {
        let (Some(d), Some(p)) = (self.dev(id).cloned(), self.data.people.iter().find(|p| p.user == user).cloned()) else { return };
        self.bg(move || make(&d, &p), move |a, r| {
            if let Some((_, secret)) = &r {
                if let Some(p) = a.data.people.iter_mut().find(|p| p.user == user) {
                    p.secret = protect(secret);
                }
                a.save();
            }
            if let Some(Dialog::Invite(f)) = &mut a.dialog {
                f.busy = false;
                match r {
                    Some((m, _)) => f.made = Some(m),
                    None => f.error = "This invite cannot be shown any more. Remove this person and invite them again.".into(),
                }
            }
        });
    }

    fn make_invite(&mut self, id: u64, name: String) {
        let Some((cam, profile, key)) = self.dev(id).and_then(|d| Some((d.cam.clone()?, d.channels.iter().find_map(|c| c.streams.first())?.profile.clone(), d.key().to_string()))) else { return };
        let n = name.clone();
        let work = move |cam: Arc<Camera>| -> Res<_> {
            let (user, pass) = family::invite(&cam, &n)?;
            Ok((user, pass, cam.web().unwrap_or((443, true)), rtsp::door(&cam, &profile)?.0))
        };
        self.bg(move || work(cam), move |a, r| match r {
            Ok((user, pass, (port, tls), video)) => {
                if let Some(d) = a.dev_mut(id) {
                    (d.s.port, d.s.tls) = (port, tls);
                }
                a.data.people.push(Person { device: key, user: user.clone(), name: name.clone(), secret: protect(&format!("{pass} {video} -")) });
                if let Load::Ready(l) = &mut a.family.list {
                    l.push(Member { name: user.clone(), memo: name, ..Default::default() });
                }
                a.save();
                a.show_invite(id, user);
            }
            Err(e) => if let Some(Dialog::Invite(f)) = &mut a.dialog {
                f.busy = false;
                f.error = if let Fail::Unsupported(_) = e { "This recorder does not let the app add people.".into() } else { e.to_string() };
            }
        });
    }

    #[cfg(feature = "selftest")]
    pub fn test_invite(&mut self, id: u64, name: &str) {
        if let Some(Dialog::Invite(f)) = &mut self.dialog {
            (f.dev, f.name, f.busy) = (id, name.into(), true);
        }
        self.make_invite(id, name.into());
    }

    /// The window that makes an invite and shows it. False: close it.
    pub fn invite_ui(&mut self, ui: &mut Ui, f: &mut InviteForm, first: bool, enter: bool) -> bool {
        let mut keep = true;
        let Some(m) = f.made.clone() else {
            ui.label(RichText::new("Invite someone").size(18.0).strong());
            if f.busy {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| { ui.spinner(); ui.label(muted("Making the invite")); });
                ui.add_space(20.0);
                return keep;
            }
            ui.label(muted("They can watch live and old video. They cannot change or delete anything."));
            ui.add_space(8.0);
            let e = ui.add(egui::TextEdit::singleline(&mut f.name).char_limit(30).hint_text("Name, like Mom").desired_width(f32::INFINITY).margin(egui::vec2(8.0, 7.0)));
            if first {
                e.request_focus();
            }
            if !f.error.is_empty() {
                ui.colored_label(bad(), &f.error);
            }
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let name = f.name.trim().to_string();
                if ui.add_enabled(!name.is_empty(), primary("Make the invite")).clicked() || (enter && !name.is_empty()) {
                    (f.busy, f.error) = (true, String::new());
                    self.make_invite(f.dev, name);
                }
                keep &= !ui.button("Cancel").clicked();
            });
            return keep;
        };
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(format!("Invite for {}", f.name.trim())).size(18.0).strong());
            ui.add_space(6.0);
            let (area, _) = ui.allocate_exact_size(Vec2::splat(280.0), Sense::hover());
            ui.painter().rect_filled(area, 14, Color32::WHITE);
            let unit = (264.0 / (m.side + 2) as f32 * ui.ctx().pixels_per_point()).floor().max(1.0) / ui.ctx().pixels_per_point();
            let start = area.center() - Vec2::splat(unit * m.side as f32 / 2.0);
            for (i, _) in m.dots.iter().enumerate().filter(|d| *d.1) {
                ui.painter().rect_filled(Rect::from_min_size(start + Vec2::new((i % m.side) as f32, (i / m.side) as f32) * unit, Vec2::splat(unit)), 0, Color32::BLACK);
            }
            ui.label(muted(format!("Let {} point their phone's camera at this picture, or send the link.", f.name.trim())));
            ui.add_space(4.0);
            ui.label(RichText::new(format!("{} {}", &m.code[..4], &m.code[4..])).size(28.0).strong().color(accent()));
            ui.label(muted("Tell them this code yourself. The invite opens only with it."));
        });
        ui.add_space(10.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(primary("Copy the link")).clicked() {
                ui.ctx().copy_text(format!("Watch our cameras with CCTV Manager. This invite is only for {}. Ask me for the code:\n{}", f.name.trim(), m.link));
                self.note("Copied. Paste it into a message.", false);
            }
            keep &= !ui.button("Done").clicked();
        });
        keep
    }

    // ---- joining with an invite -----------------------------------------
    pub fn open_join(&mut self) {
        self.open(Dialog::Join(JoinForm::default()));
    }

    pub fn join(&mut self, i: Invite, code: String) {
        let c = i.clone();
        self.bg(move || c.open(&code), move |a, r| {
            let pass = match r {
                Ok(p) => p,
                Err(e) => {
                    if let Some(Dialog::Join(f)) = &mut a.dialog {
                        (f.busy, f.error) = (false, e.to_string());
                    }
                    return;
                }
            };
            a.dialog = None;
            let seats: Vec<Seat> = i.cameras.iter().map(|c| Seat { number: c.number, name: c.name.clone(), w: c.w, h: c.h, main: i.profile(c.number, false), small: i.profile(c.number, true) }).collect();
            let s = Saved { name: i.name.clone(), ip: i.host.clone(), model: "Shared with you".into(), user: i.user.clone(), secret: protect(&pass), trust: i.trust.clone(), guest: true, port: i.port, tls: i.tls,
                titles: seats.iter().map(|s| s.name.clone()).collect(), seats, ..Default::default() };
            if a.data.me.is_empty() && a.devs.iter().all(|d| d.s.user.is_empty()) {
                a.data.me = i.to.clone();
            }
            let id = a.add(s);
            a.page = Page::Home;
            a.sign_in(id, i.user.clone(), pass, true, false);
            a.save();
        });
    }

    pub fn join_ui(&mut self, ui: &mut Ui, f: &mut JoinForm, first: bool, enter: bool) -> bool {
        let mut keep = true;
        let Some(i) = f.invite.clone() else {
            ui.label(RichText::new("Join with an invite").size(18.0).strong());
            ui.label(muted("Paste the link you got."));
            ui.add_space(8.0);
            let e = ui.add(egui::TextEdit::multiline(&mut f.text).desired_rows(4).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 7.0)));
            if first {
                e.request_focus();
            }
            if !f.error.is_empty() {
                ui.colored_label(bad(), &f.error);
            }
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!f.text.trim().is_empty(), primary("Continue")).clicked() {
                    f.invite = Invite::read(&f.text);
                    f.error = if f.invite.is_none() { "This link is not complete. Copy the whole link from the message.".into() } else { String::new() };
                }
                keep &= !ui.button("Cancel").clicked();
            });
            return keep;
        };
        let known = self.devs.iter().any(|d| d.s.guest && d.s.user == i.user && d.s.ip == i.host);
        ui.label(RichText::new(if i.to.is_empty() { "You're invited".into() } else { format!("Welcome, {}", i.to) }).size(18.0).strong());
        ui.label(if known { format!("You have already joined {}.", i.name) } else { format!("You can watch {} cameras: {}.", i.cameras.len(), i.cameras.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")) });
        if known {
            ui.add_space(8.0);
            return !ui.add(primary("Close")).clicked();
        }
        ui.add_space(8.0);
        ui.label(format!("Code with {} characters", i.digits));
        let e = ui.add_enabled(!f.busy, egui::TextEdit::singleline(&mut f.code).char_limit(i.digits + 3).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 7.0)));
        if !f.busy && f.code.is_empty() {
            e.request_focus();
        }
        if !f.error.is_empty() {
            ui.colored_label(bad(), &f.error);
        }
        ui.label(muted("The person who invited you can see it in their app. They can also see when you watch."));
        ui.add_space(8.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let ready = !f.busy && f.code.chars().filter(|c| c.is_ascii_alphanumeric()).count() == i.digits;
            if ui.add_enabled(ready, primary(if f.busy { "Joining" } else { "Join" })).clicked() || (ready && enter) {
                (f.busy, f.error) = (true, String::new());
                self.join(i, f.code.clone());
            }
            keep &= !ui.button("Cancel").clicked();
        });
        keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_when() {
        assert_eq!(ago(&format!("{} 09:05:11", day(0))), "today 09:05");
        assert_eq!(ago(&format!("{} 21:14:00", day(1))), "yesterday 21:14");
        assert_eq!((ago("2026-03-07 08:01:00").as_str(), ago("odd").as_str()), ("7 Mar 08:01", "odd"));
    }
}
