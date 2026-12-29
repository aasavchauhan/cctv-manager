//! The microphone of a camera: on or off, and how loud. These are "configManager" requests of CP PLUS / Dahua devices.
use crate::net::Fail;
use crate::onvif::{Camera, Res};
use crate::recordings::values;

#[derive(Clone, Debug, PartialEq)]
pub struct Mic {
    pub on: bool,
    /// 0 to 100. None: this device cannot change it.
    pub volume: Option<u8>,
}

/// The switches of one camera, such as "Encode[0].MainFormat[0].AudioEnable". There is one for each kind of recording.
fn switches(text: &str, place: u32) -> Vec<(String, bool)> {
    let mine = format!("Encode[{place}].");
    values(text).filter_map(|(k, v)| {
        let k = k.strip_prefix("table.").unwrap_or(k);
        (k.starts_with(&mine) && k.ends_with("].AudioEnable") && !k.contains("SnapFormat")).then(|| (k.to_string(), v == "true"))
    }).collect()
}

fn list(cam: &Camera, place: u32) -> Res<Vec<(String, bool)>> {
    let t = cam.get("/cgi-bin/configManager.cgi?action=getConfig&name=Encode")?;
    Some(switches(&t, place)).filter(|l| !l.is_empty()).ok_or_else(|| Fail::Unsupported("This camera has no sound settings.".into()))
}

/// `number` is the place on the recorder, from 1. A single camera is number 1.
pub fn mic(cam: &Camera, number: u32) -> Res<Mic> {
    let place = number.max(1) - 1;
    let on = list(cam, place)?.first().is_some_and(|s| s.1);
    let key = format!("AudioInputVolume[{place}]");
    let volume = cam.get("/cgi-bin/configManager.cgi?action=getConfig&name=AudioInputVolume").ok()
        .and_then(|t| values(&t).find(|(k, _)| k.ends_with(&key)).and_then(|(_, v)| v.parse().ok())).filter(|v| *v <= 100);
    Ok(Mic { on, volume })
}

/// Changes only what is given.
pub fn set_mic(cam: &Camera, number: u32, on: Option<bool>, volume: Option<u8>) -> Res<()> {
    let place = number.max(1) - 1;
    let base = "/cgi-bin/configManager.cgi?action=setConfig";
    if let Some(on) = on {
        let all: String = list(cam, place)?.iter().map(|(k, _)| format!("&{k}={on}")).collect();
        cam.get(&format!("{base}{all}"))?;
    }
    if let Some(v) = volume {
        cam.get(&format!("{base}&AudioInputVolume[{place}]={}", v.min(100)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_switches_of_one_camera() {
        let t = "table.Encode[0].MainFormat[0].AudioEnable=true\r\ntable.Encode[0].MainFormat[0].Audio.Bitrate=64\r\ntable.Encode[0].ExtraFormat[0].AudioEnable=false\r\ntable.Encode[0].SnapFormat[0].AudioEnable=false\r\ntable.Encode[10].MainFormat[0].AudioEnable=false\r\n";
        assert_eq!(super::switches(t, 0), [("Encode[0].MainFormat[0].AudioEnable".to_string(), true), ("Encode[0].ExtraFormat[0].AudioEnable".to_string(), false)]);
        assert_eq!(super::switches(t, 1), []);
    }
}
