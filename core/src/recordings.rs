//! Old video from a CP PLUS / Dahua recorder: which times were saved, and where to play them.
use crate::net::Fail;
use crate::onvif::{Camera, Res};

/// A saved piece of video. Times are the recorder's own local time, "2026-12-28 10:15:30".
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub start: String,
    pub end: String,
    /// It was saved because something moved.
    pub motion: bool,
}

pub(crate) fn values(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim()))
}

/// Recorders write "2026-1-2 3:04:05"; make it "2026-01-02 03:04:05" so it can be sorted.
pub(crate) fn tidy(t: &str) -> Option<String> {
    let n: Vec<u32> = t.split(['-', ' ', ':']).map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let [y, mo, d, h, mi, s] = n[..] else { return None };
    Some(format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}"))
}

fn pieces(text: &str) -> Vec<Piece> {
    let mut out: Vec<(usize, Piece)> = vec![];
    for (k, v) in values(text) {
        let Some((i, name)) = k.strip_prefix("items[").and_then(|r| r.split_once("].")).and_then(|(i, n)| Some((i.parse::<usize>().ok()?, n))) else { continue };
        if out.last().is_none_or(|l| l.0 != i) {
            out.push((i, Piece { start: String::new(), end: String::new(), motion: false }));
        }
        let p = &mut out.last_mut().unwrap().1;
        match name {
            "StartTime" => p.start = tidy(v).unwrap_or_default(),
            "EndTime" => p.end = tidy(v).unwrap_or_default(),
            n if n.starts_with("Events[") || n.starts_with("Flags[") => p.motion |= v.contains("Motion") || v.contains("Event") || v.contains("CrossLine") || v.contains("Smart"),
            _ => {}
        }
    }
    out.into_iter().map(|x| x.1).filter(|p| !p.start.is_empty() && p.end > p.start).collect()
}

/// Everything saved on one day ("2026-12-28"). `channel` starts at 1.
pub fn day(cam: &Camera, channel: u32, day: &str) -> Res<Vec<Piece>> {
    let base = "/cgi-bin/mediaFileFind.cgi?action=";
    let made = cam.get(&format!("{base}factory.create"))?;
    let id = values(&made).find(|(k, _)| *k == "result").map(|x| x.1.to_string()).filter(|i| !i.is_empty() && i.chars().all(|c| c.is_ascii_digit()))
        .ok_or_else(|| Fail::Unsupported("This device does not share its recordings.".into()))?;
    let read = || -> Res<Vec<Piece>> {
        cam.get(&format!("{base}findFile&object={id}&condition.Channel={channel}&condition.StartTime={day}%2000:00:00&condition.EndTime={day}%2023:59:59"))?;
        let mut all = vec![];
        for _ in 0..40 {
            let t = cam.get(&format!("{base}findNextFile&object={id}&count=100"))?;
            let n: usize = values(&t).find(|(k, _)| *k == "found").and_then(|x| x.1.parse().ok()).unwrap_or(0);
            all.extend(pieces(&t));
            if n < 100 {
                break;
            }
        }
        all.sort_by(|a, b| a.start.cmp(&b.start));
        all.dedup();
        Ok(all)
    };
    let r = read();
    // Always tidy up on the recorder; it only allows a few searches at once.
    let _ = cam.get(&format!("{base}close&object={id}"));
    let _ = cam.get(&format!("{base}destroy&object={id}"));
    match r {
        // Recorders say "no such file" as an error when a day is empty.
        Err(Fail::Other(_)) => Ok(vec![]),
        r => r,
    }
}

/// The names given to the cameras on the recorder, in channel order.
pub fn names(cam: &Camera) -> Res<Vec<String>> {
    let t = cam.get("/cgi-bin/configManager.cgi?action=getConfig&name=ChannelTitle")?;
    Ok(tidy_names(&t))
}

/// The place in the list is the number of the camera, so names without letters stay in.
fn tidy_names(t: &str) -> Vec<String> {
    values(t).filter(|(k, _)| k.ends_with("].Name")).take(256).map(|x| x.1.chars().filter(|c| !c.is_control()).take(60).collect()).collect()
}

/// Where to play from a moment on ("2026-12-28 10:15:30") until the end of that day.
pub fn address(channel: u32, from: &str) -> Option<String> {
    let t = tidy(from)?;
    let f = |s: &str| s.replace(['-', ' ', ':'], "_");
    Some(format!("/cam/playback?channel={channel}&subtype=0&starttime={}&endtime={}", f(&t), f(&format!("{} 23:59:59", &t[..10]))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_have_limits() {
        let t: String = (0..1000).map(|i| format!("table.ChannelTitle[{i}].Name={}\r\n", if i == 1 { String::new() } else { "x".repeat(500) })).collect();
        let n = tidy_names(&t);
        assert_eq!((n.len(), n[0].len(), n[1].len(), n[2].len()), (256, 60, 0, 60));
    }

    #[test]
    fn reads_the_list() {
        let t = "found=2\r\nitems[0].Channel=0\r\nitems[0].StartTime=2026-12-28 9:00:00\r\nitems[0].EndTime=2026-12-28 09:30:00\r\nitems[0].Flags[0]=Timing\r\nitems[1].StartTime=2026-12-28 10:00:00\r\nitems[1].EndTime=2026-12-28 10:05:07\r\nitems[1].Events[0]=VideoMotion\r\nitems[2].StartTime=broken\r\n";
        assert_eq!(pieces(t), [
            Piece { start: "2026-12-28 09:00:00".into(), end: "2026-12-28 09:30:00".into(), motion: false },
            Piece { start: "2026-12-28 10:00:00".into(), end: "2026-12-28 10:05:07".into(), motion: true }]);
    }

    #[test]
    fn makes_the_address() {
        assert_eq!(address(2, "2026-1-5 7:08:09").unwrap(), "/cam/playback?channel=2&subtype=0&starttime=2026_01_05_07_08_09&endtime=2026_01_05_23_59_59");
        assert_eq!(address(1, "x"), None);
    }
}
