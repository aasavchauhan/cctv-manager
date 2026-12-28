//! Colours, light and dark, and small shared pieces of the screen. The phone app uses the same colours.
use eframe::egui::{self, Color32, Context, FontData, FontDefinitions, FontFamily, RichText, Stroke, TextStyle, Theme, ThemePreference, Ui};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

pub const AMBER: Color32 = Color32::from_rgb(245, 184, 61);
/// Text on top of amber.
pub const ON_AMBER: Color32 = Color32::from_rgb(34, 23, 0);
/// Text on top of video, which is dark in both looks.
pub const ON_VIDEO: Color32 = Color32::from_rgb(200, 205, 211);

static LIGHT: AtomicBool = AtomicBool::new(false);

const fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}
fn pick(dark: u32, light: u32) -> Color32 {
    rgb(if LIGHT.load(Relaxed) { light } else { dark })
}
pub fn back() -> Color32 { pick(0x0f1113, 0xf5f4f1) }
pub fn nav() -> Color32 { pick(0x0b0c0e, 0xecebe6) }
pub fn card_fill() -> Color32 { pick(0x191c20, 0xffffff) }
pub fn raised() -> Color32 { pick(0x24282d, 0xe6e4de) }
pub fn line() -> Color32 { pick(0x30353b, 0xd5d2ca) }
pub fn ink() -> Color32 { pick(0xedeff1, 0x1a1c1f) }
pub fn soft() -> Color32 { pick(0xbec4cb, 0x454b53) }
pub fn dim() -> Color32 { pick(0xa3abb4, 0x596069) }
/// For text and thin lines. Fills use AMBER.
pub fn accent() -> Color32 { pick(0xf5b83d, 0x8f5a00) }
pub fn good() -> Color32 { pick(0x63cf93, 0x1b7a47) }
pub fn warn() -> Color32 { accent() }
pub fn bad() -> Color32 { pick(0xff8077, 0xb3261e) }

/// 0 follows Windows, 1 is light, 2 is dark.
pub fn set_look(ctx: &Context, look: u8) {
    ctx.set_theme(match look { 1 => ThemePreference::Light, 2 => ThemePreference::Dark, _ => ThemePreference::System });
}

/// Call at the start of every frame.
pub fn follow(ctx: &Context) {
    LIGHT.store(ctx.theme() == Theme::Light, Relaxed);
}

pub fn style(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let path = std::path::Path::new(&std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts").join("segoeui.ttf");
    if let Ok(b) = std::fs::read(path) {
        f.font_data.insert("ui".into(), Arc::new(FontData::from_owned(b)));
        f.families.entry(FontFamily::Proportional).or_default().insert(0, "ui".into());
    }
    ctx.set_fonts(f);
    for theme in [Theme::Dark, Theme::Light] {
        LIGHT.store(theme == Theme::Light, Relaxed);
        ctx.style_mut_of(theme, |s| {
            for (t, size) in [(TextStyle::Body, 14.5), (TextStyle::Button, 14.5), (TextStyle::Small, 12.5), (TextStyle::Heading, 20.0)] {
                s.text_styles.insert(t, egui::FontId::proportional(size));
            }
            s.spacing.button_padding = egui::vec2(13.0, 7.0);
            s.spacing.item_spacing = egui::vec2(8.0, 7.0);
            s.spacing.interact_size.y = 32.0;
            s.spacing.slider_width = 230.0;
            s.animation_time = 0.16;
            let v = &mut s.visuals;
            v.panel_fill = back();
            v.window_fill = card_fill();
            v.window_stroke = Stroke::new(1.0_f32, line());
            v.window_corner_radius = 14.into();
            v.menu_corner_radius = 10.into();
            v.extreme_bg_color = pick(0x0b0c0e, 0xf1efea);
            v.override_text_color = None;
            v.selection.bg_fill = AMBER;
            v.selection.stroke = Stroke::new(1.0_f32, ON_AMBER);
            v.slider_trailing_fill = true;
            for (w, fill, edge, text) in [
                (&mut v.widgets.noninteractive, card_fill(), line(), ink()),
                (&mut v.widgets.inactive, raised(), pick(0x363c43, 0xd0cdc5), ink()),
                (&mut v.widgets.hovered, pick(0x30353b, 0xdcd9d1), pick(0x5b636c, 0xa9a59b), pick(0xffffff, 0x000000)),
                (&mut v.widgets.active, pick(0x4a3812, 0xf7dfa8), AMBER, pick(0xffffff, 0x000000)),
                (&mut v.widgets.open, pick(0x2a2f34, 0xe0ddd6), line(), ink()),
            ] {
                (w.bg_fill, w.weak_bg_fill, w.bg_stroke, w.fg_stroke) = (fill, fill, Stroke::new(1.0_f32, edge), Stroke::new(1.0_f32, text));
                (w.corner_radius, w.expansion) = (10.into(), 0.0);
            }
        });
    }
    follow(ctx);
}

pub fn muted(s: impl Into<String>) -> RichText {
    RichText::new(s).color(dim()).size(13.0)
}

pub fn title(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).size(25.0).strong());
}

pub fn primary(s: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(s).color(ON_AMBER).strong()).fill(AMBER).stroke(Stroke::NONE)
}

pub fn chip(ui: &mut Ui, text: &str, on: bool) -> bool {
    let b = egui::Button::new(RichText::new(text).color(if on { ON_AMBER } else { ink() })).corner_radius(16);
    ui.add(if on { b.fill(AMBER).stroke(Stroke::NONE) } else { b.fill(card_fill()) }).clicked()
}

pub fn card<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().fill(card_fill()).stroke(Stroke::new(1.0_f32, raised())).corner_radius(14).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        f(ui)
    }).inner
}

pub fn banner(ui: &mut Ui, text: &str) {
    egui::Frame::new().fill(pick(0x3a2e12, 0xfdeec9)).corner_radius(12).inner_margin(egui::Margin::symmetric(14, 11)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).color(pick(0xfae2aa, 0x4d3200)));
    });
    ui.add_space(8.0);
}

/// Nothing here yet, and what to do about it. True when the button is pressed.
pub fn empty(ui: &mut Ui, head: &str, text: &str, button: &str) -> bool {
    ui.add_space(70.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(head).size(19.0).strong());
        ui.add_space(2.0);
        ui.label(muted(text));
        ui.add_space(12.0);
        !button.is_empty() && ui.add(primary(button).min_size(egui::vec2(180.0, 40.0))).clicked()
    }).inner
}
