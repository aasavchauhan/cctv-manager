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
    let Some(_open) = store::only_one() else {
        show_the_other();
        return Ok(());
    };
    let icon = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("icon").to_rgba8();
    let (width, height) = icon.dimensions();
    let view = egui::ViewportBuilder::default().with_title("CCTV Manager").with_inner_size([1240.0, 780.0]).with_min_inner_size([760.0, 520.0])
        .with_icon(egui::IconData { rgba: icon.into_raw(), width, height });
    // The test window must not catch the clicks of somebody who works on the same PC.
    #[cfg(feature = "selftest")]
    let view = view.with_active(false).with_mouse_passthrough(true);
    let done = eframe::run_native("CCTV Manager", eframe::NativeOptions { viewport: view, centered: true, ..Default::default() }, Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx)))));
    if let Err(e) = &done {
        store::log(&format!("no window: {e}"));
        rfd::MessageDialog::new().set_title("CCTV Manager").set_description("The app could not open its window. This PC may need a newer driver for its graphics card.").show();
    }
    done
}

/// The app is open already: bring its window to the front.
fn show_the_other() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE};
    // The folder with the saved videos has the same name, and so has its window. The kind of window tells them apart.
    let [kind, title] = ["Window Class\0", "CCTV Manager\0"].map(|s| s.encode_utf16().collect::<Vec<u16>>());
    unsafe {
        let w = FindWindowW(kind.as_ptr(), title.as_ptr());
        if !w.is_null() {
            if IsIconic(w) != 0 {
                ShowWindow(w, SW_RESTORE);
            }
            SetForegroundWindow(w);
            return;
        }
    }
    rfd::MessageDialog::new().set_title("CCTV Manager").set_description("CCTV Manager is already open.").show();
}
