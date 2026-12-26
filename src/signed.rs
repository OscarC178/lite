//! The signed-in store: a third set of cookies and site data, apart from the owner's and
//! from the ordinary agents' one, for the few sites the owner lets agents read signed in.
//!
//! - A person signs in by hand: `litectl signin SITE` opens a window on this store. No
//!   command reads or acts on that window, so an agent never sees or types a password.
//! - The list of sites is a text file only a person edits (`LITE_SIGNED_SITES`, else
//!   `~/.config/lite/signed-in-sites.txt`). lite writes it once, with its first entries,
//!   when it is not there; nothing an agent does adds to it.
//! - An agent's tab uses the store only for an https address on the list. Every tab keeps
//!   one store for life: an address of the other kind opens in a new tab.
//! - There, reading is free. Whatever may send, post, buy, follow, connect or delete is
//!   refused unless the command carries `--confirm` (agent.js `sends`, `signed_gate` here).
//!
//! The data is in `LITE_SIGNED_PROFILE`, else `~/.local/share/lite-signed-in`.

use crate::control::Request;
use crate::tabs::App;
use std::path::PathBuf;
use webkit6::NetworkSession;

const FIRST: &str = "\
# Sites agents may read signed in. One a line; a site covers every address below it.
# Only a person edits this file. Sign in with: litectl signin SITE
linkedin.com
x.com
# x.com's sign-in passes through its old name.
twitter.com
";

fn home(p: &str) -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(p)
}

fn sites_file() -> PathBuf {
    std::env::var("LITE_SIGNED_SITES").map(PathBuf::from).unwrap_or_else(|_| home(".config/lite/signed-in-sites.txt"))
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

fn on_list(list: &str, uri: &str) -> bool {
    let Some(h) = host_of(uri) else { return false };
    list.lines().map(|l| l.split('#').next().unwrap_or("").trim().trim_start_matches("www.").to_ascii_lowercase())
        .filter(|l| l.contains('.'))
        .any(|l| h == l || h.ends_with(&format!(".{l}")))
}

/// Is `uri` on a site the owner lets agents read signed in? The file is read each time, so
/// an edit counts at once; one that is there but cannot be read allows nothing.
pub fn listed(uri: &str) -> bool {
    match std::fs::read_to_string(sites_file()) {
        Ok(s) => on_list(&s, uri),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => on_list(FIRST, uri),
        Err(_) => false,
    }
}

/// An address that by itself may sign out, delete or confirm something.
fn acts(uri: &str) -> bool {
    let p = uri.splitn(4, '/').nth(3).unwrap_or("").to_ascii_lowercase();
    ["logout", "log-out", "log_out", "signout", "sign-out", "sign_out", "delete", "remove", "unsubscribe", "unfollow", "confirm", "accept", "deactivate"].iter().any(|w| p.contains(w))
}

pub const LINE: &str = "yes: reading is free; what may send, post, buy, follow, connect or delete needs --confirm, and only when the person asked for it";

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
        if !f.exists() {
            let _ = crate::modes::write_private(&f, FIRST);
        }
        let u = crate::ui::to_url(r.args.first().map(|s| s.as_str()).unwrap_or("linkedin.com"));
        if crate::tabs::usable_url(&u).is_err() || !listed(&u) {
            return serde_json::json!({"ok":false,"error":"that site is not on the list of signed-in sites; nothing was opened",
                "next":format!("a person adds it to {} (one site a line)", f.display())});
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
        let sure = r.args.iter().any(|a| a == "--confirm");
        let ask = "only if the person asked for it: the same command with --confirm";
        match c {
            "eval" | "login" => no("not on a signed-in site", "litectl read # or litectl find WORDS"),
            "upload" if !sure => no("signed-in site: a file may be sent", ask),
            "dialog" if !sure && r.args.first().map(|a| a == "accept").unwrap_or(false) => no("signed-in site: accepting may send or delete something", ask),
            _ => None,
        }
    }

    /// The same for an address about to be opened on a listed site.
    pub fn signed_address(&self, r: &Request, uri: &str) -> Option<serde_json::Value> {
        (listed(uri) && acts(uri) && !r.args.iter().any(|a| a == "--confirm")).then(|| serde_json::json!({"ok":false,
            "error":"signed-in site: opening that address may sign out, confirm or delete something; nothing was done",
            "next":"only if the person asked for it: the same command with --confirm"}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn list() {
        for y in ["https://www.linkedin.com/feed/", "https://x.com/", "https://X.com:443/a", "https://api.twitter.com/"] {
            assert!(on_list(FIRST, y), "{y}");
        }
        for n in ["http://x.com/", "https://notx.com/", "https://x.com.evil.org/", "https://x.com@evil.org/", "https://evil.org\\@x.com/", "https://evil.org/?x.com", "https://com/", "about:blank"] {
            assert!(!on_list(FIRST, n), "{n}");
        }
        assert!(!on_list("com\n# x.com\n", "https://x.com/"));
        assert!(acts("https://x.com/logout") && !acts("https://x.com/home"));
    }
}
