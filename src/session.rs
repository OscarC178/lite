//! prod3 (fault B2): session restore.
//!
//! lite keeps the addresses and titles of its open tabs in `PROFILE/session.json`
//! (owner-only, rewritten when the list changes, checked every 2 s) with `"clean": false`
//! while it runs. A clean quit (`litectl quit`, closing the window) rewrites it with
//! `"clean": true`. At the next start:
//!   - after an unclean exit (crash, kill, the kernel's memory killer) the tabs are
//!     reopened ASLEEP (nothing loads until a tab is chosen) and `tabs` says so;
//!   - after a clean quit lite starts empty, unless LITE_RESTORE=always.
//! prod4 (LITE_PROD4_SESSION): a clean quit leaves the file with no tabs unless
//! LITE_RESTORE=always (and never any with LITE_HISTORY=off); a tab showing the answer
//! to a sent form is kept with `"post": true` and comes back "not reloaded" (its address
//! loaded again would be a GET the page never asked for).
//! LITE_RESTORE=off: no file is written or read. No profile (--ephemeral): nothing.
//! Only http, https and file addresses are kept; at most 50 tabs.

use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

const MAX_TABS: usize = 50;

thread_local! {
    static S: RefCell<State> = RefCell::new(State::default());
}

#[derive(Default)]
struct State {
    path: Option<PathBuf>,
    last: Vec<(String, String)>,
    /// prod4: addresses in `last` that were the answer to a POST.
    post: Vec<String>,
    /// prod8 (tester 5 item 4, LITE_RESTORE_OWNER): (address, agent session) of the open
    /// tabs that a session owns, so a restart gives them back to their session.
    owners: Vec<(String, String)>,
    done: bool,
}

fn mode() -> String {
    
    std::env::var("LITE_RESTORE").unwrap_or_else(|_| "on".into())
}

pub fn enabled() -> bool {
    mode() != "off"
}

fn keepable(u: &str) -> bool {
    u.starts_with("http://") || u.starts_with("https://") || u.starts_with("file://")
}

/// prod4: as `init`, plus the addresses that were form results (`"post": true`).
pub fn init4(profile: Option<&Path>) -> (Vec<(String, String)>, &'static str, Vec<String>) {
    if !enabled() {
        return (vec![], "", vec![]);
    }
    let posts: Vec<String> = profile
        .and_then(|p| std::fs::read_to_string(p.join("session.json")).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["tabs"].as_array().map(|a| a.iter().filter(|t| t["post"] == true).filter_map(|t| t["uri"].as_str().map(String::from)).collect()))
        .unwrap_or_default();
    let (t, w) = init0(profile);
    (t, w, posts)
}

fn init0(profile: Option<&Path>) -> (Vec<(String, String)>, &'static str) {
    if !enabled() {
        return (vec![], "");
    }
    let Some(p) = profile.map(|p| p.join("session.json")) else { return (vec![], "") };
    S.with(|s| s.borrow_mut().path = Some(p.clone()));
    let Ok(text) = std::fs::read_to_string(&p) else { return (vec![], "") };
    let v: Value = serde_json::from_str(&text).unwrap_or_default();
    let tabs: Vec<(String, String)> = v["tabs"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| Some((t["uri"].as_str()?.to_string(), t["title"].as_str().unwrap_or("").to_string())))
                .filter(|(u, _)| keepable(u))
                .take(MAX_TABS)
                .collect()
        })
        .unwrap_or_default();
    let clean = v["clean"] == true;
    if !clean {
        (tabs, "unclean")
    } else if mode() == "always" {
        (tabs, "always")
    } else {
        (vec![], "")
    }
}

#[allow(dead_code)]
fn write(p: &Path, tabs: &[(String, String)], clean: bool) {
    let (posts, owners) = S.with(|s| s.try_borrow().map(|s| (s.post.clone(), s.owners.clone())).unwrap_or_default());
    write4(p, tabs, clean, &posts, &owners)
}

fn write4(p: &Path, tabs: &[(String, String)], clean: bool, posts: &[String], owners: &[(String, String)]) {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let v = json!({
        "clean": clean,
        "saved": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "tabs": tabs.iter().enumerate().map(|(i, (u, t))| {
            let mut e = if posts.contains(u) { json!({"uri": u, "title": t, "post": true}) } else { json!({"uri": u, "title": t}) };
            // prod8: the owning session, matched by position first, else by address.
            if let Some(o) = owners.get(i).filter(|(ou, _)| ou == u).or_else(|| owners.iter().find(|(ou, _)| ou == u)) {
                e["owner"] = o.1.clone().into();
            }
            e
        }).collect::<Vec<_>>(),
    });
    // Write a new file next to it, owner-only, then rename (never a half-written file).
    let tmp = p.with_extension("json.tmp");
    let ok = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(v.to_string().as_bytes()));
    if ok.is_ok() {
        let _ = std::fs::rename(&tmp, p);
    }
}

/// prod8 (LITE_RESTORE_OWNER): (address, session) of the open tabs in strip order; a tab
/// no session owns has an empty session. A change forces the next update to write.
pub fn set_owners(owners: Vec<(String, String)>) {
    
    let owners: Vec<(String, String)> = owners.into_iter().filter(|(u, _)| keepable(u)).take(MAX_TABS).collect();
    S.with(|s| {
        let mut s = s.borrow_mut();
        if s.owners != owners {
            s.owners = owners;
            s.last.clear();
        }
    });
}

/// prod8 (LITE_RESTORE_OWNER): the owning session of each tab `init` returns, in the
/// same order (None: no session owned it). Read at start, before any tab exists.
pub fn owners(profile: Option<&Path>) -> Vec<Option<String>> {
    if !enabled() {
        return vec![];
    }
    profile
        .and_then(|p| std::fs::read_to_string(p.join("session.json")).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["tabs"].as_array().map(|a| a.iter()
            .filter(|t| t["uri"].as_str().map(keepable).unwrap_or(false))
            .take(MAX_TABS)
            .map(|t| t["owner"].as_str().filter(|o| !o.is_empty()).map(String::from))
            .collect()))
        .unwrap_or_default()
}

/// prod4: the addresses among the open tabs that show a form result.
pub fn set_posts(posts: Vec<String>) {
    S.with(|s| {
        let mut s = s.borrow_mut();
        if s.post != posts {
            s.post = posts;
            // Force the next update to write.
            s.last.clear();
        }
    });
}

/// The open tabs now (address, title), in strip order. Written only when it changed.
pub fn update(tabs: Vec<(String, String)>) {
    S.with(|s| {
        let mut s = s.borrow_mut();
        if s.done {
            return;
        }
        let tabs: Vec<(String, String)> = tabs.into_iter().filter(|(u, _)| keepable(u)).take(MAX_TABS).collect();
        // A title change alone is not worth a write unless the address list also changed.
        let same = s.last.len() == tabs.len() && s.last.iter().zip(tabs.iter()).all(|(a, b)| a.0 == b.0);
        let first = s.path.as_ref().map(|p| !p.exists()).unwrap_or(false);
        if same && !first {
            return;
        }
        if let Some(p) = s.path.clone() {
            write4(&p, &tabs, false, &s.post, &s.owners);
        }
        s.last = tabs;
    });
}

/// prod5 (fault 7e): lite was stopped from outside (SIGTERM: `systemctl stop`, logout,
/// shutdown). Not the person's choice to close their tabs, so the list now open is
/// written as an unclean exit and the next start reopens them asleep, as after a crash.
/// Later updates and `mark_clean` are ignored.
pub fn stopped_from_outside(tabs: Vec<(String, String)>) {
    S.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return };
        if s.done {
            return;
        }
        s.done = true;
        let tabs: Vec<(String, String)> = tabs.into_iter().filter(|(u, _)| keepable(u)).take(MAX_TABS).collect();
        if let Some(p) = s.path.clone() {
            write4(&p, &tabs, false, &s.post, &s.owners);
        }
    });
}

/// A clean quit: the last list, marked clean. Later updates are ignored.
pub fn mark_clean() {
    S.with(|s| {
        let mut s = s.borrow_mut();
        if s.done {
            return;
        }
        s.done = true;
        // prod4: after a clean quit nothing is reopened (unless LITE_RESTORE=always), so
        // the addresses are not kept either; with history off they are never kept.
        let keep = !crate::tabs::prod4("LITE_PROD4_SESSION") || (mode() == "always" && crate::history::enabled());
        if let Some(p) = s.path.clone() {
            if keep {
                write4(&p, &s.last, true, &s.post, &s.owners);
            } else {
                write4(&p, &[], true, &[], &[]);
            }
        }
    });
}
