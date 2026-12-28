#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! CCTV Manager: find, watch and set up IP cameras.

mod app;
mod family;
mod home;
mod live;
mod old;
#[cfg(feature = "selftest")]
mod selftest;
mod settings;
#[cfg(test)]
mod sim_test;
mod store;
mod theme;
mod video;

use camcore::{find, net, onvif, xml};
use eframe::egui;

fn main() -> eframe::Result {
    camcore::set_log(store::log);
    std::panic::set_hook(Box::new(|p| store::log(&format!("crash: {p}"))));
    let icon = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("icon").to_rgba8();
    let (width, height) = icon.dimensions();
    let view = egui::ViewportBuilder::default().with_title("CCTV Manager").with_inner_size([1240.0, 780.0]).with_min_inner_size([760.0, 520.0])
        .with_icon(egui::IconData { rgba: icon.into_raw(), width, height });
    // The test window must not catch the clicks of somebody who works on the same PC.
    #[cfg(feature = "selftest")]
    let view = view.with_active(false).with_mouse_passthrough(true);
    eframe::run_native("CCTV Manager", eframe::NativeOptions { viewport: view, ..Default::default() }, Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx)))))
}
