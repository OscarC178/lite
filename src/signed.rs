//! The signed-in store: a third set of cookies and site data, apart from the owner's and
//! from the ordinary agents' one, for the few sites the owner lets agents read signed in.
//!
//! - A person signs in by hand: `litectl signin SITE` opens a window on this store. No
//!   command reads or acts on that window, so an agent never sees or types a password.
//! - The list of sites is a JSON file only a person edits (`LITE_SIGNED_SITES`, else
//!   `~/.config/lite/signed-in-sites.json`), a level for each site. lite writes it once,
//!   with its first entries, when it is not there; nothing an agent does changes it.
//! - An agent's tab uses the store only for an https address on the list. Every tab keeps
//!   one store for life: an address of the other kind opens in a new tab.
//! - What an agent may do there is the site's level (agent.js `sends` says what kind of
//!   action it is, `App::signed_answer` here what the level makes of it):
//!
//!   (A control is judged by what it does. "read" takes in only what plainly opens a part of the
//!   page or moves about in it: a disclosure, a tab, a Next or page 2 link. Any other button,
//!   and every button in a form, is "post" at least, whatever its name.)
//!
//!   | level      | read | search, filter, like, save, follow a link | post, message, buy, connect | delete, sign out |
//!   |------------|------|-------------------------------------------|-----------------------------|------------------|
//!   | `read`     | yes  | refused                                   | refused                     | refused          |
//!   | `everyday` | yes  | yes                                       | `--confirm`                 | `--confirm`      |
//!   | `trusted`  | yes  | yes                                       | yes                         | `--confirm`      |
//!
//!   What cannot be told apart counts as the more serious kind. A person's own window is
//!   never held back by any of this.
//!
//! The data is in `LITE_SIGNED_PROFILE`, else `~/.local/share/lite-signed-in`.

use crate::control::Request;
use crate::tabs::App;
use std::path::PathBuf;
use webkit6::{prelude::*, NetworkSession};

/// The file as it comes (x.com's sign-in passes through its old name).
const FIRST: &str = "{\n  \"linkedin.com\": \"everyday\",\n  \"x.com\": \"everyday\",\n  \"twitter.com\": \"everyday\"\n}\n";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Read,
    Everyday,
    Trusted,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Read => "read",
            Level::Everyday => "everyday",
            Level::Trusted => "trusted",
        }
    }
}

/// Kinds of action (agent.js `sends`): 1 search, filter, like, save, follow a link; 2 post,
/// message, buy, connect; 3 delete, sign out.
#[derive(PartialEq, Eq, Debug)]
pub enum Answer {
    Go,
    Confirm,
    No,
}

pub fn answer(l: Level, kind: u8) -> Answer {
    match (l, kind) {
        (_, 0) => Answer::Go,
        (Level::Read, _) => Answer::No,
        (Level::Everyday, 1) | (Level::Trusted, 1 | 2) => Answer::Go,
        _ => Answer::Confirm,
    }
}

fn home(p: &str) -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(p)
}

fn sites_file() -> PathBuf {
    std::env::var("LITE_SIGNED_SITES").map(PathBuf::from).unwrap_or_else(|_| home(".config/lite/signed-in-sites.json"))
}

fn host_of(uri: &str) -> Option<String> {
    let (scheme, rest) = uri.split_once("://")?;
    let hp = rest.split(['/', '?', '#', '\\']).next()?;
    if hp.contains('@') {
        return None;
    }
    let h = hp.split(':').next()?.trim_end_matches('.').to_ascii_lowercase();
    // Cookies must not travel in the clear; this machine itself is let through for checks.
    (scheme.eq_ignore_ascii_case("https") || (scheme.eq_ignore_ascii_case("http") && h.starts_with("127."))).then_some(h)
}

/// The level of the listed site `uri` is on: the longest site name that covers it. A level
/// that is not one of the three words counts as `read`. A file that is not JSON lists nothing.
fn level_in(list: &str, uri: &str) -> Option<Level> {
    let h = host_of(uri)?;
    let v: serde_json::Value = serde_json::from_str(list).ok()?;
    v.as_object()?.iter()
        .map(|(k, l)| (k.trim().trim_start_matches("www.").to_ascii_lowercase(), l))
        .filter(|(k, _)| k.contains('.') && (h == *k || h.ends_with(&format!(".{k}"))))
        .max_by_key(|(k, _)| k.len())
        .map(|(_, l)| match l.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("trusted") => Level::Trusted,
            Some("everyday") => Level::Everyday,
            _ => Level::Read,
        })
}

/// The level of `uri`, or None: not a site agents may open signed in. The file is read each
/// time, so an edit counts at once; one that is there but cannot be read allows nothing.
pub fn level(uri: &str) -> Option<Level> {
    match std::fs::read_to_string(sites_file()) {
        Ok(s) => level_in(&s, uri),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => level_in(FIRST, uri),
        Err(_) => None,
    }
}

pub fn listed(uri: &str) -> bool {
    level(uri).is_some()
}

/// An address that by itself may confirm (2), or delete or sign out (3), something.
fn acts(uri: &str) -> u8 {
    let p = uri.splitn(4, '/').nth(3).unwrap_or("").to_ascii_lowercase();
    let has = |l: &[&str]| l.iter().any(|w| p.contains(w));
    if has(&["logout", "log-out", "log_out", "signout", "sign-out", "sign_out", "delete", "remove", "deactivate"]) {
        3
    } else if has(&["unsubscribe", "unfollow", "confirm", "accept"]) {
        2
    } else {
        0
    }
}

/// `signed_in:` on a page of a listed site.
pub fn line(l: Level) -> &'static str {
    match l {
        Level::Read => "yes, level read: reading only; no command searches, likes, follows a link, posts or deletes here, or presses a button that does not plainly open a part of the page (open an address to go there)",
        Level::Everyday => "yes, level everyday: reading, searching, liking and saving are free; posting, messaging, buying, connecting, deleting and any button lite cannot tell is harmless need --confirm, and only when the person asked for it",
        Level::Trusted => "yes, level trusted: free but for deleting and signing out, which need --confirm, and only when the person asked for it",
    }
}

/// The refusal of an action of `kind` at level `l`; `cmd` and `args` as they were given.
pub fn refusal(l: Level, site: &str, what: &str, cmd: &str, args: &[String]) -> serde_json::Value {
    // A word for the shell, exactly as given.
    let q = |s: &String| if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/:.-_%=,@+".contains(c)) { s.clone() } else { format!("'{}'", s.replace('\'', "'\\''")) };
    let words: Vec<String> = args.iter().filter(|a| *a != "--confirm").map(q).collect();
    let next = match l {
        Level::Read => format!("litectl read # only a person can allow more: they set \"{site}\" to \"everyday\" in {}", sites_file().display().to_string().replace(&std::env::var("HOME").unwrap_or("\0".into()), "~")),
        _ => format!("litectl {cmd} {} --confirm # only if the person asked for this very action", words.join(" ")),
    };
    serde_json::json!({"ok":false,"error":format!("signed-in site, level {}: {what}; nothing was done", l.name()),"next":next})
}

impl App {
    /// The signed-in store, opened when first needed.
    pub fn signed_store(&self) -> NetworkSession {
        if let Some(s) = self.signed_ses.borrow().as_ref() {
            return s.clone();
        }
        let base = std::env::var("LITE_SIGNED_PROFILE").map(PathBuf::from).unwrap_or_else(|_| home(".local/share/lite-signed-in"));
        let (data, cache) = (base.join("data"), base.join("cache"));
        for d in [&data, &cache] {
            let _ = std::fs::create_dir_all(d);
        }
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700));
        }
        let (d, c) = (data.to_string_lossy().to_string(), cache.to_string_lossy().to_string());
        let s = NetworkSession::new(Some(&d), Some(&c));
        if let Some(cm) = s.cookie_manager() {
            cm.set_persistent_storage(&format!("{d}/cookies.sqlite"), webkit6::CookiePersistentStorage::Sqlite);
        }
        crate::downloads::watch(&s);
        *self.signed_ses.borrow_mut() = Some(s.clone());
        s
    }

    /// Which store tab `id` belongs in for `uri`; remembered on the tab.
    pub fn store_for(&self, id: u32, uri: &str) -> NetworkSession {
        let signed = self.with(id, |t| {
            t.signed = t.signin || (t.owner.is_some() && listed(uri));
            t.signed
        }).unwrap_or(false);
        if signed { self.signed_store() } else { self.ses.clone() }
    }

    /// Would `uri` be in the wrong store in tab `id`? (Only an agent's tabs are split.)
    pub fn wrong_store(&self, id: u32, uri: &str) -> bool {
        let web = uri.starts_with("http://") || uri.starts_with("https://");
        web && self.with(id, |t| t.owner.is_some() && !t.signin && t.view.is_some() && t.signed != listed(uri)).unwrap_or(false)
    }

    /// `signin [SITE]`: a window on the signed-in store, for a person.
    pub fn signin(&self, r: &Request) -> serde_json::Value {
        let f = sites_file();
        if let Some(d) = f.parent().filter(|_| !f.exists()) {
            let _ = std::fs::create_dir_all(d);
            let _ = crate::modes::write_private(&f, FIRST);
        }
        let u = crate::ui::to_url(r.args.first().map(|s| s.as_str()).unwrap_or("linkedin.com"));
        if crate::tabs::usable_url(&u).is_err() || !listed(&u) {
            return serde_json::json!({"ok":false,"error":"that site is not on the list of signed-in sites; nothing was opened",
                "next":format!("a person adds it to {}, as \"example.org\": \"read\" (or \"everyday\", \"trusted\")", f.display())});
        }
        self.next_signin.set(true);
        let id = self.open_tab(&u, true);
        serde_json::json!({"ok":true,"tab":id,"did":"opened a sign-in window on the signed-in store: a person signs in there by hand, then closes the tab. No command can read or use it"})
    }

    /// Refuse what an agent may not do with the signed-in store. None: go on.
    pub fn signed_gate(&self, r: &Request) -> Option<serde_json::Value> {
        let c = r.cmd.as_str();
        let no = |e: &str, n: &str| Some(serde_json::json!({"ok":false,"error":format!("{e}; nothing was done"),"next":n}));
        let named = r.args.iter().find_map(|a| a.trim_start_matches('t').parse::<u32>().ok()).filter(|_| matches!(c, "reload" | "mute"));
        let id = named.or(self.target_of(r))?;
        let (signin, signed) = self.with(id, |t| (t.signin, t.signed))?;
        if signin && !matches!(c, "open" | "tab" | "tabs" | "close" | "session" | "signin" | "mem" | "log" | "help" | "history" | "downloads" | "quit" | "budget" | "mute") {
            return no("this tab is a person's sign-in window; no command reads or uses it", "litectl tabs # or litectl open ADDRESS: another tab");
        }
        if !signed {
            return None;
        }
        match c {
            "eval" | "login" => no("not on a signed-in site", "litectl read # or litectl find WORDS"),
            "upload" => self.signed_answer(id, 2, "a file may be sent", r),
            // What the page asks about is not known: it may be a deletion.
            "dialog" if r.args.first().map(|a| a == "accept").unwrap_or(false) => self.signed_answer(id, 3, "accepting may send or delete something", r),
            _ => None,
        }
    }

    /// What tab `id`'s level makes of an action of `kind`: None, go on; or the refusal. A
    /// site taken off the list while its page was open counts as `read`.
    pub fn signed_answer(&self, id: u32, kind: u8, what: &str, r: &Request) -> Option<serde_json::Value> {
        let uri = self.view_of(id).and_then(|v| v.uri()).map(|u| u.to_string()).unwrap_or_default();
        let l = level(&uri).unwrap_or(Level::Read);
        let sure = r.args.iter().any(|a| a == "--confirm");
        match answer(l, kind) {
            Answer::Go => None,
            Answer::Confirm if sure => None,
            _ => Some(refusal(l, &crate::tabs::site(&uri), what, &r.cmd, &r.args)),
        }
    }

    /// The same for an address about to be opened on a listed site.
    pub fn signed_address(&self, r: &Request, uri: &str) -> Option<serde_json::Value> {
        // A person's own command (no session) is theirs to give.
        let (l, kind) = (level(uri).filter(|_| r.session.is_some())?, acts(uri));
        let sure = r.args.iter().any(|a| a == "--confirm");
        match answer(l, kind) {
            Answer::Go => None,
            Answer::Confirm if sure => None,
            _ => Some(refusal(l, &crate::tabs::site(uri), "opening that address may sign out, confirm or delete something", if r.cmd == "go" { "open" } else { &r.cmd }, &r.args)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn list() {
        for y in ["https://www.linkedin.com/feed/", "https://x.com/", "https://X.com:443/a", "https://api.twitter.com/"] {
            assert_eq!(level_in(FIRST, y), Some(Level::Everyday), "{y}");
        }
        for n in ["http://x.com/", "https://notx.com/", "https://x.com.evil.org/", "https://x.com@evil.org/", "https://evil.org\\@x.com/", "https://evil.org/?x.com", "https://com/", "about:blank"] {
            assert_eq!(level_in(FIRST, n), None, "{n}");
        }
        let l = r#"{"a.org":"trusted","b.a.org":"read","c.org":"everything","com":"trusted"}"#;
        assert_eq!(level_in(l, "https://a.org/"), Some(Level::Trusted));
        assert_eq!(level_in(l, "https://x.b.a.org/"), Some(Level::Read), "the longest name counts");
        assert_eq!(level_in(l, "https://c.org/"), Some(Level::Read), "an unknown word is the least");
        assert_eq!(level_in(l, "https://x.com/"), None);
        assert_eq!(level_in("linkedin.com\n", "https://linkedin.com/"), None, "not JSON lists nothing");
        assert_eq!((acts("https://x.com/logout"), acts("https://x.com/confirm?x"), acts("https://x.com/home")), (3, 2, 0));
    }
    #[test]
    fn levels() {
        use Answer::*;
        let row = |l| (0..4).map(|k| answer(l, k)).collect::<Vec<_>>();
        assert_eq!(row(Level::Read), [Go, No, No, No]);
        assert_eq!(row(Level::Everyday), [Go, Go, Confirm, Confirm]);
        assert_eq!(row(Level::Trusted), [Go, Go, Go, Confirm]);
        let v = refusal(Level::Everyday, "x.com", "w", "click", &["it's $(x)".into()]);
        assert!(v["next"].as_str().unwrap().starts_with("litectl click 'it'\\''s $(x)' --confirm # "), "{v}");
    }
}
