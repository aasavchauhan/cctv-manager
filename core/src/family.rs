//! People who may watch. The recorder keeps the accounts itself, so no server is needed.
//!
//! These are the "userManager" requests of CP PLUS / Dahua recorders.
use crate::net::Fail;
use crate::onvif::{Camera, Res};
use crate::invite::pick;
use crate::recordings::values;
use crate::rtsp;
use crate::trust::Trust;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub name: String,
    /// The name people see, such as "Mom". Not every recorder keeps it.
    pub memo: String,
    /// Can change settings.
    pub admin: bool,
}

/// Read lines like `users[0].Name=admin` into one map for each number.
fn table(text: &str, name: &str) -> Vec<BTreeMap<String, String>> {
    let mut out: BTreeMap<usize, BTreeMap<String, String>> = BTreeMap::new();
    for (k, v) in values(text) {
        if let Some((i, field)) = k.strip_prefix(name).and_then(|r| r.strip_prefix('[')).and_then(|r| r.split_once("].")) {
            if let Ok(i) = i.parse() {
                out.entry(i).or_default().insert(field.into(), v.into());
            }
        }
    }
    out.into_values().collect()
}

/// Make text safe inside an address.
fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn users(text: &str) -> Vec<Member> {
    table(text, "users").into_iter().filter_map(|u| {
        let g = |k: &str| u.get(k).cloned().unwrap_or_default();
        let name = Some(g("Name")).filter(|n| !n.is_empty())?;
        Some(Member { memo: g("Memo"), admin: g("Group").eq_ignore_ascii_case("admin") || g("Reserved") == "true", name })
    }).collect()
}

pub fn members(cam: &Camera) -> Res<Vec<Member>> {
    match cam.get("/cgi-bin/userManager.cgi?action=getUserInfoAll") {
        Err(Fail::Unsupported(_)) => Err(Fail::Unsupported("Family logins work only with CP PLUS and Dahua recorders for now.".into())),
        r => r.map(|t| users(&t)),
    }
}

/// Make an account that can watch live and old video, but change nothing.
pub fn add(cam: &Camera, name: &str, pass: &str, memo: &str) -> Res<()> {
    let base = format!("/cgi-bin/userManager.cgi?action=addUser&user.Name={}&user.Password={}&user.Group=user&user.Sharable=true&user.Reserved=false", enc(name), enc(pass));
    // Only over an encrypted connection, because the new password is inside.
    match cam.get_private(&format!("{base}&user.Memo={}", enc(memo))) {
        // Some recorders accept only plain names in the memo.
        Err(Fail::Other(_)) => cam.get_private(&base).map(|_| ()),
        r => r.map(|_| ()),
    }
}

/// Make a login for one person. Returns the user name and the password.
pub fn invite(cam: &Camera, name: &str) -> Res<(String, String)> {
    let short: String = name.to_lowercase().chars().filter(char::is_ascii_lowercase).take(10).collect();
    let user = format!("cm_{}{}", if short.is_empty() { "family" } else { &short }, pick(b"123456789", 2));
    let pass = pick(b"abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ", 12) + &pick(b"23456789", 3);
    add(cam, &user, &pass, name)?;
    Ok((user, pass))
}

/// Sign in with an invite. Accounts made for the family often may not use the settings part (ONVIF), so do not touch it.
pub fn join(host: &str, (port, tls): (u16, bool), user: &str, pass: &str, profile: &str, trust: &Trust) -> Res<Camera> {
    let c = Camera::direct(host, port, tls, user, pass, trust);
    match c.get("/cgi-bin/magicBox.cgi?action=getDeviceType") {
        Ok(_) => {}
        // Not every account may ask this. Video decides then.
        Err(Fail::Unsupported(_) | Fail::Other(_)) => {
            let (port, path) = rtsp::direct(profile).ok_or_else(|| Fail::Other("This invite is not complete.".into()))?;
            match rtsp::dial_path(&c, port, path) {
                // "Unsupported" is about the first camera only: the login is right, and the others may well be allowed.
                Ok(_) | Err(Fail::Unsupported(_)) => {}
                // The device was there a moment ago, so the line broke because of the login.
                Err(Fail::Offline(m)) => return Err(Fail::Cut(m)),
                Err(e) => return Err(e),
            }
        }
        Err(e) => return Err(e),
    }
    Ok(c)
}

pub fn remove(cam: &Camera, name: &str) -> Res<()> {
    cam.get(&format!("/cgi-bin/userManager.cgi?action=deleteUser&name={}", enc(name))).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_accounts() {
        let t = "users[0].Group=admin\r\nusers[0].Id=1\r\nusers[0].Memo=admin 's account\r\nusers[0].Name=admin\r\nusers[0].Reserved=true\r\nusers[1].Group=user\r\nusers[1].Name=cm_mom7\r\nusers[1].Memo=Mom\r\nusers[1].Reserved=false\r\n";
        let u = users(t);
        assert_eq!(u.iter().map(|m| (m.name.as_str(), m.memo.as_str(), m.admin)).collect::<Vec<_>>(), [("admin", "admin 's account", true), ("cm_mom7", "Mom", false)]);
        assert!(users("Error\r\nBad Request!").is_empty());
    }

    #[test]
    fn makes_text_safe() {
        assert_eq!(enc("a&b=c d/é"), "a%26b%3Dc%20d%2F%C3%A9");
    }
}
