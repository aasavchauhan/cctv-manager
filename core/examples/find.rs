//! Lists the cameras on this network: cargo run -p camcore --example find [how many times]
use std::time::Instant;

fn main() {
    println!("adapters: {:?}", camcore::find::adapters());
    let rounds = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(1);
    for deep in std::iter::once(false).chain(std::iter::repeat_n(true, rounds)) {
        let t = Instant::now();
        let f = camcore::find::search(deep);
        println!("{} search, {:.1} s: {} found", if deep { "deep" } else { "quick" }, t.elapsed().as_secs_f32(), f.len());
        f.iter().for_each(|f| println!("  {} {} {} {}{}", f.ip, f.brand, f.model, f.xaddr, if f.recorder { " (looks like a recorder)" } else { "" }));
    }
}
