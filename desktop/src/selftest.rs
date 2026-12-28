//! Test builds only: drives the real window through every page and saves pictures of it.
use crate::app::{App, Page, Status};
use crate::settings::{Load, Tab};
use eframe::egui::{Event, ViewportCommand};
use std::time::{Duration, Instant};

pub struct Test {
    step: usize,
    since: Instant,
    shot: Option<String>,
}

impl Default for Test {
    fn default() -> Self {
        Test { step: 0, since: Instant::now(), shot: None }
    }
}

fn say(s: &str) {
    println!("SELFTEST {s}");
}

pub fn step(a: &mut App) {
    let Ok(dir) = std::env::var("CAMMAN_SHOTS") else { return };
    a.ctx.request_repaint_after(Duration::from_millis(50));
    let img = a.ctx.input(|i| i.events.iter().find_map(|e| if let Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
    if let (Some(img), Some(name)) = (img, a.test.shot.clone()) {
        let raw: Vec<u8> = img.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
        image::RgbImage::from_raw(img.size[0] as u32, img.size[1] as u32, raw).unwrap().save(format!("{dir}/{name}.png")).unwrap();
        a.test.shot = None;
        next(a);
        return;
    }
    if a.test.shot.is_some() {
        return;
    }
    let t = a.test.since.elapsed();
    if t > Duration::from_secs(25) {
        say(&format!("FAILED: stuck at step {}, live {:?}, status {:?}", a.test.step, a.live.playing(), a.devs.iter().map(|d| &d.status).collect::<Vec<_>>()));
        std::process::exit(1);
    }
    let rest = t > Duration::from_millis(700);
    let ready = a.devs.iter().filter(|d| d.status == Status::Ready).count();
    let first = a.devs.first().map(|d| d.id).unwrap_or(0);
    let tab = |a: &mut App, t: Tab| { a.page = Page::Settings; a.setup.tab = t; next(a) };
    match a.test.step {
        0 if !a.searching && a.devs.len() >= 2 => shoot(a, "1-found"),
        1 => { a.open_sign_in(first); next(a) }
        2 if rest => shoot(a, "2-sign-in"),
        3 => { a.dialog = None; a.sign_in(first, "admin".into(), "p@ss w/rd#1".into(), true, true); next(a) }
        4 if ready >= 2 && rest => shoot(a, "3-devices"),
        5 => { a.page = Page::Live; next(a) }
        6 if a.live.playing().0 >= 1 && t > Duration::from_secs(3) => shoot(a, "4-live"),
        7 => { let s = a.sources()[0].0; a.open_big(s); a.toggle_record(s); a.take_photo(s); next(a) }
        8 if a.live.playing().1 && t > Duration::from_secs(5) => shoot(a, "5-big"),
        9 => { say(&format!("recording was on: {}", a.live.playing().2)); let s = a.sources()[0].0; a.toggle_record(s); next(a) }
        10 if t > Duration::from_secs(2) => { a.setup.choose(first, 0); tab(a, Tab::Picture) }
        11 if matches!(a.setup.pic, Load::Ready(_)) && t > Duration::from_secs(3) => shoot(a, "6-picture"),
        12 => { if let Load::Ready(p) = &mut a.setup.pic { p.act(Some(71)) }; tab(a, Tab::Picture) }
        13 if t > Duration::from_secs(2) => { if let Load::Ready(p) = &mut a.setup.pic { p.act(None) }; next(a) }
        14 if t > Duration::from_secs(2) => tab(a, Tab::Video),
        15 if matches!(a.setup.vid, Load::Ready(_)) && rest => shoot(a, "7-video"),
        16 => tab(a, Tab::Text),
        17 if matches!(a.setup.txt, Load::Ready(_)) && rest => shoot(a, "8-text"),
        18 => tab(a, Tab::Network),
        19 if matches!(a.setup.net, Load::Ready(_)) && rest => shoot(a, "9-network"),
        20 => tab(a, Tab::Clock),
        21 if matches!(a.setup.clk, Load::Ready(_)) && rest => shoot(a, "10-clock"),
        22 => tab(a, Tab::Device),
        23 if rest => shoot(a, "11-device"),
        24 => { a.dev_mut(first).unwrap().near = false; next(a) }
        25 if rest => shoot(a, "12-away-settings"),
        26 => { a.page = Page::Devices; a.devs.iter_mut().for_each(|d| { d.near = false; d.status = Status::Offline; d.s.network = "Home".into(); }); next(a) }
        27 if rest => shoot(a, "13-away"),
        28 => { say("PASSED"); a.ctx.send_viewport_cmd(ViewportCommand::Close); next(a) }
        _ => {}
    }
}

fn next(a: &mut App) {
    (a.test.step, a.test.since) = (a.test.step + 1, Instant::now());
}

fn shoot(a: &mut App, name: &str) {
    say(name);
    a.test.shot = Some(name.into());
    a.ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
}
