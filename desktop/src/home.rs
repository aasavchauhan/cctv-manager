//! Pages without video: Home with the last pictures, the app's own settings, help and credits.
use crate::app::{open_outside, App, Dev, Page, Status};
use crate::live::{local_now, short, Tile, FULL};
use crate::store::{self, log};
use crate::theme::*;
use crate::video::photo;
use eframe::egui::{self, Align, Align2, Color32, ColorImage, FontId, Layout, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

const SOURCE: &str = "https://github.com/jason-bourne-gg/cctv-manager";

/// The last picture of each camera, so that Home needs no video.
#[derive(Default)]
pub struct Stills {
    shown: HashMap<(u64, usize), (TextureHandle, SystemTime)>,
    asked: HashSet<(u64, usize)>,
    /// The first picture did not come.
    failed: HashSet<(u64, usize)>,
    /// When the file was last looked at, and how old it was.
    looked: HashMap<(u64, usize), (Instant, Option<SystemTime>)>,
}

pub fn still_file(d: &Dev, ch: usize) -> PathBuf {
    let dir = store::dir().join("stills");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{}-{ch}.jpg", d.key().replace(|c: char| !c.is_ascii_alphanumeric() && c != '.', "-")))
}

/// Save a picture on another thread. `small` is enough for Home.
pub fn save_picture(img: Arc<ColorImage>, file: PathBuf, small: bool, done: impl FnOnce(bool) + Send + 'static) {
    std::thread::spawn(move || done(write_picture(&img, &file, small)));
}

pub fn write_picture(img: &ColorImage, file: &Path, small: bool) -> bool {
    let raw: Vec<u8> = img.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
    image::RgbImage::from_raw(img.size[0] as u32, img.size[1] as u32, raw).is_some_and(|i| {
        let i = if small && i.width() > 640 { image::imageops::thumbnail(&i, 640, 640 * i.height() / i.width()) } else { i };
        let new = file.with_extension("new");
        let write = || -> image::ImageResult<()> {
            image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(std::fs::File::create(&new)?), if small { 80 } else { 93 }).encode_image(&i)?;
            Ok(std::fs::rename(&new, file)?)
        };
        write().is_ok()
    })
}

fn load(file: &Path) -> Option<ColorImage> {
    let i = image::open(file).ok()?;
    // Graphics cards refuse very wide pictures, and that would close the app each time it starts.
    let i = if i.width().max(i.height()) > 1280 { i.thumbnail(1280, 1280) } else { i }.to_rgb8();
    Some(ColorImage::from_rgb([i.width() as usize, i.height() as usize], i.as_raw()))
}

pub fn since(t: SystemTime) -> String {
    let s = t.elapsed().map(|e| e.as_secs()).unwrap_or(0);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86399 => format!("{} h ago", s / 3600),
        86400..=172799 => "yesterday".into(),
        _ => format!("{} days ago", s / 86400),
    }
}

/// A line with a title, a second line and something on the right.
fn row<R>(ui: &mut Ui, head: &str, text: &str, right: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.set_min_height(44.0);
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 330.0).max(200.0));
            ui.add_space(3.0);
            ui.label(RichText::new(head).size(15.5));
            if !text.is_empty() {
                ui.add(egui::Label::new(muted(text)).wrap());
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), right).inner
    }).inner
}

fn group(ui: &mut Ui, head: &str, f: impl FnOnce(&mut Ui)) {
    ui.add_space(8.0);
    ui.label(muted(head));
    card(ui, f);
}

impl App {
    /// "You are away", with the name of the right Wi-Fi when it is known.
    pub fn away(&self) -> Option<String> {
        // Only devices that somebody signed in to. Others on this network say nothing about where the own ones are.
        let mine: Vec<&Dev> = self.devs.iter().filter(|d| !d.s.user.is_empty()).collect();
        let lost: Vec<&Dev> = mine.iter().filter(|d| matches!(d.status, Status::Offline | Status::Trouble(_))).copied().collect();
        if !self.searched || lost.is_empty() || lost.len() < mine.len() || lost.iter().any(|d| d.near) {
            return None;
        }
        Some(match lost.iter().map(|d| d.s.network.as_str()).find(|n| !n.is_empty() && *n != self.wifi) {
            Some(n) => format!("You are away from your cameras. They were last found on the Wi-Fi \"{n}\". Connect to it, or turn on your home VPN to watch from here."),
            None => "You are away from your cameras. Connect to their network, or turn on your home VPN to watch from here.".into(),
        })
    }

    /// Devices with a login are here, but none of them answers.
    pub fn silent(&self) -> bool {
        self.searched && self.devs.iter().any(|d| !d.s.user.is_empty() && matches!(d.status, Status::Offline | Status::Trouble(_)))
    }

    fn still(&mut self, d: &Dev, ch: usize) -> Option<(TextureHandle, SystemTime)> {
        let (key, file) = ((d.id, ch), still_file(d, ch));
        // Once a second is enough. The window is drawn far more often.
        let time = match self.stills.looked.get(&key) {
            Some((at, time)) if at.elapsed().as_millis() < 1000 => *time,
            _ => {
                let time = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
                self.stills.looked.insert(key, (Instant::now(), time));
                time
            }
        };
        if let (Some(t), true) = (time, self.stills.shown.get(&key).map(|s| s.1) != time) {
            if let Some(i) = load(&file) {
                let tex = self.ctx.load_texture("still", i, TextureOptions::LINEAR);
                self.stills.shown.insert(key, (tex, t));
            }
        }
        // Never watched on this PC: get one picture, one camera after the other.
        if time.is_none() && !self.no_video && d.status == Status::Ready && self.stills.asked.len() < 64 && !self.still_busy && self.stills.asked.insert(key) {
            if let (Some(cam), Some(s)) = (d.cam.clone(), d.channels.get(ch).and_then(|c| c.streams.last()).cloned()) {
                self.still_busy = true;
                self.bg(move || photo(&cam, &s.profile, &file), move |a, r| {
                    a.still_busy = false;
                    a.stills.looked.remove(&key);
                    if let Err(e) = r {
                        log(&format!("first picture: {e}"));
                        a.stills.failed.insert(key);
                    }
                });
            }
        }
        self.stills.shown.get(&key).cloned()
    }

    pub fn home_page(&mut self, ui: &mut Ui) {
        let hello = match local_now().3 { 5..=11 => "Good morning", 12..=16 => "Good afternoon", _ => "Good evening" };
        let name = self.data.me.split_whitespace().next().unwrap_or("");
        title(ui, &if name.is_empty() { hello.to_string() } else { format!("{hello}, {name}") });
        ui.add_space(8.0);
        if self.devs.iter().all(|d| d.s.user.is_empty()) {
            let signing = self.devs.iter().any(|d| d.status == Status::SigningIn);
            // How the last try went. The window with the password is closed by then.
            let bad = self.devs.iter().find(|d| matches!(d.status, Status::Refused | Status::Trouble(_))).map(|d| (d.id, if let Status::Trouble(t) = &d.status { t.clone() } else { String::new() }));
            let wait = signing || self.searching && bad.is_none();
            let (head, text) = if signing { ("Signing in", "This takes a few seconds.") }
                else if self.searching && bad.is_none() { ("Looking for your cameras", "This takes a few seconds.") }
                else if let Some((_, why)) = &bad {
                    if why.is_empty() { ("Wrong user name or password", "This is the password of the recorder itself, not of your Wi-Fi. After a few wrong tries it locks itself for about half an hour.") } else { ("Signing in did not work", why.as_str()) }
                }
                else if self.devs.is_empty() { ("No cameras found yet", "Is this PC on the same Wi-Fi or cable network as the cameras? Is the recorder switched on?") }
                else { ("Your cameras are here", "Sign in to your recorder once and see every camera. Your password stays on this PC.") };
            if empty(ui, head, text, if wait { "" } else if self.devs.is_empty() { "Search again" } else { "Sign in" }) {
                match bad.map(|b| b.0).or(self.devs.iter().find(|d| d.recorder()).or(self.devs.first()).map(|d| d.id)) {
                    Some(id) => self.open_sign_in(id),
                    None => self.search(true),
                }
            }
            ui.vertical_centered(|ui| {
                if wait {
                    ui.add(egui::Spinner::new().size(26.0).color(AMBER));
                    ui.add_space(8.0);
                }
                if !signing && ui.button("I have an invite").clicked() {
                    self.open_join();
                }
                if !wait && ui.button("Type the address").clicked() {
                    self.type_address();
                }
                if !wait && ui.button("Help").clicked() {
                    self.page = Page::Help;
                }
            });
            return;
        }
        let shown = self.home_sources();
        let ready = shown.iter().filter(|s| self.dev(s.0 .0).is_some_and(|d| d.status == Status::Ready)).count();
        let trouble = self.devs.iter().find(|d| !d.s.user.is_empty() && matches!(d.status, Status::Refused | Status::Changed | Status::Found)).map(|d| (d.id, d.title().to_string(), d.status == Status::Changed));
        let away = self.away();
        let mut lost: Vec<String> = shown.iter().filter_map(|s| self.dev(s.0 .0)).filter(|d| self.searched && matches!(d.status, Status::Offline | Status::Trouble(_))).map(|d| d.title().to_string()).collect();
        lost.dedup();
        if self.no_video {
            banner(ui, crate::video::MISSING);
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            card(ui, |ui| ui.horizontal(|ui| {
                ui.set_min_height(44.0);
                let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 6.0, if trouble.is_some() { bad() } else if ready > 0 { good() } else { dim() });
                ui.add_space(4.0);
                ui.label(RichText::new(match &trouble {
                    Some((_, n, true)) => format!("{n} looks like another device"),
                    Some((_, n, false)) => format!("{n} needs its password again"),
                    None if away.is_some() => "Your cameras are out of reach".into(),
                    None if ready == 0 && (self.searching || self.retrying || !self.silent()) => "Looking for your cameras".into(),
                    None if ready == 0 => "Your cameras are not answering".into(),
                    None if ready == shown.len() => if ready == 1 { "Your camera is ready".into() } else { format!("All {ready} cameras are ready") },
                    None => format!("{ready} of {} cameras are ready", shown.len()),
                }).size(17.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !lost.is_empty() {
                        let size = egui::vec2(110.0, 38.0);
                        let hit = ui.add_enabled_ui(!self.retrying, |ui| if away.is_some() { ui.add(primary("Try again").min_size(size)) } else { ui.add(egui::Button::new("Try again").min_size(size)) }).inner.clicked();
                        if hit {
                            self.retry(true);
                        }
                        if self.retrying {
                            ui.spinner();
                        }
                    }
                    let big = egui::vec2(130.0, 38.0);
                    if let Some((id, ..)) = trouble {
                        if ui.add(primary("Look into it").min_size(big)).clicked() {
                            self.open_trouble(id);
                        }
                        // One device with trouble does not keep anybody from watching the others.
                        if ready > 0 && ui.add(egui::Button::new("Watch live").min_size(big)).clicked() {
                            self.page = Page::Live;
                        }
                    } else if ui.add_enabled(ready > 0, primary("Watch live").min_size(big)).clicked() {
                        self.page = Page::Live;
                    }
                });
            }));
            ui.add_space(12.0);
            if let Some(t) = &away {
                banner(ui, t);
            } else if !lost.is_empty() {
                // The addresses fit, but the name of the Wi-Fi does not. Many homes have two names, so only ask.
                let other = self.devs.iter().filter(|d| d.status == Status::Offline).map(|d| d.s.network.as_str()).find(|n| !n.is_empty() && !self.wifi.is_empty() && *n != self.wifi);
                let next = if self.devs.iter().any(|d| matches!(d.status, Status::Trouble(_))) { "Then press Try again." } else { "The app keeps trying by itself." };
                banner(ui, &match other {
                    Some(n) => format!("Not answering: {}. Last found on the Wi-Fi \"{n}\". Are you on another network? If not, check the power and the cable.", lost.join(", ")),
                    None => format!("Not answering: {}. Check the power and the cable. {next}", lost.join(", ")),
                });
            }
            let w = ui.available_width();
            let cols = if shown.len() == 1 { 1 } else if w > 1050.0 { 4 } else if w > 640.0 { 3 } else { 2 }.min(shown.len().max(1));
            let one = ((w - 12.0 * (cols - 1) as f32) / cols as f32).min(560.0);
            for line in shown.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    for (s, name) in line {
                        if self.still_card(ui, *s, name, one) {
                            self.page = Page::Live;
                            self.open_big(*s);
                        }
                    }
                });
                ui.add_space(6.0);
            }
            ui.add_space(6.0);
            card(ui, |ui| {
                if self.devs.iter().any(|d| d.recorder()) && row(ui, "Old recordings", "Pick a day and watch it", |ui| ui.button("Open").clicked()) {
                    self.page = Page::Recordings;
                }
                if row(ui, "Family", "Share the cameras with people at home", |ui| ui.button("Open ").clicked()) {
                    self.page = Page::Family;
                }
            });
        });
    }

    /// What the live view shows, and also the devices that are missing right now, so that nobody overlooks one.
    fn home_sources(&self) -> Vec<((u64, usize), String)> {
        let live = self.sources();
        let cameras = self.devs.iter().any(|d| !d.s.user.is_empty() && !d.recorder());
        self.devs.iter().filter(|d| !d.s.user.is_empty()).flat_map(|d| {
            if d.status == Status::Ready {
                return live.iter().filter(|s| s.0 .0 == d.id && s.2).map(|s| (s.0, s.1.clone())).collect::<Vec<_>>();
            }
            let n = d.s.titles.len().max(1);
            (0..n).filter(|i| self.data.shown.get(&format!("{}/{i}", d.key())).copied().unwrap_or(!(d.recorder() && cameras)))
                .map(|i| ((d.id, i), if n < 2 { d.title().to_string() } else { d.channel_name(i) })).collect()
        }).collect()
    }

    fn still_card(&mut self, ui: &mut Ui, s: (u64, usize), name: &str, w: f32) -> bool {
        let Some(d) = self.dev(s.0).cloned() else { return false };
        let pic = self.still(&d, s.1);
        let (area, r) = ui.allocate_exact_size(egui::vec2(w, w * 9.0 / 16.0 + 46.0), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Watch {name}")));
        let near = ui.ctx().animate_bool_responsive(r.id, r.hovered() || r.has_focus());
        let p = ui.painter_at(area.expand(2.0));
        p.rect(area, 14, card_fill(), egui::Stroke::new(1.0 + near, if near > 0.0 { AMBER.gamma_multiply(near).blend(raised().gamma_multiply(1.0 - near)) } else { raised() }), egui::StrokeKind::Inside);
        let top = Rect::from_min_size(area.min + Vec2::splat(1.0 + near), Vec2::new(w - 2.0 - 2.0 * near, w * 9.0 / 16.0));
        let round = egui::CornerRadius { nw: 13, ne: 13, sw: 0, se: 0 };
        match &pic {
            Some((t, _)) => {
                egui::Image::new((t.id(), top.size())).uv(FULL).corner_radius(round).paint_at(ui, top);
            }
            None => {
                p.rect_filled(top, round, Color32::from_rgb(20, 22, 25));
                p.text(top.center(), Align2::CENTER_CENTER, if d.status == Status::Ready && !self.no_video && !self.stills.failed.contains(&s) { "Getting the first picture" } else { "No picture yet" }, FontId::proportional(13.0), ON_VIDEO);
            }
        }
        let y = area.bottom() - 23.0;
        p.circle_filled(egui::pos2(area.left() + 18.0, y), 4.5, if d.status == Status::Ready { good() } else { dim() });
        let lost = self.searched && matches!(d.status, Status::Offline | Status::Trouble(_)) && self.away().is_none();
        let age = if lost { "Not answering".into() } else { pic.map(|x| since(x.1)).unwrap_or_default() };
        let right = p.text(egui::pos2(area.right() - 14.0, y), Align2::RIGHT_CENTER, age, FontId::proportional(12.5), if lost { bad() } else { dim() });
        let clip = Rect::from_min_max(egui::pos2(area.left(), y - 14.0), egui::pos2(right.left() - 8.0, y + 14.0));
        ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).text(egui::pos2(area.left() + 32.0, y), Align2::LEFT_CENTER, name, FontId::proportional(15.0), ink());
        r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    // ---- the app's own settings -----------------------------------------
    pub fn about_page(&mut self, ui: &mut Ui) {
        title(ui, "Settings");
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(760.0);
            group(ui, "You", |ui| {
                row(ui, "Your name", "Only used to say hello. It stays on this PC.", |ui| {
                    if ui.add(field(egui::TextEdit::singleline(&mut self.data.me).char_limit(30).hint_text("Name").desired_width(220.0))).lost_focus() {
                        self.save();
                    }
                });
            });
            group(ui, "Appearance", |ui| {
                row(ui, "Light or dark", "", |ui| {
                    for (i, t) in [(2, "Dark"), (1, "Light"), (0, "Automatic")] {
                        if chip(ui, t, self.data.look == i) {
                            self.data.look = i;
                            set_look(ui.ctx(), i);
                            self.save();
                        }
                    }
                });
            });
            group(ui, "Photos and videos", |ui| {
                let folder = self.data.folder();
                row(ui, "Folder", &folder.display().to_string(), |ui| {
                    if ui.button("Use another").clicked() {
                        self.pick_folder();
                    }
                    if ui.button("Open").clicked() {
                        let _ = std::fs::create_dir_all(&folder);
                        open_outside(&folder.to_string_lossy());
                    }
                });
            });
            group(ui, "Help", |ui| {
                if row(ui, "FAQs", "Passwords, family, watching from outside, and which cameras work", |ui| ui.button("Read").clicked()) {
                    self.page = Page::Help;
                }
                if row(ui, "Problem report", "Copies what went wrong lately, to paste into a message. It holds no passwords, but it can show camera addresses and folder names. Read it before you post it.", |ui| ui.button("Copy").clicked()) {
                    let t = std::fs::read_to_string(store::dir().join("log.txt")).unwrap_or_default();
                    let cut = t.len().saturating_sub(20_000);
                    ui.ctx().copy_text(t[(cut..t.len()).find(|i| t.is_char_boundary(*i)).unwrap_or(0)..].into());
                    self.note("Copied. You can paste it now.", false);
                }
            });
            group(ui, "About", |ui| {
                if row(ui, "Source code", "Free for everyone. Ideas and fixes are welcome.", |ui| ui.button("Open ").clicked()) {
                    open_outside(SOURCE);
                }
                if row(ui, "Credits", "The open-source work inside this app", |ui| ui.button("Read ").clicked()) {
                    self.page = Page::Credits;
                }
                if row(ui, concat!("Version ", env!("CARGO_PKG_VERSION")), "The app does not look for new versions by itself.", |ui| ui.button("Look for a new version").clicked()) {
                    open_outside(&format!("{SOURCE}/releases/latest"));
                }
            });
            if !self.devs.is_empty() {
                group(ui, "Account", |ui| {
                    if row(ui, "Sign out on this PC", "Removes your cameras and their passwords from this PC. Nothing changes on the cameras.", |ui| ui.button(RichText::new("Sign out").color(bad())).clicked()) {
                        self.ask("Sign out?", "This removes your cameras and their passwords from this PC. Nothing changes on the cameras or the recorder. Photos and videos that you saved stay on this PC.", "Sign out", App::sign_out);
                    }
                });
            }
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                let mut t = egui::text::LayoutJob::default();
                for (s, c) in [("Made with ", dim()), ("♥", Color32::from_rgb(229, 72, 77)), (" in India", dim())] {
                    t.append(s, 0.0, egui::TextFormat { font_id: FontId::proportional(14.0), color: c, ..Default::default() });
                }
                ui.label(t);
            });
            ui.add_space(16.0);
        });
    }

    fn back(&mut self, ui: &mut Ui, head: &str) {
        ui.horizontal(|ui| {
            if ui.button("Back").clicked() || (self.dialog.is_none() && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                self.page = Page::About;
            }
            title(ui, head);
        });
        ui.add_space(6.0);
    }

    pub fn help_page(&mut self, ui: &mut Ui) {
        self.back(ui, "FAQs");
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(760.0);
            for (head, list) in camcore::help("w") {
                group(ui, head, |ui| for (q, a) in list {
                    egui::CollapsingHeader::new(RichText::new(q).size(15.5).color(ink())).id_salt(q).show(ui, |ui| ui.add(egui::Label::new(RichText::new(a).color(soft())).wrap()));
                });
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(muted("Something else?"));
                if ui.button("Ask on the project page").clicked() {
                    open_outside(&format!("{SOURCE}/discussions"));
                }
            });
            ui.add_space(16.0);
        });
    }

    pub fn credits_page(&mut self, ui: &mut Ui) {
        self.back(ui, "Credits");
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| ui.add(egui::Label::new(RichText::new(include_str!("../../CREDITS.txt")).color(soft())).wrap()));
    }

    pub fn pick_folder(&mut self) {
        let start = self.data.folder();
        self.bg(move || rfd::FileDialog::new().set_directory(start).pick_folder(), |a, f| if f.is_some() {
            a.data.folder = f;
            a.save();
        });
    }

    /// Save the picture that is on the screen right now.
    pub fn save_shown(&mut self, t: &Tile, name: &str) {
        let (Some(img), dir) = (t.last(), self.data.folder()) else { return };
        let file = dir.join(crate::live::file_name(name, "jpg"));
        let _ = std::fs::create_dir_all(dir);
        let (tx, ctx) = self.sender();
        save_picture(img, file.clone(), false, move |ok| {
            let _ = tx.send(Box::new(move |a: &mut App| if ok { a.note(format!("Photo saved: {}", short(&file)), false) } else { a.note("The photo was not saved. Is the disk full?", true) }));
            ctx.request_repaint();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_very_wide_picture_gets_smaller() {
        let f = std::env::temp_dir().join(format!("cctv-wide-{}.png", std::process::id()));
        image::RgbImage::new(20_000, 64).save(&f).unwrap();
        let size = super::load(&f).unwrap().size;
        std::fs::remove_file(&f).unwrap();
        assert!(size[0] == 1280 && size[1] >= 1, "{size:?}");
    }

    #[test]
    fn says_how_old_a_picture_is() {
        let ago = |s| since(SystemTime::now() - std::time::Duration::from_secs(s));
        assert_eq!([ago(5), ago(130), ago(7300), ago(90_000), ago(900_000)], ["just now", "2 min ago", "2 h ago", "yesterday", "10 days ago"]);
    }

    #[test]
    fn pictures_are_saved_and_read_back() {
        let file = std::env::temp_dir().join(format!("cctv-still-{}.jpg", std::process::id()));
        let (tx, rx) = std::sync::mpsc::channel();
        save_picture(Arc::new(ColorImage::new([1280, 720], Color32::from_rgb(200, 40, 40))), file.clone(), true, move |ok| tx.send(ok).unwrap());
        assert!(rx.recv().unwrap());
        let i = load(&file).unwrap();
        assert_eq!(i.size, [640, 360]);
        assert!(i.pixels[1000].r() > 180 && i.pixels[1000].g() < 70);
        std::fs::remove_file(file).unwrap();
    }
}
