//! Live view: all cameras in a grid, or one camera in full quality with zoom.
use crate::app::{App, Dev, Page, Status};
use crate::home::{save_picture, still_file, write_picture};
use crate::theme::*;
use crate::onvif::Stream;
use camcore::net::Fail;
use crate::video::{fit, photo, Player, Recorder, Sound, State};
use eframe::egui::{self, Align, Color32, ColorImage, Context, FontId, Layout, Pos2, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, Vec2};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

type Source = (u64, usize);

/// Small streams are often squeezed, such as 704 x 576 for a wide scene. The biggest stream has the true shape.
fn true_width(s: &Stream, biggest: &Stream) -> u32 {
    if biggest.h == 0 { s.w } else { (s.h as u64 * biggest.w as u64 / biggest.h as u64) as u32 }
}

/// One playing picture.
pub struct Tile {
    player: Player,
    tex: Option<TextureHandle>,
    /// Another tile's picture, shown until this one has its own.
    stand_in: Option<TextureHandle>,
    last: Option<Arc<ColorImage>>,
    /// Where Home finds the last picture, and when it was saved.
    keep: Option<(PathBuf, Option<Instant>)>,
    /// When the first picture came, for a soft start, and when the newest was drawn.
    since: Option<Instant>,
    drawn: Instant,
}

impl Tile {
    fn make(d: &Dev, ch: usize, big: bool, from: Option<String>, ctx: &Context) -> Option<Tile> {
        let streams = &d.channels.get(ch)?.streams;
        let s = if big { streams.first()? } else { streams.last()? };
        let size = fit(true_width(s, streams.first()?), s.h, if big { (2560, 1440) } else { (960, 720) });
        Some(Tile { player: Player::start(d.source(ch, big, from)?, size, ctx.clone()), tex: None, stand_in: None, last: None, keep: None, since: None, drawn: Instant::now() })
    }

    pub fn start(d: &Dev, ch: usize, big: bool, ctx: &Context) -> Option<Tile> {
        let t = Self::make(d, ch, big, None, ctx)?;
        Some(Tile { keep: Some((still_file(d, ch), None)), ..t })
    }

    /// Old video from a moment like "2026-12-28 10:15:30".
    pub fn old(d: &Dev, ch: usize, from: &str, ctx: &Context) -> Option<Tile> {
        Self::make(d, ch, true, Some(from.into()), ctx)
    }

    pub fn refresh(&mut self, ctx: &Context) -> State {
        if let Some(img) = self.player.take() {
            let img = Arc::new(img);
            match &mut self.tex {
                Some(t) => t.set(img.clone(), TextureOptions::LINEAR),
                None => {
                    self.tex = Some(ctx.load_texture("video", img.clone(), TextureOptions::LINEAR));
                    // A still picture of the same view was there already, so there is nothing to fade in.
                    self.since = (self.stand_in.is_none() && !still()).then(Instant::now);
                }
            }
            self.drawn = Instant::now();
            if let Some((file, at)) = self.keep.as_mut().filter(|k| k.1.is_none_or(|t| t.elapsed().as_secs() >= 20)) {
                *at = Some(Instant::now());
                save_picture(img.clone(), file.clone(), true, |_| {});
            }
            (self.stand_in, self.last) = (None, Some(img));
        }
        self.player.state()
    }

    pub fn last(&self) -> Option<Arc<ColorImage>> {
        self.last.clone()
    }

    pub fn played(&self) -> f32 {
        self.player.played()
    }

    #[cfg(feature = "selftest")]
    pub fn has_picture(&self) -> bool {
        self.tex.is_some()
    }

    /// Draw inside `area` and return the part the picture really covers.
    pub fn draw(&self, ui: &Ui, area: Rect, uv: Rect, state: &State) -> Rect {
        let p = ui.painter().with_clip_rect(area);
        p.rect_filled(area, 8, Color32::from_rgb(6, 7, 9));
        let mut inner = area;
        if let Some(t) = self.tex.as_ref().or(self.stand_in.as_ref()) {
            let s = t.size_vec2();
            inner = Rect::from_center_size(area.center(), s * (area.width() / s.x).min(area.height() / s.y));
            // Fades in, so that a wall of cameras does not flicker.
            let seen = self.since.map_or(1.0, |t| (t.elapsed().as_secs_f32() / 0.24).min(1.0));
            if seen < 1.0 {
                ui.ctx().request_repaint();
            }
            egui::Image::new((t.id(), inner.size())).uv(uv).corner_radius(8).tint(Color32::from_white_alpha((seen * 255.0) as u8)).paint_at(ui, inner);
        }
        let msg = match state {
            State::Connecting => "Connecting...",
            State::Waiting(m) => m,
            State::Refused("changed") => "This does not look like the same device any more. Look into it on the Cameras page.",
            State::Refused(_) => "The password was not accepted. Sign in again on the Cameras page.",
            State::Ended => "The end of this day's video",
            State::Failed(m) => m,
            State::Playing => "",
        };
        if !msg.is_empty() {
            if self.tex.is_some() || self.stand_in.is_some() {
                p.rect_filled(area, 4, Color32::from_black_alpha(140));
            }
            let g = p.layout(msg.into(), FontId::proportional(14.0), ON_VIDEO, area.width() - 30.0);
            p.galley(area.center() - g.size() / 2.0, g, ON_VIDEO);
        }
        inner
    }
}

#[derive(Default)]
pub struct Live {
    tiles: HashMap<Source, Tile>,
    big: Option<(Source, Tile)>,
    selected: Option<Source>,
    recs: BTreeMap<Source, (String, Recorder)>,
    zoom: f32,
    center: Pos2,
    sound: Option<(Source, Sound)>,
    /// The big picture from before the window was minimised.
    before: Option<Source>,
}

impl Live {
    pub fn pause(&mut self) {
        self.tiles.clear();
        (self.big, self.sound) = (None, None);
    }

    pub fn sleep(&mut self) {
        self.before = self.big.as_ref().map(|b| b.0);
        self.pause();
    }

    pub fn woken(&mut self) -> Option<Source> {
        self.before.take()
    }

    pub fn loud(&self) -> bool {
        self.sound.is_some()
    }

    /// Something of this device is playing or being recorded.
    pub fn uses(&self, id: u64) -> bool {
        self.tiles.keys().chain(self.recs.keys()).chain(self.big.as_ref().map(|b| &b.0)).any(|k| k.0 == id)
    }

    pub fn forget(&mut self, id: u64) {
        self.drop_device(id);
        self.recs.retain(|k, _| k.0 != id);
    }

    pub fn watch(&mut self, d: &Dev) {
        self.selected = Some((d.id, 0));
        self.big = None;
    }

    /// Stop recordings. True when there were any.
    pub fn close(&mut self) -> bool {
        self.pause();
        let any = !self.recs.is_empty();
        self.recs.clear();
        any
    }

    pub fn records(&self) -> bool {
        !self.recs.is_empty()
    }

    pub fn recording(&self) -> Vec<String> {
        self.recs.values().map(|(n, r)| { let s = r.since.elapsed().as_secs(); format!("{n}  {}:{:02}", s / 60, s % 60) }).collect()
    }

    /// Forget running video of one device, for example after its settings changed.
    pub fn drop_device(&mut self, id: u64) {
        self.tiles.retain(|k, _| k.0 != id);
        if self.big.as_ref().is_some_and(|b| b.0 .0 == id) {
            self.big = None;
        }
    }

    #[cfg(feature = "selftest")]
    pub fn playing(&self) -> (usize, bool, bool) {
        (self.tiles.values().filter(|t| t.has_picture()).count(), self.big.as_ref().is_some_and(|b| b.1.has_picture()), !self.recs.is_empty())
    }
}

pub fn file_name(name: &str, ext: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let (y, mo, d, h, mi, s) = local_now();
    let clean: String = clean.chars().take(60).collect();
    format!("{} {y}-{mo:02}-{d:02} {h:02}-{mi:02}-{s:02}.{ext}", clean.trim().trim_end_matches('.'))
}

pub fn short(f: &std::path::Path) -> String {
    f.file_name().unwrap_or_default().to_string_lossy().into()
}

pub fn local_now() -> (u16, u16, u16, u16, u16, u16) {
    let t = unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    (t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

impl App {
    pub fn sources(&self) -> Vec<(Source, String, bool)> {
        // The recorder usually shows the same cameras again, so its channels start hidden.
        let cameras = self.devs.iter().any(|d| d.status == Status::Ready && !d.recorder());
        self.devs.iter().filter(|d| d.status == Status::Ready).flat_map(|d| {
            (0..d.channels.len()).filter(|i| !d.channels[*i].streams.is_empty()).map(move |i| {
                let on = self.data.shown.get(&format!("{}/{i}", d.key())).copied().unwrap_or(!(d.recorder() && cameras));
                ((d.id, i), d.channel_title(i), on)
            })
        }).collect()
    }

    fn target(&self) -> Option<Source> {
        self.live.big.as_ref().map(|b| b.0).or(self.live.selected)
    }

    #[cfg(feature = "selftest")]
    pub fn close_big(&mut self) {
        self.live.big = None;
    }

    pub fn open_big(&mut self, s: Source) {
        let t = self.dev(s.0).and_then(|d| Tile::start(d, s.1, true, &self.ctx));
        if let Some(mut t) = t {
            // Show the small picture until the sharp one arrives.
            t.stand_in = self.live.tiles.get(&s).and_then(|x| x.tex.clone());
            self.live.big = Some((s, t));
            (self.live.selected, self.live.zoom, self.live.center) = (Some(s), 1.0, Pos2::new(0.5, 0.5));
        }
    }

    pub fn take_photo(&mut self, s: Source) {
        let Some((file, d)) = self.out_file(s, "jpg") else { return };
        let (Some(cam), Some(st)) = (d.cam, d.channels.get(s.1).and_then(|c| c.streams.first()).cloned()) else { return };
        self.note("Taking a photo...", false);
        // Some cameras give only a few videos at the same time, for example while one is being recorded. Then the picture on the screen is the photo.
        let shown = self.live.big.as_ref().filter(|b| b.0 == s && b.1.drawn.elapsed().as_secs() < 3).and_then(|b| b.1.last());
        self.bg(move || match photo(&cam, &st.profile, &file) {
            Err(e) if !matches!(e, Fail::Login(_) | Fail::Changed(_)) && shown.is_some_and(|i| write_picture(&i, &file, false)) => {
                crate::store::log(&format!("photo from the screen: {e}"));
                Ok(file)
            }
            r => r.map(|_| file),
        }, |a, r| match r {
            Ok(f) => a.note(format!("Photo saved: {}", short(&f)), false),
            Err(e) => {
                crate::store::log(&format!("photo failed: {e}"));
                a.note(format!("The photo was not saved. {e}"), true)
            }
        });
    }

    pub fn toggle_record(&mut self, s: Source) {
        if self.live.recs.remove(&s).is_some() {
            return;
        }
        let Some((file, d)) = self.out_file(s, "mkv") else { return };
        let (title, Some(cam), Some(st)) = (d.channel_title(s.1), d.cam.clone(), d.channels.get(s.1).and_then(|c| c.streams.first()).cloned()) else { return };
        let (tx, ctx) = self.sender();
        let (mine, name) = (file.clone(), title.clone());
        let rec = Recorder::start(cam, st.profile, file, move |r| {
            let _ = tx.send(Box::new(move |a: &mut App| {
                // Still in the list: nobody pressed Stop. A newer recording of the same camera stays.
                let alone = a.live.recs.get(&s).is_some_and(|x| x.1.file == mine);
                if alone {
                    a.live.recs.remove(&s);
                }
                match r {
                    Ok(f) if alone => a.note(format!("The recording of {name} stopped by itself. The part until now is saved: {}", short(&f)), true),
                    Ok(f) => a.note(format!("Recording saved: {}", short(&f)), false),
                    Err(e) => {
                        crate::store::log(&format!("recording failed: {e}"));
                        a.note(format!("Nothing was recorded. {e}"), true)
                    }
                }
            }));
            ctx.request_repaint();
        });
        self.live.recs.insert(s, (title, rec));
    }

    fn out_file(&mut self, s: Source, ext: &str) -> Option<(PathBuf, Dev)> {
        let d = self.dev(s.0)?.clone();
        let dir = self.data.folder();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.note(format!("The folder {} cannot be used: {e}", dir.display()), true);
            return None;
        }
        Some((dir.join(file_name(&d.channel_title(s.1), ext)), d))
    }

    /// Sound belongs to the big picture only.
    fn keep_sound(&mut self) {
        let big = self.live.big.as_ref().map(|b| b.0);
        if self.live.sound.as_ref().is_some_and(|s| Some(s.0) != big) {
            self.live.sound = None;
        }
        if let Some((_, s)) = self.live.sound.take_if(|s| s.1.silent.load(std::sync::atomic::Ordering::Relaxed)) {
            match s.why.get() {
                Some(why) => self.note(format!("No sound. {why}"), true),
                None => self.note("This camera has no sound.", false),
            }
        }
    }

    pub fn toggle_sound(&mut self) {
        if self.live.sound.take().is_some() {
            return;
        }
        let Some(s) = self.live.big.as_ref().map(|b| b.0) else { return };
        self.live.sound = self.dev(s.0).and_then(|d| d.source(s.1, true, None)).map(|x| (s, Sound::start(x, self.ctx.clone())));
    }

    pub fn live_page(&mut self, ui: &mut Ui) {
        self.keep_sound();
        let all = self.sources();
        let shown: Vec<_> = all.iter().filter(|s| s.2).cloned().collect();
        if self.target().is_some_and(|t| !all.iter().any(|s| s.0 == t)) {
            (self.live.selected, self.live.big) = (None, None);
        }
        if self.live.selected.is_none() {
            self.live.selected = shown.first().map(|s| s.0);
        }
        if !self.full {
            self.live_bar(ui, &all);
            ui.add_space(8.0);
        }
        if self.no_video && !self.full {
            banner(ui, crate::video::MISSING);
        }
        if self.full && self.full_since.elapsed().as_secs_f32() < 4.0 {
            // On top of the video, which is drawn later in this frame.
            egui::Area::new("leave".into()).anchor(egui::Align2::CENTER_TOP, [0.0, 24.0]).order(egui::Order::Foreground).interactable(false).show(&self.ctx, |ui| {
                ui.set_opacity((4.0 - self.full_since.elapsed().as_secs_f32()).clamp(0.0, 0.4) / 0.4);
                egui::Frame::new().fill(Color32::from_black_alpha(190)).corner_radius(8).inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| ui.add(egui::Label::new(RichText::new("Press Esc to leave full screen").color(Color32::WHITE)).extend()));
            });
            self.ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) && self.dialog.is_none() {
            if self.live.big.take().is_none() && self.full {
                self.set_full(false);
            }
        }
        if !self.live.recs.is_empty() {
            self.ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        if shown.is_empty() && self.live.big.is_none() {
            let away = self.away();
            let wait = self.searching || self.devs.iter().any(|d| d.status == Status::SigningIn);
            let (t, m, b) = if !all.is_empty() { ("All cameras are hidden", "Choose what to show with the Cameras button above.", "") }
                else if let Some(t) = &away { ("Your cameras are out of reach", t.as_str(), "") }
                else if wait { ("Connecting to your cameras", "This takes a few seconds.", "") }
                else if self.silent() { ("Your cameras are not answering", "Check their power and their cable. The app keeps trying by itself.", "Try again") }
                else { ("Nothing to watch yet", "Sign in to a camera first.", "Go to Cameras") };
            if empty(ui, t, m, b) {
                if b == "Try again" { self.retry(true) } else { self.page = Page::Devices }
            }
            return;
        }
        self.live.tiles.retain(|k, _| shown.iter().any(|s| s.0 == *k));
        for (s, _, _) in &shown {
            if !self.live.tiles.contains_key(s) {
                if let Some(t) = self.dev(s.0).and_then(|d| Tile::start(d, s.1, false, &self.ctx)) {
                    self.live.tiles.insert(*s, t);
                }
            }
        }
        let area = ui.available_rect_before_wrap();
        let mut refused = None;
        if let Some((s, mut t)) = self.live.big.take() {
            let st = t.refresh(&self.ctx);
            if let State::Refused(why) = st {
                refused = Some((s.0, why));
            }
            let r = ui.allocate_rect(area, Sense::click_and_drag());
            let title = all.iter().find(|x| x.0 == s).map(|x| x.1.clone()).unwrap_or_default();
            self.draw_big(ui, area, &r, &t, &st);
            tag(ui, area, &title, self.live.zoom, self.live.recs.contains_key(&s));
            if !r.double_clicked() {
                self.live.big = Some((s, t));
            }
            // Keep the small pictures fresh, so going back is instant. Nobody sees them now, so once a second is enough.
            let ctx = self.ctx.clone();
            self.live.tiles.values_mut().filter(|t| t.drawn.elapsed().as_secs() >= 1).for_each(|t| { t.refresh(&ctx); });
        } else {
            let mut open = None;
            for ((s, title, _), cell) in shown.iter().zip(grid(area, shown.len())) {
                let r = ui.allocate_rect(cell, Sense::click());
                let Some(t) = self.live.tiles.get_mut(s) else { continue };
                let st = t.refresh(&self.ctx);
                if let State::Refused(why) = st {
                    refused = Some((s.0, why));
                }
                t.draw(ui, cell, FULL, &st);
                tag(ui, cell, title, 1.0, self.live.recs.contains_key(s));
                if self.live.selected == Some(*s) && shown.len() > 1 {
                    ui.painter().rect_stroke(cell, 8, egui::Stroke::new(2.0_f32, AMBER), egui::StrokeKind::Inside);
                }
                if r.clicked() {
                    self.live.selected = Some(*s);
                }
                if r.double_clicked() {
                    open = Some(*s);
                }
            }
            if let Some(s) = open {
                self.open_big(s);
            }
        }
        if let Some((id, why)) = refused {
            self.refused(id, why);
        }
    }

    fn draw_big(&mut self, ui: &Ui, area: Rect, r: &egui::Response, t: &Tile, st: &State) {
        let l = &mut self.live;
        let half = 0.5 / l.zoom;
        l.center = l.center.clamp(Pos2::new(half, half), Pos2::new(1.0 - half, 1.0 - half));
        let uv = Rect::from_center_size(l.center, Vec2::splat(1.0 / l.zoom));
        let inner = t.draw(ui, area, uv, st);
        if r.dragged() {
            l.center -= r.drag_delta() / inner.size() / l.zoom;
        }
        if let (Some(m), wheel) = (r.hover_pos(), ui.input(|i| i.smooth_scroll_delta.y + (i.zoom_delta() - 1.0) * 200.0)) {
            if wheel != 0.0 {
                let f = (m - inner.min) / inner.size();
                let spot = uv.min + f * uv.size(); // stays under the mouse
                l.zoom = (l.zoom * (wheel * 0.004).exp()).clamp(1.0, 8.0);
                l.center = spot - (f - Vec2::splat(0.5)) / l.zoom;
                ui.ctx().request_repaint();
            }
        }
    }

    fn live_bar(&mut self, ui: &mut Ui, all: &[(Source, String, bool)]) {
        ui.horizontal(|ui| {
            title(ui, "Live view");
            ui.add_space(8.0);
            if self.live.big.is_some() {
                if ui.button("Show all").clicked() {
                    self.live.big = None;
                }
                if ui.button(if self.live.sound.is_some() { "Turn sound off" } else { "Turn sound on" }).clicked() {
                    self.toggle_sound();
                }
                if ui.available_width() > 720.0 {
                    ui.label(muted("Scroll to zoom, drag to move"));
                }
            } else if !all.is_empty() && ui.available_width() > 760.0 {
                ui.label(muted("Double-click a camera for full quality"));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Full screen").on_hover_text("F11. Press Esc to leave.").clicked() {
                    self.set_full(true);
                }
                ui.menu_button("Saved files", |ui| {
                    ui.label(muted(self.data.folder().display().to_string()));
                    if ui.button("Open the folder").clicked() {
                        let _ = std::fs::create_dir_all(self.data.folder());
                        crate::app::open_outside(&self.data.folder().to_string_lossy());
                        ui.close_menu();
                    }
                    if ui.button("Use another folder").clicked() {
                        self.pick_folder();
                        ui.close_menu();
                    }
                    ui.label(muted("A video does not play? See the FAQs in Settings."));
                });
                if all.len() > 1 {
                    ui.menu_button("Cameras", |ui| {
                        for (s, name, on) in all {
                            let mut v = *on;
                            if ui.checkbox(&mut v, name).changed() {
                                if let Some(k) = self.dev(s.0).map(|d| format!("{}/{}", d.key(), s.1)) {
                                    self.data.shown.insert(k, v);
                                    self.save();
                                }
                            }
                        }
                    });
                }
                if let Some(s) = self.target() {
                    let on = self.live.recs.contains_key(&s);
                    let b = if on { egui::Button::new(RichText::new("Stop recording").color(Color32::WHITE)) } else { egui::Button::new("Record") };
                    if ui.add(if on { b.fill(Color32::from_rgb(156, 44, 44)) } else { b }).on_hover_text("Saves the selected camera in full quality").clicked() {
                        self.toggle_record(s);
                    }
                    if ui.button("Photo").on_hover_text("Saves a full-quality photo of the selected camera").clicked() {
                        self.take_photo(s);
                    }
                }
            });
        });
    }
}

pub const FULL: Rect = Rect { min: Pos2::new(0.0, 0.0), max: Pos2::new(1.0, 1.0) };

fn tag(ui: &Ui, area: Rect, title: &str, zoom: f32, rec: bool) {
    let p = ui.painter().with_clip_rect(area);
    let t = if zoom > 1.01 { format!("{title}   {zoom:.1}x") } else { title.into() };
    let g = p.layout_no_wrap(t, FontId::proportional(13.0), Color32::WHITE);
    let r = Rect::from_min_size(area.left_bottom() - Vec2::new(0.0, 26.0), Vec2::new(g.size().x + 18.0, 26.0));
    p.rect_filled(r, egui::CornerRadius { nw: 0, ne: 8, sw: 8, se: 0 }, Color32::from_black_alpha(170));
    p.galley(r.min + Vec2::new(9.0, 13.0 - g.size().y / 2.0), g, Color32::WHITE);
    if rec {
        let r = Rect::from_min_size(area.right_top() + Vec2::new(-58.0, 8.0), Vec2::new(50.0, 22.0));
        p.rect_filled(r, 4, Color32::from_rgb(170, 40, 40));
        p.text(r.center(), egui::Align2::CENTER_CENTER, "REC", FontId::proportional(12.5), Color32::WHITE);
    }
}

/// Split the space so the pictures come out as big as possible.
pub fn grid(area: Rect, n: usize) -> Vec<Rect> {
    let gap = 6.0;
    let size = |cols: usize| {
        let rows = n.div_ceil(cols);
        let w = (area.width() - gap * (cols - 1) as f32) / cols as f32;
        let h = (area.height() - gap * (rows - 1) as f32) / rows as f32;
        (w.min(h * 16.0 / 9.0), w, h)
    };
    let Some(cols) = (1..=n).max_by(|a, b| size(*a).0.total_cmp(&size(*b).0)) else { return vec![] };
    let (_, w, h) = size(cols);
    let last = n % cols; // a last row that is not full goes to the middle
    let shift = |i: usize| if last > 0 && i >= n - last { (cols - last) as f32 * (w + gap) / 2.0 } else { 0.0 };
    (0..n).map(|i| Rect::from_min_size(area.min + Vec2::new((i % cols) as f32 * (w + gap) + shift(i), (i / cols) as f32 * (h + gap)), Vec2::new(w, h))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_fits_and_does_not_overlap() {
        let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 700.0));
        for n in 1..17 {
            let g = grid(area, n);
            assert_eq!(g.len(), n);
            for (i, a) in g.iter().enumerate() {
                assert!(area.expand(0.1).contains_rect(*a));
                assert!(g[i + 1..].iter().all(|b| !a.shrink(0.1).intersects(b.shrink(0.1))));
            }
        }
        assert_eq!(grid(area, 4)[3].min.x, 603.0);
    }

    #[test]
    fn squeezed_streams_get_their_shape_back() {
        let s = |w, h| Stream { w, h, ..Default::default() };
        assert_eq!(true_width(&s(704, 576), &s(1920, 1080)), 1024);
        assert_eq!(true_width(&s(640, 360), &s(1920, 1080)), 640);
        assert_eq!(true_width(&s(704, 576), &s(0, 0)), 704);
    }

    #[test]
    fn file_names_are_safe() {
        let f = file_name("Gate: 1/2?", "jpg");
        assert!(f.starts_with("Gate_ 1_2_ 20") && f.ends_with(".jpg"), "{f}");
    }
}
