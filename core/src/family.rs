//! People who may watch. The recorder keeps the accounts and the login history itself, so no server is needed.
//!
//! These are the "userManager" and "log" requests of CP PLUS / Dahua recorders.
use crate::net::Fail;
use crate::onvif::{Camera, Res};
use crate::recordings::{tidy, values};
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
    let all = cam.get("/cgi-bin/userManager.cgi?action=getUserInfoAll")?;
    let active = cam.get("/cgi-bin/userManager.cgi?action=getActiveUserAll").ok();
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
    let made = cam.get(&format!("{base}startFind&condition.StartTime={}&condition.EndTime={}", from.replace(' ', "%20"), to.replace(' ', "%20")))?;
    let id = values(&made).find(|(k, _)| *k == "token").map(|x| x.1.to_string()).filter(|i| !i.is_empty() && i.chars().all(|c| c.is_ascii_digit()))
        .ok_or_else(|| Fail::Unsupported("This recorder does not share its login history.".into()))?;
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
}
