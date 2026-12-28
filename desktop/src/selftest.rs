//! Test builds only: drives the real window through every page and saves pictures of it.
use crate::app::{App, Dialog, Page, Status};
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
    let Some((name, ready)) = STEPS.get(a.test.step) else { return };
    if ready(a, t) {
        if name.is_empty() { next(a) } else { shoot(a, name) }
    }
}

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn first(a: &App) -> u64 {
    a.devs.iter().find(|d| !d.recorder()).map(|d| d.id).unwrap_or(0)
}

fn signed_in(a: &App) -> usize {
    a.devs.iter().filter(|d| d.status == Status::Ready).count()
}

fn go(a: &mut App, p: Page) -> bool {
    a.page = p;
    true
}

fn tab(a: &mut App, t: Tab) -> bool {
    a.setup.tab = t;
    go(a, Page::Setup)
}

fn invite(a: &App) -> Option<(String, String)> {
    if let Some(Dialog::Invite(f)) = &a.dialog { f.made.as_ref().map(|m| (m.link.clone(), m.code.clone())) } else { None }
}

/// Each step waits until it returns true. Those with a name end with a picture of the window.
#[allow(clippy::type_complexity)]
const STEPS: &[(&str, fn(&mut App, Duration) -> bool)] = &[
    ("1-welcome", |a, t| !a.searching && a.devs.len() >= 2 && t > ms(400)),
    ("", |a, _| go(a, Page::Devices)),
    ("", |a, t| t > ms(500) && { let id = first(a); a.open_sign_in(id); true }),
    ("2-sign-in", |_, t| t > ms(700)),
    ("", |a, _| { a.dialog = None; let id = first(a); a.sign_in(id, "admin".into(), "p@ss w/rd#1".into(), true, true); true }),
    ("3-cameras", |a, t| signed_in(a) >= 2 && t > ms(700)),
    ("", |a, _| go(a, Page::Live)),
    ("4-live", |a, t| a.live.playing().0 >= 1 && t > ms(3000)),
    ("", |a, _| { let s = a.sources()[0].0; a.open_big(s); a.toggle_record(s); a.take_photo(s); true }),
    ("5-big", |a, t| a.live.playing().1 && t > ms(5000)),
    ("", |a, _| { say(&format!("recording was on: {}", a.live.playing().2)); let s = a.sources()[0].0; a.toggle_record(s); true }),
    ("", |a, t| t > ms(2000) && { a.data.shown = a.devs.iter().filter(|d| d.recorder()).flat_map(|d| (0..4).map(|i| (format!("{}/{i}", d.key()), true))).collect(); a.close_big(); go(a, Page::Live) }),
    ("6-live-many", |a, t| a.live.playing().0 >= 5 && t > ms(2500)),
    ("", |a, _| { a.data.me = "Asha Rao".into(); go(a, Page::Home) }),
    ("7-home", |a, t| a.last_visitor().is_some() && t > ms(1500)),
    // One camera is missing for a moment. Everybody sees which one, and it comes back with one click.
    ("", |a, _| { let id = first(a); a.retrying = true; let d = a.devs.iter_mut().find(|d| d.id == id).unwrap(); (d.status, d.cam) = (Status::Offline, None); true }),
    ("7-missing", |_, t| t > ms(500)),
    ("", |a, _| { a.retrying = false; a.retry(true); true }),
    ("", |a, _| signed_in(a) >= 2),
    ("", |a, _| go(a, Page::Recordings)),
    ("8-recordings", |a, t| matches!(a.old.list, Load::Ready(_)) && t > ms(500)),
    ("", |a, _| { a.old_play(11_500.0); true }),
    ("9-old-video", |a, t| a.old.playing() && t > ms(2500)),
    ("", |a, _| go(a, Page::Family)),
    ("10-family", |a, t| matches!(a.family.list, Load::Ready(_)) && !a.family.loading() && t > ms(500)),
    ("", |a, _| { let id = a.devs.iter().find(|d| d.recorder()).unwrap().id; a.open(Dialog::Invite(Default::default())); a.test_invite(id, "Dadi"); true }),
    ("11-invite", |a, t| invite(a).is_some() && t > ms(700)),
    // The invite works on Windows too: join with it, and watch.
    ("", |a, _| { let (link, code) = invite(a).unwrap(); a.dialog = None; a.join(camcore::invite::Invite::read(&link).unwrap(), code); true }),
    ("12-joined", |a, t| t > ms(1500) && a.devs.iter().any(|d| d.s.guest && d.status == Status::Ready)),
    ("", |a, _| { a.devs.retain(|d| !d.s.guest); let id = first(a); a.setup.choose(id, 0); tab(a, Tab::Picture) }),
    ("13-picture", |a, t| matches!(a.setup.pic, Load::Ready(_)) && t > ms(3000)),
    ("", |a, _| { if let Load::Ready(p) = &mut a.setup.pic { p.act(Some(71)) }; true }),
    ("", |a, t| t > ms(2000) && { if let Load::Ready(p) = &mut a.setup.pic { p.act(None) }; true }),
    ("", |a, t| t > ms(2000) && tab(a, Tab::Video)),
    ("14-video", |a, t| matches!(a.setup.vid, Load::Ready(_)) && t > ms(700)),
    ("", |a, _| tab(a, Tab::Text)),
    ("15-text", |a, t| matches!(a.setup.txt, Load::Ready(_)) && t > ms(700)),
    ("", |a, _| tab(a, Tab::Network)),
    ("16-network", |a, t| matches!(a.setup.net, Load::Ready(_)) && t > ms(700)),
    ("", |a, _| tab(a, Tab::Clock)),
    ("17-clock", |a, t| matches!(a.setup.clk, Load::Ready(_)) && t > ms(700)),
    ("", |a, _| tab(a, Tab::Device)),
    ("18-device", |_, t| t > ms(700)),
    ("", |a, _| go(a, Page::About)),
    ("19-settings", |_, t| t > ms(500)),
    ("", |a, _| go(a, Page::Help)),
    ("20-help", |_, t| t > ms(500)),
    ("", |a, _| go(a, Page::Credits)),
    ("21-credits", |_, t| t > ms(500)),
    ("", |a, _| { crate::theme::set_look(&a.ctx, 1); go(a, Page::Home) }),
    ("22-light-home", |_, t| t > ms(700)),
    ("", |a, _| go(a, Page::Recordings)),
    ("23-light-recordings", |a, t| matches!(a.old.list, Load::Ready(_)) && t > ms(700)),
    ("", |a, _| go(a, Page::Family)),
    ("24-light-family", |_, t| t > ms(700)),
    ("", |a, _| { let id = first(a); a.refused(id, "changed"); go(a, Page::Devices) }),
    ("25-light-changed", |_, t| t > ms(700)),
    ("", |a, _| { crate::theme::set_look(&a.ctx, 2); a.retrying = true; a.devs.iter_mut().for_each(|d| { d.near = false; d.status = Status::Offline; d.cam = None; d.s.network = "Home".into(); }); go(a, Page::Home) }),
    ("26-away", |_, t| t > ms(700)),
    ("", |a, _| { crate::theme::set_look(&a.ctx, 0); a.ctx.send_viewport_cmd(ViewportCommand::Minimized(true)); go(a, Page::Live) }),
    ("", |a, t| t > ms(1500) && { say(&format!("minimised: {:?}", a.ctx.input(|i| i.viewport().minimized))); go(a, Page::Home) }),
    ("", |a, t| t > ms(700) && { a.ctx.send_viewport_cmd(ViewportCommand::Minimized(false)); true }),
    ("27-back", |_, t| t > ms(900)),
    ("", |a, _| { say("PASSED"); a.ctx.send_viewport_cmd(ViewportCommand::Close); true }),
];

fn next(a: &mut App) {
    (a.test.step, a.test.since) = (a.test.step + 1, Instant::now());
}

fn shoot(a: &mut App, name: &str) {
    say(name);
    // A minimised window has no size, and a picture of nothing stops the test.
    if a.ctx.input(|i| i.viewport().minimized == Some(true) || i.screen_rect().width() < 1.0) {
        say("no picture, the window is minimised");
        return next(a);
    }
    a.test.shot = Some(name.into());
    a.ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
}
