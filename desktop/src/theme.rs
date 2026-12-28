//! Colours and small shared pieces of the screen.
use eframe::egui::{self, Color32, Context, FontData, FontDefinitions, FontFamily, RichText, Stroke, TextStyle, Ui};
use std::sync::Arc;

pub const BACK: Color32 = Color32::from_rgb(15, 17, 19);
pub const NAV: Color32 = Color32::from_rgb(11, 12, 14);
pub const CARD: Color32 = Color32::from_rgb(25, 28, 32);
pub const LINE: Color32 = Color32::from_rgb(48, 53, 59);
pub const TEXT: Color32 = Color32::from_rgb(237, 239, 241);
pub const SOFT: Color32 = Color32::from_rgb(190, 196, 203);
pub const DIM: Color32 = Color32::from_rgb(163, 171, 180);
pub const ACCENT: Color32 = Color32::from_rgb(245, 184, 61);
/// Text on top of the accent colour.
pub const ON_ACCENT: Color32 = Color32::from_rgb(34, 23, 0);
pub const GOOD: Color32 = Color32::from_rgb(99, 207, 147);
pub const WARN: Color32 = Color32::from_rgb(245, 184, 61);
pub const BAD: Color32 = Color32::from_rgb(255, 128, 119);

pub fn style(ctx: &Context) {
    let mut f = FontDefinitions::default();
    for (name, file, family) in [("ui", "segoeui.ttf", FontFamily::Proportional)] {
        let path = std::path::Path::new(&std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts").join(file);
        if let Ok(b) = std::fs::read(path) {
            f.font_data.insert(name.into(), Arc::new(FontData::from_owned(b)));
            f.families.entry(family).or_default().insert(0, name.into());
        }
    }
    ctx.set_fonts(f);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        for (t, size) in [(TextStyle::Body, 14.5), (TextStyle::Button, 14.5), (TextStyle::Small, 12.5), (TextStyle::Heading, 20.0)] {
            s.text_styles.insert(t, egui::FontId::proportional(size));
        }
        s.spacing.button_padding = egui::vec2(13.0, 7.0);
        s.spacing.item_spacing = egui::vec2(8.0, 7.0);
        s.spacing.interact_size.y = 32.0;
        (s.spacing.icon_width, s.spacing.icon_width_inner, s.spacing.icon_spacing) = (20.0, 11.0, 8.0);
        s.spacing.slider_width = 230.0;
        s.spacing.combo_width = 170.0;
        let v = &mut s.visuals;
        v.panel_fill = BACK;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0_f32, LINE);
        v.extreme_bg_color = Color32::from_rgb(11, 12, 14);
        v.override_text_color = None;
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.0_f32, ON_ACCENT);
        v.slider_trailing_fill = true;
        for (w, fill, line, text) in [
            (&mut v.widgets.noninteractive, CARD, LINE, TEXT),
            (&mut v.widgets.inactive, Color32::from_rgb(36, 40, 45), Color32::from_rgb(54, 60, 67), TEXT),
            (&mut v.widgets.hovered, Color32::from_rgb(48, 53, 59), Color32::from_rgb(91, 99, 108), Color32::WHITE),
            (&mut v.widgets.active, Color32::from_rgb(74, 56, 18), ACCENT, Color32::WHITE),
            (&mut v.widgets.open, Color32::from_rgb(42, 47, 52), LINE, TEXT),
        ] {
            (w.bg_fill, w.weak_bg_fill, w.bg_stroke, w.fg_stroke) = (fill, fill, Stroke::new(1.0_f32, line), Stroke::new(1.0_f32, text));
            (w.corner_radius, w.expansion) = (8.into(), 0.0);
        }
    });
}

pub fn muted(s: impl Into<String>) -> RichText {
    RichText::new(s).color(DIM).size(13.0)
}

pub fn primary(s: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(s).color(ON_ACCENT).strong()).fill(ACCENT).stroke(Stroke::NONE)
}

pub fn card<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().fill(CARD).stroke(Stroke::new(1.0_f32, Color32::from_rgb(36, 40, 45))).corner_radius(12).inner_margin(egui::Margin::symmetric(14, 11)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        f(ui)
    }).inner
}

pub fn banner(ui: &mut Ui, text: &str) {
    egui::Frame::new().fill(Color32::from_rgb(58, 46, 18)).corner_radius(12).inner_margin(egui::Margin::symmetric(14, 11)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).color(Color32::from_rgb(250, 226, 170)));
    });
    ui.add_space(8.0);
}
