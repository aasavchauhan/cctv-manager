//! Old recordings: pick a camera and a day, then drag the ruler to a time.
use crate::app::{App, Dev, Page, Status};
use crate::live::{local_now, Tile, FULL};
use crate::onvif::{date, days};
use crate::settings::Load;
use crate::theme::*;
use crate::video::{Sound, State};
use camcore::recordings;
use eframe::egui::{self, Align, Align2, Color32, FontId, Key, Layout, Rect, RichText, Sense, Stroke, Ui, Vec2};
use std::sync::atomic::Ordering::Relaxed;

const DAY: f32 = 86_400.0;

/// Saved video, in seconds since midnight.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    a: f32,
    b: f32,
    motion: bool,
}

pub struct Old {
    src: Option<(u64, usize)>,
    /// Days before today.
    back: i64,
    pub list: Load<Vec<Piece>>,
    turn: u64,
    at: f32,
    from: f32,
    tile: Option<Tile>,
    loud: bool,
    sound: Option<Sound>,
    /// Width of one hour on the ruler.
    hour: f32,
    moving: bool,
}

impl Default for Old {
    fn default() -> Self {
        Old { src: None, back: 0, list: Load::Idle, turn: 0, at: 43_200.0, from: 0.0, tile: None, loud: false, sound: None, hour: 110.0, moving: false }
    }
}

impl Old {
    pub fn pause(&mut self) {
        (self.tile, self.sound) = (None, None);
    }
    /// Ask again at the next visit, because new video was saved meanwhile.
    pub fn leave(&mut self) {
        self.pause();
        if self.back == 0 || matches!(self.list, Load::Failed(_)) {
            self.list = Load::Idle;
        }
    }
    fn choose(&mut self, src: (u64, usize), back: i64) {
        *self = Old { src: Some(src), back, turn: self.turn + 1, loud: self.loud, hour: self.hour, ..Default::default() };
    }
    #[cfg(feature = "selftest")]
    pub fn playing(&self) -> bool {
        self.tile.as_ref().is_some_and(|t| t.has_picture())
    }
}

/// Today is 0, yesterday is 1.
pub fn day(back: i64) -> String {
    let (y, m, d, ..) = local_now();
    let (y, m, d, ..) = date((days(y as i64, m as i64, d as i64) - back) * 86_400);
    format!("{y}-{m:02}-{d:02}")
}

pub fn day_name(back: i64) -> String {
    if back < 2 {
        return ["Today", "Yesterday"][back.max(0) as usize].into();
    }
    let (y, m, d, ..) = local_now();
    let n = days(y as i64, m as i64, d as i64) - back;
    let (_, m, d, ..) = date(n * 86_400);
    // 1 January 1970 was a Thursday.
    format!("{} {d} {}", ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][n.rem_euclid(7) as usize], MONTHS[m as usize - 1])
}

pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn clock(s: f32) -> String {
    let s = s.clamp(0.0, DAY - 1.0) as u32;
    format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}

fn length(s: f32) -> String {
    if s < 90.0 { format!("{} seconds", s as u32) } else { format!("{} minutes", (s / 60.0).round() as u32) }
}

/// Where in this day a moment is. Video that began yesterday starts at 0.
fn second(t: &str, today: &str) -> f32 {
    if !t.starts_with(today) {
        return if t < today { 0.0 } else { DAY };
    }
    let n = |r: std::ops::Range<usize>| t.get(r).and_then(|x| x.parse::<f32>().ok()).unwrap_or(0.0);
    n(11..13) * 3600.0 + n(14..16) * 60.0 + n(17..19)
}

/// In a gap, go to the next saved video. After the last one, show its end.
fn landing(list: &[Piece], s: f32) -> Option<f32> {
    let p = list.iter().find(|p| p.b > s + 1.0).or(list.last())?;
    Some(if p.b <= s + 1.0 { (p.b - 30.0).max(p.a) } else { s.max(p.a) })
}

impl App {
    fn old_dev(&self) -> Option<(&Dev, usize)> {
        let (id, ch) = self.old.src?;
        Some((self.dev(id)?, ch))
    }

    pub fn old_play(&mut self, s: f32) {
        let Load::Ready(list) = &self.old.list else { return };
        let Some(t) = landing(list, s) else { return };
        let from = format!("{} {}", day(self.old.back), clock(t));
        let Some((d, ch)) = self.old_dev() else { return };
        let (tile, src) = (Tile::old(d, ch, &from, &self.ctx), d.source(ch, true, Some(from)));
        let loud = self.old.loud;
        (self.old.tile, self.old.at, self.old.from) = (tile, t, t);
        self.old.sound = src.filter(|_| loud).map(|s| Sound::start(s, self.ctx.clone()));
    }

    fn old_load(&mut self) {
        let Some((d, ch)) = self.old_dev() else { return };
        let (Some(cam), number, today, turn) = (d.cam.clone(), d.number(ch), day(self.old.back), self.old.turn) else { return };
        self.old.list = Load::Busy;
        let t = today.clone();
        self.bg(move || recordings::day(&cam, number, &t), move |a, r| {
            if a.old.turn != turn {
                return;
            }
            a.old.list = match r {
                Ok(l) => {
                    let mut l: Vec<_> = l.iter().map(|p| Piece { a: second(&p.start, &today), b: second(&p.end, &today), motion: p.motion }).collect();
                    l.sort_by(|x, y| x.a.total_cmp(&y.a));
                    a.old.at = l.last().map(|p| (p.b - 60.0).max(p.a)).unwrap_or(43_200.0);
                    Load::Ready(l)
                }
                Err(e) => Load::Failed(e.to_string()),
            };
        });
    }

    pub fn old_page(&mut self, ui: &mut Ui) {
        title(ui, "Recordings");
        ui.add_space(4.0);
        let all: Vec<((u64, usize), String)> = self.devs.iter().filter(|d| d.recorder() && d.status == Status::Ready)
            .flat_map(|d| (0..d.channels.len()).filter(|i| !d.channels[*i].streams.is_empty()).map(|i| ((d.id, i), d.channel_title(i))).collect::<Vec<_>>()).collect();
        if all.is_empty() {
            let away = self.away();
            let wait = self.searching || self.devs.iter().any(|d| d.status == Status::SigningIn);
            let (h, t) = match &away { Some(t) => ("Your recorder is out of reach", t.as_str()), None if wait => ("Looking for your recorder", "This takes a few seconds."),
                None if self.silent() => ("Your recorder is not answering", "Check its power and its cable. The app keeps trying by itself."), None => ("Add your recorder", "The recorder box keeps the old video of all cameras. Sign in to it once, and pick any day and time here.") };
            let b = if wait || away.is_some() { "" } else if self.silent() { "Try again" } else { "Find my recorder" };
            if empty(ui, h, t, b) {
                if b == "Try again" { self.retry(true) } else { self.page = Page::Devices }
            }
            return;
        }
        if self.old.src.is_none_or(|s| !all.iter().any(|x| x.0 == s)) {
            self.old.choose(all[0].0, 0);
        }
        if let Load::Idle = self.old.list {
            self.old_load();
        }
        let (src, back) = (self.old.src.unwrap(), self.old.back);
        let mut go = None;
        ui.horizontal_wrapped(|ui| for (s, name) in &all {
            if chip(ui, name, *s == src) && *s != src {
                go = Some((*s, back));
            }
        });
        // The wheel moves this row, too: sixty days are wider than any window.
        ui.scope(|ui| {
            ui.style_mut().always_scroll_the_only_direction = true;
            egui::ScrollArea::horizontal().id_salt("days").show(ui, |ui| {
                ui.horizontal(|ui| for b in 0..=60 {
                    if chip(ui, &day_name(b), b == back) && b != back {
                        go = Some((src, b));
                    }
                });
                ui.add_space(8.0); // for the scroll bar
            });
        });
        if let Some((s, b)) = go {
            self.old.choose(s, b);
            return ui.ctx().request_repaint();
        }
        ui.add_space(4.0);
        let list = if let Load::Ready(l) = &self.old.list { l.clone() } else { vec![] };
        let motion: Vec<Piece> = list.iter().filter(|p| p.motion).rev().cloned().collect();
        let side = if motion.is_empty() || ui.available_width() < 760.0 { 0.0 } else { 230.0 };
        let mut to = None;
        ui.horizontal_top(|ui| {
            let (w, h) = (ui.available_width() - side - if side > 0.0 { 12.0 } else { 0.0 }, ui.available_height());
            ui.allocate_ui_with_layout(Vec2::new(w, h), Layout::top_down(Align::Min), |ui| to = self.old_stage(ui, &list, h - 150.0));
            if side > 0.0 {
                ui.vertical(|ui| {
                    ui.label(muted("Movement"));
                    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for p in &motion {
                        let b = egui::Button::new(format!("{}   {}", &clock(p.a)[..5], length(p.b - p.a))).fill(card_fill()).min_size(Vec2::new(side - 14.0, 34.0));
                        if ui.add(b).clicked() {
                            to = Some(p.a);
                        }
                    });
                });
            }
        });
        if ui.ctx().memory(|m| m.focused().is_none()) && self.dialog.is_none() && !list.is_empty() {
            let at = self.old.at;
            ui.input(|i| {
                if i.key_pressed(Key::ArrowLeft) { to = Some((at - 30.0).max(0.0)); }
                if i.key_pressed(Key::ArrowRight) { to = Some(at + 30.0); }
            });
            if ui.input(|i| i.key_pressed(Key::Space)) {
                if self.old.tile.is_some() { self.old.pause() } else { to = Some(at) }
            }
        }
        if let Some(s) = to {
            self.old_play(s);
        }
    }

    /// The picture, the ruler and the buttons. Returns where to play from, if that changed.
    fn old_stage(&mut self, ui: &mut Ui, list: &[Piece], h: f32) -> Option<f32> {
        let mut to = None;
        let (area, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h.max(160.0)), Sense::click());
        let (mut refused, mut again) = (None, false);
        let mut on = false;
        if let Some(t) = &mut self.old.tile {
            let st = t.refresh(&self.ctx);
            on = st == State::Playing;
            if on && !self.old.moving {
                self.old.at = (self.old.from + t.played()).min(DAY - 1.0);
                self.ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
            if let State::Refused(why) = st {
                refused = Some(why);
            }
            t.draw(ui, area, FULL, &st);
        } else {
            ui.painter().rect_filled(area, 12, Color32::from_rgb(6, 7, 9));
            let text = match &self.old.list {
                Load::Failed(e) => e.as_str(),
                Load::Ready(l) if l.is_empty() => "Nothing was saved on this day",
                Load::Ready(_) => "",
                _ => {
                    ui.put(Rect::from_center_size(area.center(), Vec2::splat(30.0)), egui::Spinner::new().size(28.0).color(AMBER));
                    ""
                }
            };
            if !text.is_empty() {
                ui.painter().text(area.center(), Align2::CENTER_CENTER, text, FontId::proportional(15.0), ON_VIDEO);
            }
            if let Load::Failed(_) = self.old.list {
                again = ui.put(Rect::from_center_size(area.center() + Vec2::new(0.0, 40.0), Vec2::new(110.0, 32.0)), egui::Button::new("Try again")).clicked();
            }
            if !list.is_empty() {
                let near = ui.ctx().animate_bool_responsive(r.id, r.hovered());
                ui.painter().circle_filled(area.center(), 32.0 + 3.0 * near, AMBER);
                let c = area.center() + Vec2::new(3.0, 0.0);
                ui.painter().add(egui::Shape::convex_polygon(vec![c + Vec2::new(-9.0, -13.0), c + Vec2::new(13.0, 0.0), c + Vec2::new(-9.0, 13.0)], ON_AMBER, Stroke::NONE));
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    to = Some(self.old.at);
                }
            }
        }
        if again {
            self.old.list = Load::Idle;
        }
        if let (Some(why), Some((id, _))) = (refused, self.old.src) {
            self.refused(id, why);
        }
        ui.add_space(8.0);
        ui.vertical_centered(|ui| ui.label(RichText::new(clock(self.old.at)).size(20.0).strong()));
        to = to.or(self.ruler(ui, list));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let any = !list.is_empty();
            let at = self.old.at;
            if self.old.tile.is_some() {
                if ui.button("Stop").clicked() {
                    self.old.pause();
                }
            } else if ui.add_enabled(any, primary("Play")).clicked() {
                to = Some(at);
            }
            if ui.add_enabled(any, egui::Button::new("Back 30 s")).clicked() {
                to = Some((at - 30.0).max(0.0));
            }
            if ui.add_enabled(any, egui::Button::new("Forward 30 s")).clicked() {
                to = Some(at + 30.0);
            }
            if ui.add_enabled(on, egui::Button::new("Photo")).clicked() {
                if let Some(t) = self.old.tile.take() {
                    let name = self.old_dev().map(|(d, c)| d.channel_title(c)).unwrap_or_default();
                    self.save_shown(&t, &name);
                    self.old.tile = Some(t);
                }
            }
            if let (true, Some(s)) = (on, self.old.sound.take_if(|s| s.silent.load(Relaxed))) {
                self.old.loud = false;
                match s.why.get() {
                    Some(why) => self.note(format!("No sound. {why}"), true),
                    None => self.note("There is no sound in this recording.", false),
                }
            }
            if ui.button(if self.old.loud { "Turn sound off" } else { "Turn sound on" }).clicked() {
                self.old.loud = !self.old.loud;
                self.old.sound = None;
                // Start both again at the same moment, so that they fit together.
                if self.old.loud && self.old.tile.is_some() {
                    to = Some(at);
                }
            }
            if ui.available_width() > 300.0 {
                ui.label(muted("Drag the ruler, or scroll on it to see more or less.")).on_hover_text("Blue: saved video. Amber: movement.");
            }
        });
        to
    }

    /// The day as a ruler, with the needle in the middle.
    fn ruler(&mut self, ui: &mut Ui, list: &[Piece]) -> Option<f32> {
        let (area, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 62.0), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::slider(true, self.old.at as f64, "Time of day"));
        let o = &mut self.old;
        if let (true, wheel) = (r.contains_pointer(), ui.input(|i| i.smooth_scroll_delta.y)) {
            o.hour = (o.hour * (wheel * 0.004).exp()).clamp(24.0, 1500.0);
        }
        let per = o.hour / 3600.0;
        let mut to = None;
        if r.dragged() {
            o.moving = true;
            o.at = (o.at - r.drag_delta().x / per).clamp(0.0, DAY - 1.0);
        }
        if r.drag_stopped() {
            o.moving = false;
            to = Some(o.at);
        }
        if let (true, Some(p)) = (r.clicked(), r.interact_pointer_pos()) {
            to = Some((o.at + (p.x - area.center().x) / per).clamp(0.0, DAY - 1.0));
        }
        let (at, hour) = (o.at, o.hour);
        let x = |s: f32| area.center().x + (s - at) * per;
        let p = ui.painter_at(area);
        p.rect_filled(area, 12, card_fill());
        let bar = |a: f32, b: f32, c: Color32| {
            let (a, b) = (x(a).max(area.left()), x(b).min(area.right()));
            if b > a {
                p.rect_filled(Rect::from_min_max(egui::pos2(a, area.top() + 26.0), egui::pos2(b.max(a + 2.0), area.top() + 50.0)), 0, c);
            }
        };
        bar(0.0, DAY, raised());
        list.iter().filter(|q| !q.motion).for_each(|q| bar(q.a, q.b, Color32::from_rgb(108, 143, 170)));
        list.iter().filter(|q| q.motion).for_each(|q| bar(q.a, q.b, AMBER));
        let step = match hour { h if h > 900.0 => 300, h if h > 300.0 => 900, h if h > 150.0 => 1800, h if h > 60.0 => 3600, _ => 10_800 };
        for s in (0..=86_400).step_by(step) {
            let px = x(s as f32);
            if px > area.left() - 30.0 && px < area.right() + 30.0 {
                p.line_segment([egui::pos2(px, area.top() + 21.0), egui::pos2(px, area.top() + 26.0)], Stroke::new(1.0_f32, line()));
                p.text(egui::pos2(px, area.top() + 11.0), Align2::CENTER_CENTER, format!("{:02}:{:02}", s / 3600 % 24, s % 3600 / 60), FontId::proportional(11.5), dim());
            }
        }
        p.rect_filled(Rect::from_center_size(egui::pos2(area.center().x, area.top() + 38.0), Vec2::new(3.0, 36.0)), 2, ink());
        r.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_right_moment() {
        assert_eq!((second("2026-12-28 03:10:05", "2026-12-28"), second("2026-12-27 23:00:00", "2026-12-28"), second("2026-12-29 00:10:00", "2026-12-28")), (11_405.0, 0.0, DAY));
        let l = [Piece { a: 100.0, b: 200.0, motion: false }, Piece { a: 500.0, b: 600.0, motion: true }];
        assert_eq!([50.0, 150.0, 300.0, 550.0, 900.0].map(|s| landing(&l, s).unwrap()), [100.0, 150.0, 500.0, 550.0, 570.0]);
        assert_eq!(landing(&[], 5.0), None);
        assert_eq!((clock(3661.0), clock(99_999.0)), ("01:01:01".to_string(), "23:59:59".to_string()));
        assert_eq!((day_name(0), day(0).len()), ("Today".to_string(), 10));
        assert!(day(1) < day(0) && MONTHS.iter().any(|m| day_name(40).ends_with(m)));
    }
}
