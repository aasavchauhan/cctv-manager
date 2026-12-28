//! People who may watch. The recorder keeps the accounts and the login history itself, so no server is needed.
//!
//! These are the "userManager" and "log" requests of CP PLUS / Dahua recorders.
use crate::net::Fail;
use crate::onvif::{Camera, Res};
use crate::invite::pick;
use crate::recordings::{tidy, values};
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
    /// Signed in right now. None: the recorder does not say.
    pub online: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Login {
    pub user: String,
    /// The recorder's own local time, "2026-12-28 10:15:30".
    pub time: String,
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

fn users(text: &str, active: Option<&str>) -> Vec<Member> {
    let on: Option<Vec<String>> = active.map(|t| table(t, "users").into_iter().filter_map(|mut u| u.remove("Name")).collect());
    table(text, "users").into_iter().filter_map(|u| {
        let g = |k: &str| u.get(k).cloned().unwrap_or_default();
        let name = Some(g("Name")).filter(|n| !n.is_empty())?;
        let online = on.as_ref().map(|o| o.contains(&name));
        Some(Member { memo: g("Memo"), admin: g("Group").eq_ignore_ascii_case("admin") || g("Reserved") == "true", online, name })
    }).collect()
}

pub fn members(cam: &Camera) -> Res<Vec<Member>> {
    let (all, active) = std::thread::scope(|s| {
        let active = s.spawn(|| cam.get("/cgi-bin/userManager.cgi?action=getActiveUserAll").ok());
        (cam.get("/cgi-bin/userManager.cgi?action=getUserInfoAll"), active.join().ok().flatten())
    });
    let all = all?;
    Ok(users(&all, active.as_deref()))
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
            rtsp::dial_path(&c, port, path)?;
        }
        Err(e) => return Err(e),
    }
    Ok(c)
}

pub fn remove(cam: &Camera, name: &str) -> Res<()> {
    cam.get(&format!("/cgi-bin/userManager.cgi?action=deleteUser&name={}", enc(name))).map(|_| ())
}

fn is_login(kind: &str) -> bool {
    let k = kind.to_lowercase().replace(' ', "");
    k.contains("login") && !k.contains("fail")
}

/// Who signed in between two moments ("2026-12-28 00:00:00"), newest first.
pub fn logins(cam: &Camera, from: &str, to: &str) -> Res<Vec<Login>> {
    let base = "/cgi-bin/log.cgi?action=";
    let ask = format!("{base}startFind&condition.StartTime={}&condition.EndTime={}", from.replace(' ', "%20"), to.replace(' ', "%20"));
    let token = |r: Res<String>| r.map(|t| values(&t).find(|(k, _)| *k == "token").map(|x| x.1.to_string()).filter(|i| !i.is_empty() && i.chars().all(|c| c.is_ascii_digit())));
    // The history also holds every change and alarm. Asking only for logins saves many pages, but not every recorder can do that.
    let id = match token(cam.get(&format!("{ask}&condition.Type=Account"))) {
        Ok(Some(id)) if id != "0" => id,
        Err(e @ (Fail::Offline(_) | Fail::Login(_) | Fail::Changed(_))) => return Err(e),
        _ => token(cam.get(&ask))?.ok_or_else(|| Fail::Unsupported("This recorder does not share its login history.".into()))?,
    };
    if id == "0" {
        return Ok(vec![]); // nothing in this time
    }
    let mut all = vec![];
    for _ in 0..20 {
        let Ok(t) = cam.get(&format!("{base}doFind&token={id}&count=100")) else { break };
        let rows = table(&t, "items");
        let n = rows.len();
        all.extend(rows.into_iter().filter(|r| r.get("Type").is_some_and(|k| is_login(k))).filter_map(|r| Some(Login { user: r.get("User")?.clone(), time: tidy(r.get("Time")?)? })));
        if n < 100 {
            break;
        }
    }
    let _ = cam.get(&format!("{base}stopFind&token={id}"));
    all.sort_by(|a, b| b.time.cmp(&a.time));
    // Opening the app signs in several times within a moment. Show that as one visit.
    let mut out: Vec<Login> = vec![];
    for l in all {
        if out.iter().rev().take(20).find(|o| o.user == l.user).is_none_or(|o| o.time[..15] != l.time[..15]) {
            out.push(l);
        }
    }
    Ok(out)
}

/// A name for somebody whose account is gone: "cm_asha69" was made for Asha.
pub fn name_of(user: &str) -> String {
    let Some(short) = user.strip_prefix("cm_") else { return user.into() };
    let mut c = short.trim_end_matches(|c: char| c.is_ascii_digit()).chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_else(|| user.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_accounts() {
        let t = "users[0].Group=admin\r\nusers[0].Id=1\r\nusers[0].Memo=admin 's account\r\nusers[0].Name=admin\r\nusers[0].Reserved=true\r\nusers[1].Group=user\r\nusers[1].Name=cm_mom7\r\nusers[1].Memo=Mom\r\nusers[1].Reserved=false\r\n";
        let u = users(t, Some("users[0].Name=cm_mom7\r\nusers[0].Group=user\r\n"));
        assert_eq!(u.iter().map(|m| (m.name.as_str(), m.memo.as_str(), m.admin, m.online)).collect::<Vec<_>>(), [("admin", "admin 's account", true, Some(false)), ("cm_mom7", "Mom", false, Some(true))]);
        assert_eq!(users(t, None)[0].online, None);
        assert!(users("Error\r\nBad Request!", None).is_empty());
    }

    #[test]
    fn makes_text_safe() {
        assert_eq!(enc("a&b=c d/é"), "a%26b%3Dc%20d%2F%C3%A9");
        assert!(is_login("LogIn") && is_login("Login") && !is_login("LogOut") && !is_login("Login Failed"));
    }

    #[test]
    fn removed_people_keep_a_readable_name() {
        assert_eq!(["cm_asha69", "admin", "cm_77"].map(super::name_of), ["Asha", "admin", "cm_77"]);
    }
}
