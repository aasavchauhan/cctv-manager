//! Everything that talks to cameras. No screens in here.
pub mod family;
pub mod find;
pub mod invite;
pub mod media;
pub mod mic;
pub mod net;
pub mod onvif;
pub mod recordings;
pub mod rtsp;
pub mod trust;
pub mod xml;

use std::sync::OnceLock;

static LOG: OnceLock<fn(&str)> = OnceLock::new();

/// Tell the core where problems should be written down.
pub fn set_log(f: fn(&str)) {
    let _ = LOG.set(f);
}

pub(crate) fn log(line: &str) {
    if let Some(f) = LOG.get() {
        f(&one_line(line));
    }
}

/// Some lines hold words that a device chose. This way it can neither fill up the log nor write lines of its own.
pub fn one_line(s: &str) -> String {
    s.chars().take(300).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// FAQs for the Help page of both apps: a title, then questions with their answers.
/// `mine` is "a" for Android or "w" for Windows; the file marks questions that only fit one of them.
pub fn help(mine: &str) -> Vec<(&'static str, Vec<(&'static str, String)>)> {
    let mut all: Vec<(&str, Vec<(&str, String)>)> = vec![];
    let mut skip = false;
    for l in include_str!("../faq.txt").lines().map(str::trim_end) {
        if let Some(t) = l.strip_prefix("# ") {
            all.push((t, vec![]));
        } else if let Some((who, q)) = l.strip_prefix('?').and_then(|r| r.split_once(' ')) {
            skip = !who.is_empty() && who != mine;
            if !skip {
                all.last_mut().unwrap().1.push((q, String::new()));
            }
        } else if let Some((_, a)) = all.last_mut().and_then(|s| s.1.last_mut()).filter(|_| !skip) {
            a.push_str(l);
            a.push('\n');
        }
    }
    all.iter_mut().flat_map(|s| &mut s.1).for_each(|q| q.1 = q.1.trim().into());
    all
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_device_cannot_write_lines_of_its_own() {
        assert_eq!(super::one_line("no\r\n2026-12-29 signed in\u{1b}[2J"), "no  2026-12-29 signed in [2J");
        assert_eq!(super::one_line(&"é".repeat(5000)).chars().count(), 300);
    }

    #[test]
    fn every_question_has_an_answer() {
        let (a, w) = (super::help("a"), super::help("w"));
        assert_eq!((a.len(), w.len()), (4, 4));
        for (_, qs) in a.iter().chain(&w) {
            assert!(!qs.is_empty() && qs.iter().all(|q| q.0.len() > 8 && q.1.len() > 10 && !q.1.contains('?') | q.1.contains("nothing?")), "{qs:?}");
        }
        assert!(a[1].1.iter().any(|q| q.1.contains("gallery")) && !w[1].1.iter().any(|q| q.1.contains("gallery")));
    }
}
