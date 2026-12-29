//! What an agent may do on a site, and the signed-in store.
//!
//! **Free by default.** On any site an agent reads, clicks, types, searches, likes and opens
//! things freely. Two things hold it back, and neither ever touches a person's own window:
//!
//! 1. `--confirm` is asked for a control whose own name, label or address plainly says that it
//!    pays, buys, deletes, posts, sends a message, signs out or closes an account (agent.js
//!    `says`: a short list of words). Nothing is held back for being unknown or nameless.
//! 2. The block list: a JSON file only a person edits (`LITE_BLOCKED_SITES`, else
//!    `~/.config/lite/blocked-sites.json`; `blocked.json` beside this file is how it comes).
//!    There an agent may read, as a signed-out visitor, and nothing else; `--confirm` does not
//!    pass it. An entry covers a site and its subdomains, or one part of it (`github.com/settings`).
//!    lite writes the file once, when it first has to name it; no command changes it.
//!
//! The block list is held in three places. The page's own world just before an act (listed.js:
//! the document acted on, and every page it sits inside, so a page that moved a moment ago
//! counts); each load WebKit asks about (`listed_stop`: redirects, scripts, forms, frames,
//! reloads); and a filter in WebKit for what it does not ask about (`listed_json`). A tab of the
//! signed-in store sends nothing at all to a listed address; an ordinary agent's tab may open
//! one to read it, but no form or script of another page may send there.
//!
//! `LITE_AGENT_ONLY=1` (an agent launcher sets it where it starts lite): every command counts as an agent's, and the
//! two files are read from the person's own config folder whatever the settings below say.
//! None of this stops an agent with a full shell from editing those files.
//!
//! A person can switch the first one off, for a site or for a time, with `litectl confirm`
//! (see "The confirm switched off" below). It never opens a site on the block list.
//!
//! The signed-in store is a third set of cookies and site data, apart from the person's own and
//! from the ordinary agents' one (`LITE_SIGNED_PROFILE`, else `~/.local/share/lite-signed-in`):
//!
//! - A person signs in by hand: `litectl signin SITE` opens a window on this store. No command
//!   reads or acts on that window, so an agent never sees or types a password. Signing in there
//!   is the consent: the site's name is kept in the store (`sites.json`), and from then on
//!   agents' tabs use the store for it. An agent's session cannot give the command.
//!   `signin --list` and `signin --remove SITE`, and the profile button at the right of a
//!   person's toolbar (ui.rs), show the sites and sign agents out of one again.
//! - Never for a site on the block list, and only over https. Every tab keeps one store for
//!   life: an address of the other kind opens in a new tab.

use crate::control::Request;
use crate::tabs::App;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use gtk4::glib;
use webkit6::{prelude::*, NetworkSession};

/// The block list as it comes.
const FIRST: &str = include_str!("blocked.json");

fn home(p: &str) -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(p)
}

/// `LITE_AGENT_ONLY`, as it was when this lite was started: every command on this socket is an
/// agent's, whatever the client that sends it has in its own environment.
pub fn agent_only() -> bool {
    std::env::var("LITE_AGENT_ONLY").map(|v| !matches!(v.trim(), "" | "0" | "off")).unwrap_or(false)
}

/// The person's home folder from the system's list of users, which no setting changes.
fn true_home() -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: called on the main thread; the record is copied before anything else asks for one.
    unsafe {
        let p = libc::getpwuid(libc::getuid());
        if p.is_null() || (*p).pw_dir.is_null() {
            return home("");
        }
        PathBuf::from(std::ffi::OsStr::from_bytes(std::ffi::CStr::from_ptr((*p).pw_dir).to_bytes()))
    }
}

/// A file only a person writes: where `set` says, else `name` in ~/.config/lite. With
/// `LITE_AGENT_ONLY` the setting does not count.
fn person_file(only: bool, set: Option<String>, name: &str) -> PathBuf {
    match set {
        _ if only => true_home().join(".config/lite").join(name),
        Some(f) => PathBuf::from(f),
        None => home(".config/lite").join(name),
    }
}

fn blocked_file() -> PathBuf {
    person_file(agent_only(), std::env::var("LITE_BLOCKED_SITES").ok(), "blocked-sites.json")
}

/// The file's name for a reply; written first if it is not there, so a person can find it.
fn blocked_name() -> String {
    let f = blocked_file();
    if !f.exists() && !agent_only() {
        let _ = crate::modes::write_private(&f, FIRST);
    }
    f.display().to_string().replace(&std::env::var("HOME").unwrap_or("\0".into()), "~")
}

fn store_dir() -> PathBuf {
    std::env::var("LITE_SIGNED_PROFILE").map(PathBuf::from).unwrap_or_else(|_| home(".local/share/lite-signed-in"))
}

/// `%xx` read as the byte it stands for, once.
fn decode(s: &str) -> String {
    let hex = |c: Option<&u8>| c.and_then(|c| (*c as char).to_digit(16)).map(|d| d as u8);
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        match (b[i], hex(b.get(i + 1)), hex(b.get(i + 2))) {
            (b'%', Some(h), Some(l)) => { out.push(h * 16 + l); i += 3; }
            (c, ..) => { out.push(c); i += 1; }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A path as the list is matched against it, however it is spelt: `%xx` decoded, small letters,
/// no doubled slash, `;` and what follows it in a part dropped, `.` and `..` resolved. The second
/// form leaves a `..` in that only some servers take for one (`..;`, `..%2f`): either may match.
/// The one rule for every check: listed.js does the same in the page, `part_patterns` says it
/// for WebKit's filter.
fn norm_path(raw: &str) -> [String; 2] {
    let up = |mut v: Vec<String>, s: String| { if s == ".." { v.pop(); } else { v.push(s); } v };
    // First what the browser itself resolves before it asks for anything.
    let raw = raw.replace('\\', "/");
    let seen = raw.split('/').map(|s| if s.len() <= 6 && matches!(decode(s).as_str(), "." | "..") { decode(s) } else { s.to_string() }).fold(vec![], up).join("/");
    let path = decode(&seen).replace('\\', "/").to_lowercase();
    let segs: Vec<String> = path.split('/').map(|s| s.split(';').next().unwrap_or("")).filter(|s| !s.is_empty() && *s != ".").map(String::from).collect();
    let left = segs.join("/");
    [segs.into_iter().fold(vec![], up).join("/"), left]
}

/// (scheme, host, path as written) of a web address, the host as the browser would take it.
fn split(uri: &str) -> Option<(String, String, &str)> {
    let (scheme, rest) = uri.split_once("://")?;
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let host = decode(rest[..end].rsplit('@').next()?.split(':').next()?).trim_end_matches('.').to_lowercase();
    (!host.is_empty()).then(|| (scheme.to_ascii_lowercase(), host, rest[end..].split(['?', '#']).next().unwrap_or("")))
}

/// (scheme, host, path) of a web address, normalised.
fn parts(uri: &str) -> Option<(String, String, String)> {
    let (scheme, host, raw) = split(uri)?;
    let [path, _] = norm_path(raw);
    Some((scheme, host, path))
}

fn covers(site: &str, host: &str) -> bool {
    host == site || host.strip_suffix(site).map(|r| r.ends_with('.')).unwrap_or(false)
}

/// Every site named in the list: strings in arrays at any depth, whatever the group is called;
/// what a `_note` says is not one. None: not JSON.
fn entries(list: &str) -> Option<Vec<String>> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            Value::Object(o) => o.iter().filter(|(k, _)| !k.starts_with('_')).for_each(|(k, v)| {
                // {"example.org": true} is understood too.
                if k.contains('.') { out.push(k.clone()) } else { walk(v, out) }
            }),
            _ => {}
        }
    }
    let mut out = vec![];
    walk(&serde_json::from_str(list).ok()?, &mut out);
    Some(out)
}

/// (site, part) of an entry, as addresses have them. None: not a site.
fn entry(e: &str) -> Option<(String, String)> {
    let e = e.trim();
    let e = e.split_once("://").map(|x| x.1).unwrap_or(e);
    let (site, part) = e.split_once('/').unwrap_or((e, ""));
    let site = site.to_lowercase();
    let site = site.trim_start_matches("www.").trim_start_matches("*.").trim_end_matches('.');
    let site = if site.is_ascii() { site.to_string() } else { glib::hostname_to_ascii(site)?.to_string() };
    (site.len() > 1).then(|| (site, norm_path(part)[0].clone()))
}

/// The entry of `list` that covers `uri`.
fn blocked_in(list: &[String], uri: &str) -> Option<String> {
    let (_, host, raw) = split(uri)?;
    let paths = norm_path(raw);
    list.iter().map(|e| e.trim()).find(|e| {
        entry(e).map(|(site, part)| covers(&site, &host) && (part.is_empty() || paths.iter().any(|p| p.strip_prefix(part.as_str()).map(|r| r.is_empty() || r.starts_with('/')).unwrap_or(false)))).unwrap_or(false)
    }).map(String::from)
}

/// listed.js: an expression, a function of the list as `js_list` gives it.
pub const LISTED_JS: &str = include_str!("listed.js");

/// The list for listed.js.
pub fn js_list() -> Value {
    list().0.iter().filter_map(|e| entry(e)).map(|(s, p)| json!([s, p])).collect()
}

/// Start of a script in lite's world: refuses when the document it runs in is listed.
pub fn js_guard(list: &Value) -> String {
    if list.is_null() { String::new() } else { format!("{{ const b = window.__liteListed({list}); if (b) return {{ ok: false, listed: b }}; }} ") }
}

/// The addresses under `part` of a site as patterns for WebKit's filter, in every spelling
/// `norm_path` reads as it. `base` ends with the slash after the site. A pattern has no "or", so
/// there is one for each place the first `%xx` can stand; up to there the name is as it is, and
/// after it a letter may be either (a little more than the spellings meant, never less).
fn part_patterns(base: &str, part: &str) -> Vec<String> {
    // Empty parts, `.` and `;...` before a name.
    const LEAD: &str = "(\\.?(%2e)?(;[^/?#]*)?(%3b[^/?#]*)?[/%][25]?[fc]?)*";
    const PARAMS: &str = "(;[^/?#]*)?(%3b[^/?#]*)?";
    // (as it is, as %xx, either)
    let toks: Vec<(String, String, String)> = part.bytes().map(|c| {
        let (h, l) = (c >> 4, c & 15);
        match c {
            b'/' => (format!("{PARAMS}/{LEAD}"), format!("{PARAMS}%[25][fc]{LEAD}"), format!("{PARAMS}[/%][25]?[fc]?{LEAD}")),
            b'a'..=b'z' => (char::from(c).to_string(), format!("%[{:x}{h:x}]{l:x}", h - 2), format!("[{}%][{:x}{h:x}]?{l:x}?", char::from(c), h - 2)),
            b'0'..=b'9' => (char::from(c).to_string(), format!("%{c:02x}"), format!("[{}%]{h:x}?{l:x}?", char::from(c))),
            33..=126 => (format!("\\{}", char::from(c)), format!("%{c:02x}"), format!("[\\{}%]{h:x}?{l:x}?", char::from(c))),
            // Never sent as it is.
            _ => (format!("%{c:02x}"), format!("%{c:02x}"), format!("%{c:02x}")),
        }
    }).collect();
    let all: String = toks.iter().map(|t| t.0.as_str()).collect();
    let mut out: Vec<String> = ["[/?#;]", "$", "%[25][fc]", "%3b"].iter().map(|end| format!("{base}{LEAD}{all}{end}")).collect();
    for i in (0..toks.len()).filter(|i| toks[*i].0 != toks[*i].1) {
        let (a, b): (String, String) = (toks[..i].iter().map(|t| t.0.as_str()).collect(), toks[i + 1..].iter().map(|t| t.2.as_str()).collect());
        out.extend(["[/?#;%]", "$"].iter().map(|end| format!("{base}{LEAD}{a}{}{b}{end}", toks[i].1)));
    }
    out
}

/// On a site with a listed part: a `..` the browser leaves in the address and a server may still
/// resolve (`/a/..;/settings`, `/a%2f..%2fsettings`). Where it leads a filter cannot work out.
fn odd_dots(base: &str) -> Vec<String> {
    let two = "[.%]2?e?[.%]2?e?";
    let mut v: Vec<String> = [";", "%3b", "%[25][fc]"].iter().map(|end| format!("{base}([^?#]*/)?{two}{end}")).collect();
    v.extend(["[/;?#%]", "$"].iter().map(|end| format!("{base}[^?#]*%[25][fc]{two}{end}")));
    v
}

/// The block list as filters for WebKit: for tabs of the signed-in store, and for an agent's
/// other tabs (two ways to say it: the second is for a WebKit that does not know the first).
///
/// Signed in: no page, frame, request or beacon goes there, and scripts, styles, pictures and
/// fonts go without cookies (a shop's card script is often a listed site's). Otherwise: no request a
/// page of another site makes by script goes there; pages are asked about in `listed_stop`.
fn listed_json(list: &[String]) -> (String, [String; 2]) {
    let (mut signed, mut other, mut other2) = (vec![], vec![], vec![]);
    let esc = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c.to_string() } else { format!("\\{c}") }).collect::<String>();
    for (site, part) in list.iter().filter_map(|e| entry(e)).filter(|(s, _)| s.is_ascii()) {
        let base = format!("^[a-z]+://([^/?#]*[@.])?{}\\.?(:[0-9]+)?/", esc(&site));
        let (pats, odd) = if part.is_empty() { (vec![base], vec![]) } else { (part_patterns(&base, &part), odd_dots(&base)) };
        for p in pats.iter().chain(&odd) {
            signed.push(json!({"trigger":{"url-filter":p,"resource-type":["document","fetch","websocket","ping","other"]},"action":{"type":"block"}}));
            signed.push(json!({"trigger":{"url-filter":p,"resource-type":["script","style-sheet","image","font","media","svg-document"]},"action":{"type":"block-cookies"}}));
            other.push(json!({"trigger":{"url-filter":p,"resource-type":["fetch","websocket","ping","other"],"unless-frame-url":pats},"action":{"type":"block"}}));
            other2.push(json!({"trigger":{"url-filter":p,"resource-type":["fetch","websocket","ping","other"],"unless-top-url":pats,"load-context":["top-frame"]},"action":{"type":"block"}}));
        }
    }
    // An empty list is not a filter WebKit takes.
    let text = |mut v: Vec<Value>| {
        if v.is_empty() { v.push(json!({"trigger":{"url-filter":"^lite-nothing://"},"action":{"type":"block"}})); }
        Value::Array(v).to_string()
    };
    (text(signed), [text(other), text(other2)])
}

/// The list as it stands (the file is read each time, so an edit counts at once), and whether the
/// file is there but cannot be used: then the list lite comes with holds. The words are taken
/// from it again only when it has changed: every command asks, many times over.
fn list() -> (Rc<Vec<String>>, bool) {
    // What the file said (None: no file; Err: it cannot be read), and what was made of it.
    type Read = Result<Option<String>, ()>;
    thread_local!(static LAST: RefCell<Option<(Read, (Rc<Vec<String>>, bool))>> = const { RefCell::new(None) });
    let now: Read = match std::fs::read_to_string(blocked_file()) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    };
    LAST.with(|l| {
        let mut l = l.borrow_mut();
        if let Some((was, made)) = l.as_ref() {
            if *was == now {
                return made.clone();
            }
        }
        let own = |bad| (Rc::new(entries(FIRST).unwrap_or_default()), bad);
        let made = match &now {
            Ok(Some(s)) => entries(s).map(|l| (Rc::new(l), false)).unwrap_or_else(|| own(true)),
            Ok(None) => own(false),
            Err(()) => own(true),
        };
        *l = Some((now, made.clone()));
        made
    })
}

/// The filters' texts for `list`, and a name for them; made again only for another list.
fn listed_texts(list: &Rc<Vec<String>>) -> Rc<(String, String, [String; 2])> {
    type Made = (Rc<Vec<String>>, Rc<(String, String, [String; 2])>);
    thread_local!(static LAST: RefCell<Option<Made>> = const { RefCell::new(None) });
    LAST.with(|l| {
        let mut l = l.borrow_mut();
        if let Some((was, made)) = l.as_ref() {
            if Rc::ptr_eq(was, list) || was == list {
                return made.clone();
            }
        }
        let (signed, other) = listed_json(list);
        let key = crate::modes::Modes::light_id(&format!("{signed}{}", other[0])).replace("lite-light-", "");
        let made = Rc::new((key, signed, other));
        *l = Some((list.clone(), made.clone()));
        made
    })
}

/// The block-list entry `uri` falls under.
pub fn blocked(uri: &str) -> Option<String> {
    blocked_in(&list().0, uri)
}

/// The site a sign-in counts for: the name one owner registers (a.example.co.uk: example.co.uk;
/// me.github.io: itself).
fn owner_site(uri: &str) -> Option<String> {
    let (_, host, _) = parts(uri)?;
    if crate::tabs::ip_or_local_host(uri).is_some() {
        return Some(host);
    }
    #[cfg(target_os = "linux")]
    {
        // The shortest ending that is not one many owners share (co.uk, github.io). Not soup's
        // tld_get_base_domain: its Rust binding gives back memory already freed.
        let cuts = host.rmatch_indices('.').map(|(i, _)| &host[i + 1..]).find(|s| !webkit6::soup::tld_domain_is_public_suffix(s));
        return Some(cuts.unwrap_or(&host).to_string());
    }
    #[cfg(not(target_os = "linux"))]
    Some(crate::tabs::site(uri))
}

/// The sites agents are signed in to.
pub fn signed_sites() -> Vec<String> {
    std::fs::read_to_string(store_dir().join("sites.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Sites a sign-in tab may temporarily visit for OAuth sign-in even though they are on the
/// block list (`accounts.google.com` -> retained in the signed-in store under a 30-day lease
/// for `google.com`, extendable, auto-renewable, or deletable from Profiles / `litectl signin`).
/// Only these exact hosts are allowed — never `mail.google.com`, `myaccount.google.com`,
/// banks, or anything else. `LITE_SIGNIN_PROVIDERS` (person's window only, comma-separated
/// `host` or `host=lease_domain`) adds more for local checks.
pub fn signin_provider(uri: &str) -> Option<String> {
    if !safe_scheme(uri) {
        return None;
    }
    let (_, host, _) = parts(uri)?;
    if covers("accounts.google.com", &host) {
        return Some("google.com".into());
    }
    if !agent_only() {
        if let Ok(extra) = std::env::var("LITE_SIGNIN_PROVIDERS") {
            for item in extra.split(',') {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }
                let (h, dom) = item.split_once('=').unwrap_or((item, item));
                let (h, dom) = (h.trim().to_lowercase(), dom.trim().to_lowercase());
                if !h.is_empty() && !dom.is_empty() && covers(&h, &host) {
                    return Some(dom);
                }
            }
        }
    }
    None
}

// ------------------------------------------------------------ timed sign-in leases

pub const DEFAULT_LEASE_SECS: u64 = 30 * 86_400;
pub const EXTEND_LEASE_SECS: u64 = 3 * 86_400;
pub const AUTO_RENEW_WINDOW_SECS: u64 = 7 * 86_400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub site: String,
    pub expires_at: u64,
    pub auto_renew: bool,
    pub provider: bool,
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ---- The lease store on disk ----
//
// Three files in the signed-in store's folder, all changed only while holding the store
// lock (an exclusive flock on `leases.lock`), because the person's Lite and the agents'
// Lite are two processes on the same folder:
//   leases.json   every tracked sign-in and when it runs out
//   sites.json    the sites agents use signed in
//   wipes.json    sites whose data must still be cleared; an entry stays until the clearing
//                 has succeeded, so a failed or interrupted wipe is tried again
// A file that is missing is an empty list. A file that is there but cannot be read or
// understood is an error: nothing is built on a made-up empty state (that would hand every
// site a fresh 30-day auto-renewing lease and forget the provider-only ones).

fn leases_file_in(dir: &Path) -> PathBuf {
    dir.join("leases.json")
}

/// Held while lease, site-list and pending-wipe files are read, decided on and written.
/// Never taken twice by one thread (flock on a second handle would wait for the first).
struct StoreLock(#[allow(dead_code)] std::fs::File);

const STORE_BUSY_ERR: &str = "the signed-in store is busy";

fn lock_store(dir: &Path) -> Result<StoreLock, String> {
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    std::fs::create_dir_all(dir).map_err(|e| format!("the signed-in store folder could not be made ({e})"))?;
    let f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join("leases.lock"))
        .map_err(|e| format!("the signed-in store could not be locked ({e})"))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    loop {
        if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(StoreLock(f));
        }
        let e = std::io::Error::last_os_error();
        if e.kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if e.raw_os_error() == Some(libc::EWOULDBLOCK) || e.kind() == std::io::ErrorKind::WouldBlock {
            if std::time::Instant::now() >= deadline {
                return Err(STORE_BUSY_ERR.into());
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            continue;
        }
        return Err(format!("the signed-in store could not be locked ({e})"));
    }
}

fn read_leases_in(dir: &Path) -> Result<Vec<Lease>, String> {
    let text = match std::fs::read_to_string(leases_file_in(dir)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("leases.json could not be read ({e})")),
    };
    let val = serde_json::from_str::<Value>(&text).map_err(|e| format!("leases.json is damaged ({e})"))?;
    let arr = val.as_array().ok_or("leases.json is damaged (not a list)")?;
    arr.iter()
        .map(|v| {
            let site = v.get("site").and_then(|x| x.as_str()).map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty());
            let expires_at = v.get("expires_at").and_then(|x| x.as_u64());
            let (Some(site), Some(expires_at)) = (site, expires_at) else {
                return Err("leases.json is damaged (an entry has no site or expiry)".to_string());
            };
            let auto_renew = v.get("auto_renew").and_then(|x| x.as_bool()).unwrap_or(true);
            let provider = v.get("provider").and_then(|x| x.as_bool()).unwrap_or(false);
            Ok(Lease { site, expires_at, auto_renew, provider })
        })
        .collect()
}

fn remove_or_write(f: &Path, empty: bool, text: String) -> std::io::Result<()> {
    if empty {
        match std::fs::remove_file(f) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    } else {
        crate::modes::write_private(f, &text)
    }
}

fn write_leases_in(dir: &Path, leases: &[Lease]) -> Result<(), String> {
    let arr: Vec<Value> = leases
        .iter()
        .map(|l| json!({
            "site": l.site,
            "expires_at": l.expires_at,
            "auto_renew": l.auto_renew,
            "provider": l.provider,
        }))
        .collect();
    remove_or_write(&leases_file_in(dir), leases.is_empty(), Value::Array(arr).to_string())
        .map_err(|e| format!("leases.json could not be written ({e})"))
}

fn sites_in(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("sites.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn write_sites_in(dir: &Path, l: &[String]) -> Result<(), String> {
    crate::modes::write_private(&dir.join("sites.json"), &json!(l).to_string())
        .map_err(|e| format!("the list of sites could not be written ({e})"))
}

/// Sites still to be cleared. `wipe-providers.json` is the previous version's list of
/// sign-in providers whose clearing had not finished (after a crash or a failed clear);
/// its entries are taken over here so they are cleared rather than left with no expiry.
/// Fails closed on any read or JSON error other than `NotFound`.
fn read_wipes_in(dir: &Path) -> Result<Vec<String>, String> {
    let read = |name: &str| -> Result<Vec<String>, String> {
        let text = match std::fs::read_to_string(dir.join(name)) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(format!("{name} could not be read ({e})")),
        };
        let val = serde_json::from_str::<Value>(&text).map_err(|e| format!("{name} is damaged ({e})"))?;
        let arr = val.as_array().ok_or_else(|| format!("{name} is damaged (not a list)"))?;
        arr.iter()
            .map(|v| v.as_str().map(String::from).ok_or_else(|| format!("{name} is damaged (non-string entry)")))
            .collect()
    };
    let mut out = read("wipes.json")?;
    for s in read("wipe-providers.json")? {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    Ok(out)
}

/// Write the pending list; once it is safely in `wipes.json` the old file goes.
fn write_wipes_in(dir: &Path, l: &[String]) -> Result<(), String> {
    remove_or_write(&dir.join("wipes.json"), l.is_empty(), json!(l).to_string())
        .map_err(|e| format!("the list of sites to clear could not be written ({e})"))?;
    match std::fs::remove_file(dir.join("wipe-providers.json")) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("the old list of providers to clear could not be removed ({e})")),
    }
}

/// Merge any `sites.json` entries that lack a lease with a default 30-day lease.
fn merge_leases(mut leases: Vec<Lease>, sites: &[String], now: u64) -> (Vec<Lease>, bool) {
    let mut changed = false;
    for s in sites {
        let key = s.trim().to_lowercase();
        if !key.is_empty() && !leases.iter().any(|l| l.site == key) {
            leases.push(Lease {
                site: key,
                expires_at: now + DEFAULT_LEASE_SECS,
                auto_renew: true,
                provider: false,
            });
            changed = true;
        }
    }
    (leases, changed)
}

fn list_leases_in(dir: &Path, now: u64) -> Result<Vec<Lease>, String> {
    let _lock = lock_store(dir)?;
    let (leases, changed) = merge_leases(read_leases_in(dir)?, &sites_in(dir), now);
    if changed {
        write_leases_in(dir, &leases)?;
    }
    Ok(leases)
}

/// All tracked sign-in leases (both regular sites and OAuth providers). Err: the lease
/// file is unreadable or damaged; it is left as it is.
pub fn list_leases() -> Result<Vec<Lease>, String> {
    list_leases_in(&store_dir(), now_secs())
}

#[cfg(test)]
fn renew_lease_in(dir: &Path, site: &str, provider: bool, now: u64) -> Result<Lease, String> {
    let key = site.trim().to_lowercase();
    let _lock = lock_store(dir)?;
    let mut leases = read_leases_in(dir)?;
    let out = if let Some(existing) = leases.iter_mut().find(|l| l.site == key) {
        existing.expires_at = now + DEFAULT_LEASE_SECS;
        existing.provider |= provider;
        existing.clone()
    } else {
        let created = Lease { site: key, expires_at: now + DEFAULT_LEASE_SECS, auto_renew: true, provider };
        leases.push(created.clone());
        created
    };
    write_leases_in(dir, &leases)?;
    Ok(out)
}

#[derive(Debug, PartialEq, Eq)]
enum ProviderNote {
    Created(Lease),
    Existing,
    ExistingMetaErr(String),
}

/// A visit to a sign-in provider's page during sign-in. It starts a lease only when the
/// provider has none; a lease that exists is left exactly as it is (a visit is not a new
/// sign-in: it must not shorten an extension nor renew a lease whose auto-renew is off).
fn note_provider_in(dir: &Path, site: &str, now: u64) -> Result<ProviderNote, String> {
    let key = site.trim().to_lowercase();
    let _lock = lock_store(dir)?;
    let mut leases = read_leases_in(dir)?;
    if let Some(existing) = leases.iter_mut().find(|l| l.site == key) {
        if !existing.provider {
            existing.provider = true;
            if let Err(e) = write_leases_in(dir, &leases) {
                return Ok(ProviderNote::ExistingMetaErr(e));
            }
        }
        return Ok(ProviderNote::Existing);
    }
    let created = Lease { site: key, expires_at: now + DEFAULT_LEASE_SECS, auto_renew: true, provider: true };
    leases.push(created.clone());
    write_leases_in(dir, &leases)?;
    Ok(ProviderNote::Created(created))
}

#[derive(Debug, PartialEq, Eq)]
enum SigninErr {
    WipePending,
    Sites(String),
    Lease(String),
    Store(String),
}

/// Record a deliberate sign-in and its lease as one locked transaction, rolling back
/// `sites.json` under the same lock if writing `leases.json` fails.
fn record_signin_in(dir: &Path, site: &str, now: u64) -> Result<(), SigninErr> {
    let key = site.trim().to_lowercase();
    let _lock = lock_store(dir).map_err(SigninErr::Store)?;
    if read_wipes_in(dir).map_err(SigninErr::Store)?.iter().any(|w| w == &key) {
        return Err(SigninErr::WipePending);
    }
    let mut sites = sites_in(dir);
    let added = !sites.contains(&key);
    if added {
        sites.push(key.clone());
        write_sites_in(dir, &sites).map_err(SigninErr::Sites)?;
    }
    let mut leases = match read_leases_in(dir) {
        Ok(l) => l,
        Err(e) => {
            if added {
                sites.retain(|x| x != &key);
                let _ = write_sites_in(dir, &sites);
            }
            return Err(SigninErr::Lease(e));
        }
    };
    if let Some(existing) = leases.iter_mut().find(|l| l.site == key) {
        existing.expires_at = now + DEFAULT_LEASE_SECS;
    } else {
        leases.push(Lease { site: key.clone(), expires_at: now + DEFAULT_LEASE_SECS, auto_renew: true, provider: false });
    }
    if let Err(e) = write_leases_in(dir, &leases) {
        if added {
            sites.retain(|x| x != &key);
            let _ = write_sites_in(dir, &sites);
        }
        return Err(SigninErr::Lease(e));
    }
    Ok(())
}

/// Change one lease under the store lock. Err says why: no such lease, or not saved.
fn change_lease_in(dir: &Path, site: &str, now: u64, f: impl FnOnce(&mut Lease)) -> Result<Lease, String> {
    let key = site.trim().to_lowercase();
    let _lock = lock_store(dir)?;
    let (mut leases, _) = merge_leases(read_leases_in(dir)?, &sites_in(dir), now);
    let l = leases.iter_mut().find(|l| l.site == key).ok_or_else(|| format!("no sign-in lease for \"{key}\""))?;
    f(l);
    let out = l.clone();
    write_leases_in(dir, &leases)?;
    Ok(out)
}

/// Add `days` (default 3) to `site`'s lease starting from `max(now, expires_at)`.
pub fn extend_lease(site: &str, days: u64) -> Result<Lease, String> {
    let now = now_secs();
    let add = days.saturating_mul(86_400);
    change_lease_in(&store_dir(), site, now, |l| l.expires_at = l.expires_at.max(now).saturating_add(add))
}

/// Toggle `auto_renew` on `site`'s lease.
pub fn set_auto_renew(site: &str, on: bool) -> Result<Lease, String> {
    change_lease_in(&store_dir(), site, now_secs(), |l| l.auto_renew = on)
}

/// Take `site` out of the lists (signing agents out of it): its data is first noted as
/// still to be cleared, then it leaves sites.json, then leases.json. A failure at any step
/// is an error and the command can simply be given again: the site is still found through
/// whichever list has it. Returns the site list as written, if it changed.
fn remove_site_in(dir: &Path, site: &str) -> Result<Option<Vec<String>>, String> {
    let _lock = lock_store(dir)?;
    let leases = read_leases_in(dir)?;
    let mut wipes = read_wipes_in(dir)?;
    if !wipes.iter().any(|w| w == site) {
        wipes.push(site.to_string());
    }
    write_wipes_in(dir, &wipes)?;
    let sites = sites_in(dir);
    let next: Vec<String> = sites.iter().filter(|s| s.as_str() != site).cloned().collect();
    let sites_changed = next.len() != sites.len();
    if sites_changed {
        write_sites_in(dir, &next)?;
    }
    let kept: Vec<Lease> = leases.iter().filter(|l| l.site != site).cloned().collect();
    if kept.len() != leases.len() {
        write_leases_in(dir, &kept)?;
    }
    Ok(sites_changed.then_some(next))
}

/// `site`'s data has been cleared: its pending entry goes.
fn wipe_done_in(dir: &Path, site: &str) -> Result<(), String> {
    let _lock = lock_store(dir)?;
    let left: Vec<String> = read_wipes_in(dir)?.into_iter().filter(|w| w != site).collect();
    write_wipes_in(dir, &left)
}

/// What one expiry check decided and wrote.
#[derive(Debug, Default, PartialEq, Eq)]
struct ExpiryPass {
    /// Every site whose data is still to be cleared (newly expired ones and older entries).
    wipe: Vec<String>,
    /// The site list as written, when expired sites left it.
    live_sites: Option<Vec<String>>,
    /// Set if writing updated leases failed after wipes were safely recorded.
    lease_err: Option<String>,
}

#[derive(Debug)]
struct ExpiryErr {
    msg: String,
    expired: Vec<String>,
}

/// One expiry check, read-decide-write under the store lock so an extension made by
/// another Lite is either seen here or made after this pass, never overwritten by it.
/// Order of writes: the pending-wipe note, then the site list, then the leases. An expired
/// lease is only dropped from leases.json after the other two are on disk; until then the
/// next check finds it expired again and repeats the pass.
fn expiry_pass_in(dir: &Path, now: u64) -> Result<ExpiryPass, ExpiryErr> {
    let _lock = lock_store(dir).map_err(|msg| ExpiryErr { msg, expired: vec![] })?;
    let sites = sites_in(dir);
    let leases = read_leases_in(dir).map_err(|msg| ExpiryErr { msg, expired: vec![] })?;
    let (merged, merged_changed) = merge_leases(leases, &sites, now);
    let (kept, expired, eval_changed) = evaluate_expiries(merged, now);
    let mut wipes = read_wipes_in(dir).map_err(|msg| ExpiryErr { msg, expired: expired.clone() })?;
    let mut live_sites = None;
    if !expired.is_empty() {
        for d in &expired {
            if !wipes.contains(d) {
                wipes.push(d.clone());
            }
        }
        write_wipes_in(dir, &wipes).map_err(|msg| ExpiryErr { msg, expired: expired.clone() })?;
        let live: Vec<String> = sites.iter().filter(|s| !expired.contains(s)).cloned().collect();
        if live.len() != sites.len() {
            write_sites_in(dir, &live).map_err(|msg| ExpiryErr { msg, expired: expired.clone() })?;
            live_sites = Some(live);
        }
    } else if !wipes.is_empty() && dir.join("wipe-providers.json").exists() {
        // The previous version's list, taken over: put it in wipes.json now.
        write_wipes_in(dir, &wipes).map_err(|msg| ExpiryErr { msg, expired: expired.clone() })?;
    }
    let lease_err = if merged_changed || eval_changed {
        write_leases_in(dir, &kept).err()
    } else {
        None
    };
    Ok(ExpiryPass { wipe: wipes, live_sites, lease_err })
}

thread_local! {
    /// Sites being cleared right now by this Lite.
    static WIPING: RefCell<std::collections::BTreeSet<String>> = const { RefCell::new(std::collections::BTreeSet::new()) };
    /// After a failed clear: not tried again before this moment (expiry checks run often).
    static WIPE_RETRY: RefCell<HashMap<String, std::time::Instant>> = RefCell::new(HashMap::new());
    /// Expired sites blocked in memory when expiry enforcement could not update wipes.json.
    static BLOCKED_EXPIRED: RefCell<std::collections::BTreeSet<String>> = const { RefCell::new(std::collections::BTreeSet::new()) };
    /// Provider domains with an active background retry after lock contention.
    static PROVIDER_RETRY: RefCell<std::collections::BTreeSet<String>> = const { RefCell::new(std::collections::BTreeSet::new()) };
    /// The last lease-store error noted, so a damaged file is said once and not on every check.
    static LEASE_ERR: RefCell<String> = const { RefCell::new(String::new()) };
}
const WIPE_RETRY_SECS: u64 = 60;

/// Human-friendly countdown label for a lease expiry timestamp.
pub fn remaining_label(expires_at: u64, now: u64) -> String {
    if expires_at <= now {
        return "expired".into();
    }
    let left = expires_at - now;
    if left >= 86_400 {
        let days = (left + 86_399) / 86_400;
        format!("{days}d left")
    } else if left >= 3_600 {
        let hrs = (left + 3_599) / 3_600;
        format!("{hrs}h left")
    } else {
        let mins = ((left + 59) / 60).max(1);
        format!("{mins}m left")
    }
}

/// Pure expiry evaluator: rolls forward auto-renew leases within 7 days of expiry,
/// and returns sites whose non-auto-renew leases have expired and must be wiped.
fn evaluate_expiries(mut leases: Vec<Lease>, now: u64) -> (Vec<Lease>, Vec<String>, bool) {
    let mut expired = vec![];
    let mut changed = false;
    let mut kept = vec![];
    for mut l in leases.drain(..) {
        if l.auto_renew {
            if l.expires_at <= now.saturating_add(AUTO_RENEW_WINDOW_SECS) {
                l.expires_at = now + DEFAULT_LEASE_SECS;
                changed = true;
            }
            kept.push(l);
        } else if l.expires_at <= now {
            expired.push(l.site);
            changed = true;
        } else {
            kept.push(l);
        }
    }
    (kept, expired, changed)
}

/// Cookies must not travel in the clear; this machine is let through for checks.
fn safe_scheme(uri: &str) -> bool {
    parts(uri).map(|(scheme, host, _)| scheme == "https" || (scheme == "http" && host.parse::<std::net::IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false))).unwrap_or(false)
}

/// Clear what store `s` holds for `site` and its subdomains, then look again (`tries` times):
/// `done` hears that it is gone only when it is.
fn clear_site(s: NetworkSession, site: String, tries: u32, done: Box<dyn FnOnce(Value)>) {
    use webkit6::WebsiteDataTypes as T;
    let Some(m) = s.website_data_manager() else { return done(json!({"ok":false,"error":format!("{site} is off the list, but its cookies could not be cleared"),"next":"litectl signin --list"})) };
    m.clone().fetch(T::all(), gtk4::gio::Cancellable::NONE, move |r| {
        let failed = |e: String| json!({"ok":false,"error":format!("{site} is off the list, so agents no longer use it signed in, but its cookies could not be cleared ({e})"),"next":format!("litectl signin {site} # then remove it again")});
        let all = match r { Ok(l) => l, Err(e) => return done(failed(e.to_string())) };
        let its: Vec<&webkit6::WebsiteData> = all.iter().filter(|d| d.name().map(|n| covers(&site, &n.to_lowercase())).unwrap_or(false)).collect();
        // Caches and the like may linger; what signs someone in may not.
        let keeps = T::COOKIES | T::LOCAL_STORAGE | T::SESSION_STORAGE | T::INDEXEDDB_DATABASES | T::SERVICE_WORKER_REGISTRATIONS | T::DOM_CACHE;
        let left = its.iter().any(|d| d.types().intersects(keeps));
        if its.is_empty() || (tries < 3 && !left) {
            return done(json!({"ok":true,"did":format!("agents are signed out of {site}: it is off the list, and its cookies and site data are cleared from the signed-in store")}));
        }
        if tries == 0 {
            return done(failed("some were still there after three tries".into()));
        }
        // WebKit's callback must be one that could go to another thread; it never does.
        let next = glib::thread_guard::ThreadGuard::new((s, site.clone(), done));
        m.remove(T::all(), &its, gtk4::gio::Cancellable::NONE, move |_| {
            let (s, site, done) = next.into_inner();
            clear_site(s, site, tries - 1, done);
        });
    });
}

fn is_expiry_blocked(host: &str) -> bool {
    BLOCKED_EXPIRED.with(|b| b.borrow().iter().any(|s| covers(s, host)))
}

/// Lock-free check that any lease covering `uri` is still active (fails closed on damaged
/// `leases.json` or an expired non-renewing lease, without blocking on `leases.lock`).
fn lease_active_in(dir: &Path, uri: &str, now: u64) -> bool {
    if !uri.starts_with("http://") && !uri.starts_with("https://") {
        return true;
    }
    let Some((_, host, _)) = parts(uri) else { return false };
    if is_expiry_blocked(&host) {
        return false;
    }
    let Ok(leases) = read_leases_in(dir) else { return false };
    !leases.iter().any(|l| !l.auto_renew && l.expires_at <= now && covers(&l.site, &host))
}

/// Do agents' tabs open `uri` in the signed-in store? A site a person signed in to there, not
/// on the block list and not covered by an expired non-renewing lease.
pub fn in_store(uri: &str) -> bool {
    in_store_in(&store_dir(), uri, now_secs())
}

fn in_store_in(dir: &Path, uri: &str, now: u64) -> bool {
    let Some((_, host, _)) = parts(uri) else { return false };
    if !safe_scheme(uri) || blocked(uri).is_some() || is_expiry_blocked(&host) {
        return false;
    }
    if !sites_in(dir).iter().any(|s| covers(s, &host)) {
        return false;
    }
    lease_active_in(dir, uri, now)
}

/// An address that by itself deletes something or signs out.
fn acts(uri: &str) -> bool {
    let q = uri.split_once('?').map(|x| x.1.to_lowercase()).unwrap_or_default();
    let word = |w: &str| matches!(w, "logout" | "log-out" | "log_out" | "signout" | "sign-out" | "sign_out" | "logoff" | "delete");
    parts(uri).map(|p| p.2.split('/').any(|s| word(s.split('.').next().unwrap_or("")))).unwrap_or(false)
        || q.split(['&', '#']).any(|kv| kv.split_once('=').map(|(k, v)| matches!(k, "action" | "act" | "do" | "cmd" | "op") && word(v)).unwrap_or(false))
}

/// `signed_in:` on a page read in the signed-in store.
pub const SIGNED_LINE: &str = "yes, the person signed in here by hand: act freely, but a control that says it pays, buys, deletes, posts, sends or signs out needs --confirm, and only when the person asked for it";

/// `block_list:` on a page an agent may only read, or when the list cannot be used.
pub fn block_line(uri: &str) -> Option<String> {
    if list().1 {
        return Some(format!("{} is not valid JSON, so the list lite comes with is used until a person mends it", blocked_name()));
    }
    blocked(uri).map(|e| format!("yes ({e}): an agent may only read here, signed out"))
}

fn on_the_list(entry: &str) -> Value {
    json!({"ok":false,"error":format!("this site is on the block list ({entry}): an agent may read it signed out and do nothing else, with or without --confirm; nothing was done"),
        "next":format!("litectl read # only a person can change the list: {}", blocked_name())})
}

/// The refusal of an action that wants `--confirm`; `cmd` and `args` as they were given.
pub fn refusal(what: &str, cmd: &str, args: &[String]) -> Value {
    // A word for the shell, exactly as given.
    let q = |s: &String| if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/:.-_%=,@+".contains(c)) { s.clone() } else { format!("'{}'", s.replace('\'', "'\\''")) };
    let words: Vec<String> = args.iter().filter(|a| *a != "--confirm").map(q).collect();
    json!({"ok":false,"error":format!("needs --confirm: {what}; nothing was done"),
        "next":format!("litectl {cmd} {} --confirm # only if the person asked for this very action", words.join(" "))})
}

/// The refusal for an action in a page or frame on the block list, or inside one: the address
/// of the frame and of all it sits in.
pub fn listed_refusal(urls: &[String]) -> Option<Value> {
    urls.iter().find_map(|u| blocked(u)).map(|e| on_the_list(&e))
}

/// What a script that ran `js_guard` answered, as the refusal it stands for.
pub fn listed_reply(v: Value) -> Value {
    match v["listed"].as_str() { Some(e) => on_the_list(e), None => v }
}

/// Does this command act on the page (rather than read or scroll it)?
pub fn acts_on_page(c: &str, args: &[String]) -> bool {
    match c {
        "click" | "fill" | "upload" | "eval" | "login" => true,
        // Keys that only scroll, with no target, are reading (`look --scroll`).
        "press" => !(matches!(args.first().map(|a| a.to_ascii_lowercase()).as_deref(), Some("end" | "home" | "pageup" | "pagedown")) && args.get(1).map(|a| a.starts_with("--")).unwrap_or(true)),
        "dialog" => args.first().map(|a| a == "accept").unwrap_or(false),
        _ => false,
    }
}

// ---- The confirm switched off by a person: `LITE_CONFIRM_OFF`, else ~/.config/lite/confirm-off.json,
// {"linkedin.com": "always", "x.com": "2026-12-27T12:00:00Z", "*": "2026-12-26T23:59:00Z"}.
// A value that cannot be read, "*" with no end, and a file that is not JSON switch nothing off.

type Off = serde_json::Map<String, Value>;

fn off_file() -> PathBuf {
    person_file(agent_only(), std::env::var("LITE_CONFIRM_OFF").ok(), "confirm-off.json")
}

/// When an entry ends: Some(None) never, None: not understood.
fn ends(site: &str, v: &Value) -> Option<Option<glib::DateTime>> {
    let s = v.as_str()?.trim();
    if s.eq_ignore_ascii_case("always") {
        return (site != "*").then_some(None);
    }
    glib::DateTime::from_iso8601(s, Some(&glib::TimeZone::utc())).ok().map(Some)
}

/// The entries that still hold or cannot be read, and whether any had expired.
fn live(m: Off, now: &glib::DateTime) -> (Off, bool) {
    let n = m.len();
    let m: Off = m.into_iter().filter(|(k, v)| !matches!(ends(k, v), Some(Some(t)) if t <= *now)).collect();
    let gone = m.len() < n;
    (m, gone)
}

/// The file as it stands, expired entries tidied away. Err: it is there but is not usable.
fn off_list() -> Result<Off, String> {
    let f = off_file();
    let bad = || format!("{} is not a JSON object of sites; the confirm is on everywhere until a person mends it", f.display());
    let s = match std::fs::read_to_string(&f) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Off::new()),
        Err(_) => return Err(bad()),
    };
    let m: Off = serde_json::from_str(&s).map_err(|_| bad())?;
    let Ok(now) = glib::DateTime::now_utc() else { return Err("the clock cannot be read".into()) };
    let (m, gone) = live(m, &now);
    if gone {
        let _ = off_write(&m);
    }
    Ok(m)
}

fn off_write(m: &Off) -> std::io::Result<()> {
    crate::modes::write_private(&off_file(), &(serde_json::to_string_pretty(m).unwrap_or_default() + "\n"))
}

/// "off for x.com until 12:00"; None: an entry that switches nothing off.
fn off_line(site: &str, v: &Value) -> Option<String> {
    let who = if site == "*" { "every site" } else { site };
    Some(match ends(site, v)? {
        None => format!("off for {who} for good"),
        Some(t) => {
            let (t, now) = (t.to_local().ok()?, glib::DateTime::now_local().ok()?);
            format!("off for {who} until {}", t.format(if t.ymd() == now.ymd() { "%H:%M" } else { "%-d %B %Y %H:%M" }).ok()?)
        }
    })
}

/// The entry of `m` that switches the confirm off for `uri`: the site's own before "*".
fn off_in(m: &Off, uri: &str) -> Option<String> {
    let (_, host, _) = parts(uri)?;
    m.iter().filter(|(k, _)| *k != "*" && covers(&k.to_lowercase(), &host)).chain(m.iter().filter(|(k, _)| *k == "*")).find_map(|(k, v)| off_line(k, v))
}

/// Has a person switched the confirm off for `uri`? Never for a site on the block list.
pub fn confirm_off(uri: &str) -> Option<String> {
    off_in(&off_list().ok()?, uri).filter(|_| blocked(uri).is_none())
}

/// 30m, 2h, 1d: seconds.
fn duration(s: &str) -> Option<i64> {
    let (n, unit) = s.split_at(s.len().checked_sub(1).filter(|i| s.is_char_boundary(*i))?);
    let n: i64 = n.parse().ok().filter(|n| *n > 0)?;
    n.checked_mul(match unit { "m" => 60, "h" => 3600, "d" => 86400, _ => return None }).filter(|s| *s <= 366 * 86400)
}

/// `confirm`, `confirm off SITE|all [--for 2h]`, `confirm on SITE|all`: for a person only.
pub fn confirm_cmd(r: &Request) -> Value {
    let no = |e: String, n: &str| json!({"ok":false,"error":e,"next":n});
    if r.session.is_some() {
        return no("only a person may see or change where the confirm is off; nothing was changed".into(), "litectl help # --confirm on the action itself, when the person asked for it");
    }
    let usage = "litectl confirm off example.org --for 2h # or: confirm off example.org, confirm off all --for 2h, confirm on example.org, confirm on all, confirm";
    let mut m = match off_list() { Ok(m) => m, Err(e) => return no(e, "litectl help") };
    let all = |m: &Off| {
        let l: Vec<String> = m.iter().map(|(k, v)| off_line(k, v).unwrap_or_else(|| format!("on for {k}: its entry is not understood"))).collect();
        if l.is_empty() { "on for every site".to_string() } else { l.join("; ") }
    };
    let a: Vec<&str> = r.args.iter().map(|s| s.as_str()).collect();
    let (on, site, time) = match a[..] {
        [] => return json!({"ok":true,"confirm":all(&m)}),
        ["on", s] => (true, s, None),
        ["off", s] => (false, s, None),
        ["off", s, "--for", t] | ["off", "--for", t, s] => (false, s, Some(t)),
        _ => return no("confirm: that is not how it is written; nothing was changed".into(), usage),
    };
    let every = matches!(site, "all" | "*");
    let uri = if site.contains("://") { site.to_string() } else { format!("https://{site}") };
    let key = if every { "*".to_string() } else {
        match parts(&uri).map(|p| p.1.trim_start_matches("www.").to_string()).filter(|h| h.contains('.') && h.chars().all(|c| c.is_alphanumeric() || ".-_".contains(c))) {
            Some(h) => h,
            None => return no(format!("\"{site}\" is not a site; nothing was changed"), usage),
        }
    };
    if on {
        if every { m.clear() } else { m.retain(|k, _| k.to_lowercase() != key) }
    } else {
        if let Some(e) = blocked(&uri).filter(|_| !every) {
            return no(format!("{key} is on the block list ({e}), where switching the confirm off changes nothing; nothing was changed"), usage);
        }
        let v = match time {
            None if every => return no("for every site it can only be off for a time; nothing was changed".into(), "litectl confirm off all --for 2h"),
            None => "always".to_string(),
            Some(t) => match duration(t).and_then(|s| glib::DateTime::now_utc().ok()?.add_seconds(s as f64).ok()).and_then(|t| t.format("%Y-%m-%dT%H:%M:%SZ").ok()) {
                Some(t) => t.to_string(),
                None => return no(format!("\"{t}\" is not a time such as 30m, 2h or 1d (a year at most); nothing was changed"), usage),
            },
        };
        m.insert(key.clone(), v.into());
    }
    if let Err(e) = off_write(&m) {
        return no(format!("the file could not be written ({e}); nothing was changed"), "litectl confirm");
    }
    // Another entry may still hold for the site.
    let still = if on && !every { off_in(&m, &uri).map(|l| format!("still {l}")) } else { None };
    json!({"ok":true,"confirm":still.unwrap_or_else(|| all(&m))})
}

/// `text` without `--confirm` where it stands as a word of its own.
pub fn no_flag(text: &str) -> String {
    let (mut s, mut from) = (text.to_string(), 0);
    while let Some(i) = s[from..].find("--confirm").map(|i| i + from) {
        let end = i + "--confirm".len();
        let alone = s[..i].chars().next_back().map(char::is_whitespace).unwrap_or(true) && s[end..].chars().next().map(char::is_whitespace).unwrap_or(true);
        if !alone {
            from = end;
            continue;
        }
        // One of the spaces beside it goes too.
        let a = s[..i].char_indices().next_back().map(|c| c.0).unwrap_or(i);
        let b = if a == i { end + s[end..].chars().next().map(char::len_utf8).unwrap_or(0) } else { end };
        s.replace_range(a..b, "");
        from = a;
    }
    s
}

impl App {
    /// The signed-in store, opened when first needed.
    pub fn signed_store(&self) -> NetworkSession {
        if let Some(s) = self.signed_ses.borrow().as_ref() {
            return s.clone();
        }
        let base = store_dir();
        let (data, cache) = (base.join("data"), base.join("cache"));
        for d in [&data, &cache] {
            let _ = std::fs::create_dir_all(d);
        }
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700));
        }
        let (d, c) = (data.to_string_lossy().to_string(), cache.to_string_lossy().to_string());
        #[cfg(target_os = "linux")]
        crate::diskcache::keep(&c);
        let s = NetworkSession::new(Some(&d), Some(&c));
        if let Some(cm) = s.cookie_manager() {
            cm.set_persistent_storage(&format!("{d}/cookies.sqlite"), webkit6::CookiePersistentStorage::Sqlite);
        }
        crate::downloads::watch(&s);
        *self.signed_ses.borrow_mut() = Some(s.clone());
        *self.signed_known.borrow_mut() = signed_sites();
        // Check timed sign-in leases (auto-renew or wipe expired ones).
        let me = self.me.clone();
        glib::idle_add_local_once(crate::control::g0("signed.rs lease check", move || {
            if let Some(a) = me.upgrade() {
                a.process_expiries(now_secs());
            }
        }));
        s
    }

    /// Record a 30-day lease for an OAuth sign-in provider (e.g. `google.com`) so it stays
    /// signed in across tab closes for automation, until it expires or is deleted.
    pub fn record_provider_signin(&self, domain: &str) {
        let d = domain.trim().to_lowercase();
        if d.is_empty() || !PROVIDER_RETRY.with(|p| p.borrow_mut().insert(d.clone())) {
            return;
        }
        self.record_provider_signin_try(&d, 0);
    }

    fn record_provider_signin_try(&self, domain: &str, attempt: u8) {
        let d = domain.trim().to_lowercase();
        if d.is_empty() {
            return;
        }
        match note_provider_in(&store_dir(), &d, now_secs()) {
            // Said once, when the lease starts; later visits change nothing.
            Ok(ProviderNote::Created(lease)) => {
                PROVIDER_RETRY.with(|p| p.borrow_mut().remove(&d));
                self.note(format!(
                    "signed-in store: kept sign-in provider {d} ({}, auto-renew on)",
                    remaining_label(lease.expires_at, now_secs())
                ));
            }
            Ok(ProviderNote::Existing) => {
                PROVIDER_RETRY.with(|p| p.borrow_mut().remove(&d));
            }
            // Valid lease remains on disk; keep the existing sign-in and report metadata failure.
            Ok(ProviderNote::ExistingMetaErr(e)) => {
                PROVIDER_RETRY.with(|p| p.borrow_mut().remove(&d));
                self.note(format!(
                    "signed-in store: could not mark {d} as sign-in provider ({e}); existing lease kept"
                ));
            }
            // Lock contention is retryable: never wipe or drop a provider lease on timeout.
            Err(e) if e == STORE_BUSY_ERR => {
                if attempt == 3 {
                    self.note(format!("signed-in store: {d} lease check deferred ({e}); retrying in background, existing data kept"));
                }
                let delay_ms = (750u64 << attempt.min(4)).min(10_000);
                let next_attempt = attempt.saturating_add(1);
                let me = self.me.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(delay_ms), crate::control::g0("signed.rs provider retry", move || {
                    if let Some(a) = me.upgrade() {
                        if PROVIDER_RETRY.with(|p| p.borrow().contains(&d)) {
                            a.record_provider_signin_try(&d, next_attempt);
                        }
                    } else {
                        PROVIDER_RETRY.with(|p| p.borrow_mut().remove(&d));
                    }
                }));
            }
            // Not saved: the provider's cookies would stay with no expiry on record. Its
            // data is cleared instead (sign in again once the store can be written).
            Err(e) => {
                PROVIDER_RETRY.with(|p| p.borrow_mut().remove(&d));
                self.note(format!("signed-in store: no lease could be saved for sign-in provider {d} ({e}); its data is cleared"));
                // Later, not from inside the navigation decision this is called from.
                let me = self.me.clone();
                glib::idle_add_local_once(crate::control::g0("signed.rs provider wipe", move || {
                    if let Some(a) = me.upgrade() {
                        a.wipe_site(d);
                    }
                }));
            }
        }
    }

    /// Clear `site` from the signed-in store and, when that has worked, drop its pending
    /// entry. One clear per site at a time; after a failure it waits WIPE_RETRY_SECS.
    fn wipe_site(&self, site: String) {
        let wait = WIPE_RETRY.with(|w| w.borrow().get(&site).map(|at| *at > std::time::Instant::now()).unwrap_or(false));
        if wait || !WIPING.with(|w| w.borrow_mut().insert(site.clone())) {
            return;
        }
        let me = self.me.clone();
        let d = site.clone();
        self.forget_site(site, move |v| {
            WIPING.with(|w| w.borrow_mut().remove(&d));
            let Some(a) = me.upgrade() else { return };
            let cleared = v["ok"] == true;
            let noted = cleared.then(|| wipe_done_in(&store_dir(), &d));
            match (cleared, noted) {
                (true, Some(Ok(()))) => {
                    WIPE_RETRY.with(|w| w.borrow_mut().remove(&d));
                    a.note(format!("signed-in store: {d} is cleared"));
                }
                (true, Some(Err(e))) => {
                    WIPE_RETRY.with(|w| w.borrow_mut().insert(d.clone(), std::time::Instant::now() + std::time::Duration::from_secs(WIPE_RETRY_SECS)));
                    a.note(format!("signed-in store: {d} is cleared, but that could not be noted ({e}); it will be cleared once more"));
                }
                _ => {
                    WIPE_RETRY.with(|w| w.borrow_mut().insert(d.clone(), std::time::Instant::now() + std::time::Duration::from_secs(WIPE_RETRY_SECS)));
                    a.note(format!("signed-in store: could not clear {d}: {}; it will be tried again", v["error"].as_str().unwrap_or("")));
                }
            }
        });
    }

    /// Close already-open signed-in agent tabs for `site` (leaving sign-in windows untouched).
    fn close_signed_tabs(&self, site: &str) {
        let on = |u: &str| parts(u).map(|p| covers(site, &p.1)).unwrap_or(false);
        let ids: Vec<u32> = self.tabs.borrow().iter()
            .filter(|t| t.signin.is_none() && t.signed && (on(&t.uri) || on(&t.committed_uri)))
            .map(|t| t.id).collect();
        for id in ids {
            self.note(format!("tab {id}: closed, sign-in lease for {site} expired"));
            self.close(id);
        }
    }

    /// Auto-renew leases within 7 days of expiry, and wipe cookies/site data for expired
    /// non-auto-renew leases.
    pub fn process_expiries(&self, now: u64) {
        let pass = match expiry_pass_in(&store_dir(), now) {
            Ok(p) => {
                BLOCKED_EXPIRED.with(|b| b.borrow_mut().clear());
                p
            }
            Err(err) => {
                // Keep the damaged journal untouched, but block any expired leases from
                // being used in the signed-in store and close open signed-in agent tabs.
                if !err.expired.is_empty() {
                    BLOCKED_EXPIRED.with(|b| {
                        let mut set = b.borrow_mut();
                        set.clear();
                        for s in &err.expired {
                            set.insert(s.clone());
                        }
                    });
                    self.signed_known.borrow_mut().retain(|s| !err.expired.contains(s));
                    for site in &err.expired {
                        self.close_signed_tabs(site);
                    }
                }
                if LEASE_ERR.with(|last| last.replace(err.msg.clone())) != err.msg {
                    self.note(format!("signed-in store: sign-in leases were not checked: {}", err.msg));
                }
                return;
            }
        };
        if let Some(e) = pass.lease_err {
            if LEASE_ERR.with(|last| last.replace(e.clone())) != e {
                self.note(format!("signed-in store: sign-in leases could not be updated: {e}"));
            }
        } else {
            LEASE_ERR.with(|e| e.borrow_mut().clear());
        }
        if let Some(live) = pass.live_sites {
            *self.signed_known.borrow_mut() = live;
        }
        for site in pass.wipe {
            self.wipe_site(site);
        }
    }

    /// Which store tab `id` belongs in for `uri`; remembered on the tab.
    pub fn store_for(&self, id: u32, uri: &str) -> NetworkSession {
        let signed = self.with(id, |t| {
            t.signed = t.signin.is_some() || (t.owner.is_some() && in_store(uri));
            t.signed
        }).unwrap_or(false);
        if signed { self.signed_store() } else { self.ses.clone() }
    }

    /// Would `uri` be in the wrong store in tab `id`? (Only an agent's tabs are split.)
    pub fn wrong_store(&self, id: u32, uri: &str) -> bool {
        let web = uri.starts_with("http://") || uri.starts_with("https://");
        web && self.with(id, |t| t.owner.is_some() && t.signin.is_none() && t.view.is_some() && t.signed != in_store(uri)).unwrap_or(false)
    }

    /// `signin SITE`, `signin --list`, `signin --remove SITE`: for a person only.
    pub fn signin(&self, r: &Request) {
        let say = |v: Value| { let _ = r.reply.send(v); };
        let a: Vec<&str> = r.args.iter().map(|s| s.as_str()).collect();
        if r.session.is_some() {
            return say(if a.first().map(|a| a.starts_with("--")).unwrap_or(false) {
                json!({"ok":false,"error":"only a person may see or change where agents are signed in; nothing was changed","next":"ask the person to run: litectl signin --list"})
            } else {
                json!({"ok":false,"error":"signing in is for a person, and lets agents use the site signed in: an agent's session cannot start it; nothing was opened",
                    "next":"ask the person to run: litectl signin SITE"})
            });
        }
        match a[..] {
            [] => say(json!({"ok":false,"error":"signin needs a site","next":"litectl signin example.org"})),
            ["--list"] => {
                let l = signed_sites();
                say(json!({
                    "ok": true,
                    "sites": if l.is_empty() { "none".to_string() } else { l.join(", ") },
                }))
            }
            ["--leases"] => {
                let now = now_secs();
                let leases = match list_leases() {
                    Ok(l) => l,
                    Err(e) => return say(json!({"ok":false,"error":format!("{e}; nothing was changed"),"next":"litectl log"})),
                };
                let lease_info: Vec<Value> = leases
                    .into_iter()
                    .map(|x| json!({
                        "site": x.site,
                        "provider": x.provider,
                        "auto_renew": x.auto_renew,
                        "expires_at": x.expires_at,
                        "remaining": remaining_label(x.expires_at, now),
                    }))
                    .collect();
                say(json!({"ok": true, "leases": lease_info}))
            }
            ["--extend", s] => match extend_lease(s, EXTEND_LEASE_SECS / 86_400) {
                Ok(l) => say(json!({"ok":true,"did":format!("extended {} to {}", l.site, remaining_label(l.expires_at, now_secs()))})),
                Err(e) => say(json!({"ok":false,"error":format!("{e}; nothing was changed"),"next":"litectl signin --leases"})),
            },
            ["--extend", s, days] => match days.parse::<u64>().ok().filter(|&d| d > 0 && d <= 365) {
                Some(d) => match extend_lease(s, d) {
                    Ok(l) => say(json!({"ok":true,"did":format!("extended {} by {d}d ({})", l.site, remaining_label(l.expires_at, now_secs()))})),
                    Err(e) => say(json!({"ok":false,"error":format!("{e}; nothing was changed"),"next":"litectl signin --leases"})),
                },
                None => say(json!({"ok":false,"error":"days must be 1..365"})),
            },
            ["--auto", s, state] => match state {
                "on" | "true" | "1" => match set_auto_renew(s, true) {
                    Ok(l) => say(json!({"ok":true,"did":format!("auto-renew on for {}", l.site)})),
                    Err(e) => say(json!({"ok":false,"error":format!("{e}; nothing was changed"),"next":"litectl signin --leases"})),
                },
                "off" | "false" | "0" => match set_auto_renew(s, false) {
                    Ok(l) => say(json!({"ok":true,"did":format!("auto-renew off for {}", l.site)})),
                    Err(e) => say(json!({"ok":false,"error":format!("{e}; nothing was changed"),"next":"litectl signin --leases"})),
                },
                _ => say(json!({"ok":false,"error":"usage: litectl signin --auto SITE on|off"})),
            },
            ["--remove", s] => {
                let out = r.reply.clone();
                self.signin_remove(s, move |v| { let _ = out.send(v); })
            }
            [s, ..] if s.starts_with("--") => say(json!({"ok":false,"error":"signin: that is not how it is written; nothing was changed","next":"litectl signin --list # or: signin example.org, --extend SITE [DAYS], --auto SITE on|off, --remove SITE"})),
            [s, ..] => say(self.signin_open(s)),
        }
    }

    /// Open the sign-in window for the site a person named (a command, or the profile button).
    pub fn signin_open(&self, a: &str) -> Value {
        let no = |e: String| json!({"ok":false,"error":format!("{e}; nothing was opened"),"next":"litectl signin example.org"});
        let a = a.trim();
        // One word with no dot would go to the search engine, and that would be the site noted.
        if !a.contains("://") && (a.contains(char::is_whitespace) || !a.contains('.')) {
            return no(format!("\"{a}\" is not a site's address, such as example.org"));
        }
        let u = crate::ui::to_url(a);
        let Some(site) = owner_site(&u).filter(|_| crate::ui::bad_address(a).is_none() && crate::tabs::usable_url(&u).is_ok()) else {
            return no("not a usable address".into());
        };
        if let Some(e) = blocked(&u) {
            return json!({"ok":false,"error":format!("that site is on the block list ({e}), so agents never use it signed in; nothing was opened"),
                "next":format!("litectl open {site} # your own window; the list is {}", blocked_name())});
        }
        if !safe_scheme(&u) {
            return no("agents are only signed in over https".into());
        }
        // Check wipe journal, record site, and save lease as one locked transaction.
        match record_signin_in(&store_dir(), &site, now_secs()) {
            Ok(()) => {}
            Err(SigninErr::WipePending) => {
                self.process_expiries(now_secs());
                return json!({"ok":false,"error":format!("the earlier sign-in data of {site} is still being cleared; nothing was opened"),"next":format!("litectl signin {site} # in a moment")});
            }
            Err(SigninErr::Sites(e)) => {
                return json!({"ok":false,"error":format!("could not note the site in the signed-in store ({e}); nothing was opened"),"next":"litectl help"});
            }
            Err(SigninErr::Lease(e)) => {
                return json!({"ok":false,"error":format!("the sign-in lease for {site} could not be saved ({e}); nothing was opened"),"next":"litectl log"});
            }
            Err(SigninErr::Store(e)) => {
                return json!({"ok":false,"error":format!("the signed-in store could not be checked ({e}); nothing was opened"),"next":"litectl log"});
            }
        }
        *self.next_signin.borrow_mut() = Some(site.clone());
        let id = self.open_tab(&u, true);
        json!({"ok":true,"tab":id,"did":format!("opened a sign-in window on the signed-in store: a person signs in there by hand, then closes the tab. No command can read or use it. From now on agents use {site} signed in")})
    }

    /// Sign agents out of a site or OAuth provider: remove its list entry and lease first,
    /// then close its open tabs and clear cookies and site data in the signed-in store only.
    pub fn signin_remove(&self, a: &str, done: impl FnOnce(Value) + 'static) {
        let l = signed_sites();
        let leases = match read_leases_in(&store_dir()) {
            Ok(x) => x,
            Err(e) => return done(json!({"ok":false,"error":format!("{e}; nothing was changed"),"next":"litectl log"})),
        };
        let typed = a.trim().to_lowercase();
        let match_name = |name: &str| {
            let n = name.to_lowercase();
            n == typed || owner_site(&crate::ui::to_url(&typed)).map(|s| s == n).unwrap_or(false)
        };
        let site = l
            .iter()
            .find(|s| match_name(s))
            .cloned()
            .or_else(|| leases.iter().find(|x| match_name(&x.site)).map(|x| x.site.clone()));
        let Some(site) = site else {
            return done(json!({"ok":false,"error":format!("agents are not signed in to \"{}\"; nothing was changed", a.trim()),"next":"litectl signin --list"}));
        };
        // Lists first (each write checked; the command can be repeated after a failure),
        // then the tabs and the data. The site stays noted as "to clear" until that worked.
        match remove_site_in(&store_dir(), &site) {
            Ok(Some(next)) => *self.signed_known.borrow_mut() = next,
            Ok(None) => {}
            Err(e) => return done(json!({"ok":false,"error":format!("{e}; {site} is not fully signed out yet"),"next":format!("litectl signin --remove {site} # again")})),
        }
        self.signed_store();
        PROVIDER_RETRY.with(|p| p.borrow_mut().remove(&site));
        WIPING.with(|w| w.borrow_mut().insert(site.clone()));
        let d = site.clone();
        self.forget_site(site, move |v| {
            WIPING.with(|w| w.borrow_mut().remove(&d));
            if v["ok"] == true {
                // Not noted as done: the next expiry check clears it once more, harmlessly.
                let _ = wipe_done_in(&store_dir(), &d);
            }
            done(v)
        });
    }

    /// Close the signed-in tabs of `site` and clear what the store holds for it.
    fn forget_site(&self, site: String, done: impl FnOnce(Value) + 'static) {
        let on = |u: &str| parts(u).map(|p| covers(&site, &p.1)).unwrap_or(false);
        // A sign-in window belongs to the site it was opened for, but its pop-up may be
        // showing a provider's page (the Google sign-in opened from example.org's window
        // has example.org as its owner). Removing the provider closes such a tab by the
        // page it is on; the owner site's own window, on its own pages, stays.
        let ids: Vec<u32> = self.tabs.borrow().iter()
            .filter(|t| match t.signin.as_ref() {
                Some(owner) => owner == &site || on(&t.uri) || on(&t.committed_uri),
                None => t.signed && (on(&t.uri) || on(&t.committed_uri)),
            })
            .map(|t| t.id).collect();
        for id in ids {
            self.note(format!("tab {id}: closed, the person signed agents out of {site}"));
            self.close(id);
        }
        clear_site(self.signed_store(), site, 3, Box::new(done));
    }

    /// The agents' browser is often another lite than the one the person signs in and out with,
    /// on the same store: a site gone from the list since this lite last looked is forgotten
    /// here too (its open tabs, and the cookies this lite holds in memory).
    pub fn signed_sync(&self) {
        if self.signed_ses.borrow().is_none() {
            return;
        }
        self.process_expiries(now_secs());
        // Not there, or not readable: nothing is known to have changed.
        let Some(now) = std::fs::read_to_string(store_dir().join("sites.json")).ok().and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok()) else { return };
        let live: Vec<String> = now.into_iter().filter(|s| !is_expiry_blocked(s)).collect();
        let was = self.signed_known.replace(live.clone());
        for site in was.into_iter().filter(|s| !live.contains(s)) {
            let me = self.me.clone();
            self.forget_site(site, move |v| {
                if let Some(a) = me.upgrade() { a.note(format!("signed-in store: {}", v["did"].as_str().or(v["error"].as_str()).unwrap_or(""))); }
            });
        }
    }

    /// The filters for the list as it stands. False: they are not built yet, and `r` is kept
    /// and handled when they are, so an agent's command never runs ahead of an edited list.
    pub fn listed_ready(&self, r: Request) -> Option<Request> {
        let texts = listed_texts(&list().0);
        let key = &texts.0;
        if self.listed_key.borrow().as_str() == key {
            return match self.listed.borrow().as_ref() {
                Some((k, _, _)) if k == key => Some(r),
                // Not built: `listed_bad` says so, or it is on its way.
                _ if self.listed_bad.get() => {
                    let _ = r.reply.send(json!({"ok":false,"error":"the block list could not be put in force, so agents may not use the browser; nothing was done","next":format!("litectl log # says why; the list is {}", blocked_name())}));
                    None
                }
                _ => { self.listed_wait.borrow_mut().push(r); None }
            };
        }
        self.listed_wait.borrow_mut().push(r);
        self.build_listed(key.clone(), texts.1.clone(), texts.2.clone());
        None
    }

    fn build_listed(&self, key: String, signed: String, other: [String; 2]) {
        *self.listed_key.borrow_mut() = key.clone();
        self.listed_bad.set(false);
        // One after the other: the signed-in tabs' filter, then the first of the others WebKit takes.
        let [first, second] = other;
        self.save_filter(format!("lite-listed-s-{key}"), signed, move |a, s| {
            let Some(s) = s else { return a.listed_done(key, None) };
            a.save_filter(format!("lite-listed-o-{key}"), first, move |a, o| match o {
                Some(o) => a.listed_done(key, Some((s, o))),
                None => a.save_filter(format!("lite-listed-t-{key}"), second, move |a, o| a.listed_done(key, o.map(|o| (s, o)))),
            });
        });
    }

    fn listed_done(&self, key: String, f: Option<(webkit6::UserContentFilter, webkit6::UserContentFilter)>) {
        // The list changed again meanwhile: the later build answers.
        if *self.listed_key.borrow() != key {
            return;
        }
        self.listed_bad.set(f.is_none());
        if let Some((s, o)) = f {
            *self.listed.borrow_mut() = Some((key, s, o));
            self.filters_again();
        }
        let waiting: Vec<Request> = self.listed_wait.borrow_mut().drain(..).collect();
        for r in waiting {
            self.handle(r);
        }
    }

    /// The block-list filter tab `id` wants, with its name.
    pub fn listed_filter(&self, id: u32) -> Option<(String, webkit6::UserContentFilter)> {
        let signed = self.with(id, |t| (t.owner.is_some() && t.signin.is_none()).then_some(t.signed)).flatten()?;
        self.listed.borrow().as_ref().map(|(k, s, o)| if signed { (format!("lite-listed-s-{k}"), s.clone()) } else { (format!("lite-listed-o-{k}"), o.clone()) })
    }

    /// A load WebKit asks about, before any request goes out: a page or a frame, first asked for
    /// or redirected. True: it goes to a listed address and must not. `sends`: a form, or a POST.
    pub fn listed_stop(&self, id: u32, uri: &str, sends: bool, link: bool) -> bool {
        let Some(signed) = self.with(id, |t| (t.owner.is_some() && t.signin.is_none()).then_some(t.signed)).flatten() else { return false };
        let Some(e) = blocked(uri) else { return false };
        // A link out of a signed-in tab opens signed out, in a tab of its own (`other_store`).
        if !(sends || (signed && !link)) {
            return false;
        }
        self.listed_said(id, &e, if sends { "a form or script here tried to send to" } else { "this signed-in page tried to go to" });
        true
    }

    pub fn listed_said(&self, id: u32, entry: &str, what: &str) {
        let m = format!("{what} {entry}, which is on the block list: stopped before anything was sent");
        self.note(format!("tab {id}: {m}"));
        self.with(id, |t| {
            t.listed_said = Some(m.clone());
            t.listed_hold = Some(m);
        });
    }

    pub fn uri_now(&self, id: u32) -> String {
        self.view_of(id).and_then(|v| v.uri()).map(|u| u.to_string()).filter(|u| !u.is_empty()).or_else(|| self.with(id, |t| t.uri.clone())).unwrap_or_default()
    }

    /// A page of a block-listed address held where someone is signed in: a person's own tab, or
    /// a tab of the signed-in store whose page moved there by itself (or was listed meanwhile).
    /// An agent may not even read that. None: no such thing.
    pub fn out_of_bounds(&self, id: u32, session: bool) -> Option<Value> {
        let (own, signed) = self.with(id, |t| (t.owner.is_none(), t.signed))?;
        if !session || !(own || signed) {
            return None;
        }
        blocked(&self.uri_now(id)).map(|e| json!({"ok":false,"tab":id,"error":format!("this page is on the block list ({e}) and the tab may be signed in, so an agent may not read or use it"),
            "next":"litectl tabs # litectl look and its address reads it signed out, in a tab of its own"}))
    }

    /// Refuse what an agent may not do in the tab its command is for. None: go on.
    pub fn signed_gate(&self, r: &Request) -> Option<Value> {
        let c = r.cmd.as_str();
        let no = |e: &str, n: &str| Some(json!({"ok":false,"error":format!("{e}; nothing was done"),"next":n}));
        let named = r.args.iter().find_map(|a| a.trim_start_matches('t').parse::<u32>().ok()).filter(|_| matches!(c, "reload" | "mute"));
        let id = named.or(self.target_of(r))?;
        let (signin, signed) = self.with(id, |t| (t.signin.is_some(), t.signed))?;
        let about_tabs = matches!(c, "open" | "tab" | "tabs" | "close" | "session" | "signin" | "mem" | "log" | "help" | "history" | "downloads" | "quit" | "budget" | "mute" | "ui-profile");
        if signin && !about_tabs {
            return no("this tab is a person's sign-in window; no command reads or uses it", "litectl tabs # or litectl open ADDRESS: another tab");
        }
        // A command with no session is a person's own.
        if r.session.is_none() || about_tabs {
            return None;
        }
        if signed {
            let now = now_secs();
            let dir = store_dir();
            let u = self.uri_now(id);
            let cu = self.with(id, |t| t.committed_uri.clone()).unwrap_or_default();
            if !lease_active_in(&dir, &u, now) || !lease_active_in(&dir, &cu, now) {
                return no("the sign-in lease for this site has expired or could not be verified", "litectl tabs # sign in again to continue");
            }
        }
        if signed && matches!(c, "eval" | "login") {
            return no("not on a signed-in site", "litectl read # or litectl find WORDS");
        }
        if c == "reload" {
            // Never the sign-in, nor a sent form again, to a listed address.
            let (post, blocked_post) = self.with(id, |t| (t.post, t.post_blocked.clone())).unwrap_or((false, None));
            let sends = post && r.args.iter().any(|a| a == "--confirm");
            let e = blocked_post.as_deref().and_then(blocked).or_else(|| blocked(&self.uri_now(id)).filter(|_| signed || sends));
            return e.map(|e| on_the_list(&e));
        }
        if matches!(c, "go" | "back") {
            return None;
        }
        if let Some(v) = self.out_of_bounds(id, true) {
            return Some(v);
        }
        if !acts_on_page(c, &r.args) {
            return None;
        }
        let mut at = vec![self.uri_now(id)];
        if c == "dialog" {
            // The page that asks, even while another is on its way.
            at.extend(self.with(id, |t| t.committed_uri.clone()));
        }
        listed_refusal(&at)
    }

    /// An address about to be opened by an agent on a site it is signed in to.
    pub fn signed_address(&self, r: &mut Request, uri: &str) -> Option<Value> {
        let ask = r.session.is_some() && acts(uri) && in_store(uri) && !r.args.iter().any(|a| a == "--confirm");
        if let Some(l) = confirm_off(uri).filter(|_| ask) {
            // It goes ahead, and the reply says why.
            let (tx, rx) = std::sync::mpsc::channel::<Value>();
            let out = std::mem::replace(&mut r.reply, tx);
            std::thread::spawn(move || rx.into_iter().for_each(|mut v| {
                if v["ok"] == true { v["confirm"] = l.clone().into(); }
                let _ = out.send(v);
            }));
            return None;
        }
        ask.then(|| refusal("that address says it deletes something or signs out", if r.cmd == "go" { "open" } else { &r.cmd }, &r.args))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn block_list() {
        let l = entries(FIRST).expect("the list lite comes with is JSON");
        let hit = |u: &str| blocked_in(&l, u);
        for y in ["https://monzo.com/", "https://app.monzo.com/x", "http://MONZO.com.:443/", "https://me@monzo.com/", "https://monzo.com\\@evil.org/", "https://www.tax.service.gov.uk/a", "https://mail.google.com/mail/u/0/",
                  "https://github.com/settings", "https://github.com/settings/keys?x", "https://github.com//Settings/", "https://github.com/%73ettings", "https://GitHub.com/settin%67s", "https://github.com/settings;a/", "https://github.com/;x/settings;a", "https://github.com/a/../settings", "https://github.com/a/..;/settings", "https://github.com/a%2f..%2fsettings",
                  "https://github.com/settings/..;/a", "https://github.com/settings/%ff", "https://github.com/%2e/settings%2Fkeys", "https://%6donzo.com/", "https://access.login.nhs.uk/"] {
            assert!(hit(y).is_some(), "{y}");
        }
        for n in ["https://notmonzo.com/", "https://monzo.com.evil.org/", "https://evil.org/?monzo.com", "https://monzo.com@evil.org/", "https://www.gov.uk/vat-rates", "https://www.nhs.uk/conditions/", "https://docs.google.com/",
                  "https://github.com/", "https://github.com/settings-app/x", "https://github.com/a/settings", "https://github.com/settings/../a", "https://github.com/a;/settings", "https://github.com/settings%20x", "about:blank"] {
            assert_eq!(hit(n), None, "{n}");
        }
        assert!(!l.iter().any(|e| e.contains(' ')), "a note is not a site");
        assert_eq!(entries("monzo.com\n"), None);
        assert_eq!(entries(r#"{"a":["x.org"],"b":{"_note":"n.org","sites":["y.org"]},"z.org":true}"#).unwrap(), ["x.org", "y.org", "z.org"]);
    }
    #[test]
    fn block_list_filters() {
        let l: Vec<String> = ["monzo.com", "https://www.github.com/settings/", "b\u{fc}cher.de"].map(String::from).to_vec();
        let (s, o) = listed_json(&l);
        for j in [&s, &o[0], &o[1]] {
            let v: Value = serde_json::from_str(j).unwrap();
            assert!(v.as_array().unwrap().len() >= 4 && j.is_ascii() && j.contains("xn--bcher-kva"), "{j}");
        }
        let first = |j: &str| serde_json::from_str::<Value>(j).unwrap()[0]["trigger"]["url-filter"].as_str().unwrap().to_string();
        let m = |p: &str, u: &str| glib::Regex::match_simple(p, u, glib::RegexCompileFlags::CASELESS, glib::RegexMatchFlags::empty());
        let p = first(&listed_json(&l[..1]).0);
        for y in ["https://monzo.com/", "wss://app.monzo.com/x", "https://monzo.com.:443/", "https://me@monzo.com/"] { assert!(m(&p, y), "{y}"); }
        for n in ["https://notmonzo.com/", "https://monzo.com.evil.org/", "https://evil.org/?a.monzo.com/", "https://evil.org/a.monzo.com/"] { assert!(!m(&p, n), "{n}"); }
        let p = first(&listed_json(&l[1..2]).0);
        assert!(m(&p, "https://github.com/Settings/keys") && m(&p, "https://github.com//settings?x") && !m(&p, "https://github.com/settings-app") && !m(&p, "https://github.com/a/settings/"));
        assert_ne!(listed_json(&[]).0, "[]");
        // The filter and `blocked_in` agree, whatever the spelling.
        let l: Vec<String> = ["github.com/settings", "x.org/u/1", "y.org/\u{e9}t\u{e9} a", "z.org/a/b"].map(String::from).to_vec();
        let j: Value = serde_json::from_str(&listed_json(&l).0).unwrap();
        let pats: Vec<&str> = j.as_array().unwrap().iter().map(|r| r["trigger"]["url-filter"].as_str().unwrap()).collect();
        for u in ["github.com/settings", "github.com/%73ettings", "github.com/%53ETTINGS?a", "github.com/settin%67s", "github.com/settin%67%73/x", "github.com/%73%65%74%74%69%6e%67%73", "github.com/settings;a/", "github.com/settings%3Ba", "github.com/settings%2Fkeys", "github.com/settings%5ckeys",
                  "github.com//settings", "github.com/;x/settings", "github.com/.;/settings", "github.com/%2fsettings#a", "github.com/a/..;/settings", "github.com/a/%2e%2e;/settings", "github.com/a%2f..%2fsettings", "github.com/a/..%2fsettings", "github.com/settings/..;/a",
                  "x.org/u/1", "x.org/%75/%31", "x.org/u;a/1", "x.org/u%2f1", "x.org/u//1/", "y.org/%C3%A9t%c3%a9%20a", "y.org/%C3%A9%74%c3%a9%20a/b", "z.org/a/b", "z.org/a/;q/b", "z.org/%61%2F%62"] {
            let u = format!("https://{u}");
            assert!(blocked_in(&l, &u).is_some(), "{u}");
            assert!(pats.iter().any(|p| m(p, &u)), "filter: {u}");
        }
        for u in ["github.com/", "github.com/settings-app", "github.com/settingsx", "github.com/settings3", "github.com/a/settings", "github.com/a%20b/settings", "github.com/%E4%BD%A0/settings", "github.com/a/compare/main...x%2Fy", "github.com/?/settings", "github.com/a?b=/../settings",
                  "x.org/u/11", "x.org/u/2", "x.org/u1", "x.org/5u/1", "z.org/a/cb", "z.org/a/2b", "z.org/ab", "z.org/a", "notz.org/a/b"] {
            let u = format!("https://{u}");
            assert_eq!(blocked_in(&l, &u), None, "{u}");
            assert!(!pats.iter().any(|p| m(p, &u)), "filter: {u}");
        }
    }
    #[test]
    fn persons_files() {
        let set = || Some("/tmp/other.json".to_string());
        assert_eq!(person_file(false, set(), "a.json"), PathBuf::from("/tmp/other.json"));
        let f = person_file(true, set(), "a.json");
        assert!(f.is_absolute() && f.ends_with(".config/lite/a.json"), "{}", f.display());
    }
    #[test]
    fn addresses() {
        for y in ["https://x.com/logout", "https://x.com/a/delete", "https://x.com/i?action=delete", "https://x.com/logout.php"] { assert!(acts(y), "{y}"); }
        for n in ["https://x.com/home", "https://x.com/how-to-delete-a-file", "https://x.com/?q=delete", "https://x.com/deleted"] { assert!(!acts(n), "{n}"); }
        #[cfg(target_os = "linux")]
        for (u, s) in [("https://www.linkedin.com/feed", "linkedin.com"), ("https://a.b.example.co.uk/", "example.co.uk"), ("https://me.github.io/", "me.github.io"), ("http://127.0.0.2:80/", "127.0.0.2")] {
            assert_eq!(owner_site(u).as_deref(), Some(s));
        }
        let v = refusal("w", "click", &["it's $(x)".into()]);
        assert!(v["next"].as_str().unwrap().starts_with("litectl click 'it'\\''s $(x)' --confirm # "), "{v}");
    }
    #[test]
    fn switched_off() {
        let now = glib::DateTime::from_iso8601("2026-12-26T12:00:00Z", None).unwrap();
        let m: Off = serde_json::from_str(r#"{"a.org":"always","b.org":"2026-12-26T11:59:00Z","c.org":"2999-01-01T00:00:00Z","d.org":"soon","*":"always"}"#).unwrap();
        let (m, gone) = live(m, &now);
        assert!(gone && !m.contains_key("b.org") && m.len() == 4);
        assert_eq!(off_in(&m, "https://www.a.org/x").as_deref(), Some("off for a.org for good"));
        assert!(off_in(&m, "https://c.org/").unwrap().starts_with("off for c.org until "));
        for u in ["https://b.org/", "https://d.org/", "https://nota.org/", "https://other.org/"] { assert_eq!(off_in(&m, u), None, "{u}"); }
        assert_eq!((duration("2h"), duration("30m"), duration("1d")), (Some(7200), Some(1800), Some(86400)));
        for t in ["", "2", "h", "-1h", "0m", "2 hours", "999d", "2é"] { assert_eq!(duration(t), None, "{t}"); }
    }
    #[test]
    fn the_flag_is_never_text() {
        for (t, w) in [("Hello --confirm", "Hello"), ("--confirm Hello", "Hello"), ("a --confirm b", "a b"), ("--confirm", ""), ("a --confirmed b", "a --confirmed b"), ("é\n--confirm", "é"), ("--confirm --confirm x", "x")] {
            assert_eq!(no_flag(t), w, "{t}");
        }
    }
    #[test]
    fn google_signin_provider() {
        assert_eq!(signin_provider("https://accounts.google.com/o/oauth2/v2/auth?client_id=x").as_deref(), Some("google.com"));
        assert_eq!(signin_provider("https://sub.accounts.google.com/signin").as_deref(), Some("google.com"));
        for no in [
            "http://accounts.google.com/",
            "https://mail.google.com/",
            "https://myaccount.google.com/",
            "https://google.com/",
            "https://accounts.google.com.evil.org/",
            "https://monzo.com/",
        ] {
            assert_eq!(signin_provider(no), None, "{no}");
        }
    }

    #[test]
    fn lease_lifecycle() {
        let now: u64 = 1_800_000_000;
        // Merge legacy site without lease -> 30d default, auto-renew on.
        let (merged, changed) = merge_leases(vec![], &["example.org".into()], now);
        assert!(changed);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].expires_at, now + DEFAULT_LEASE_SECS);
        assert!(merged[0].auto_renew);
        assert_eq!(remaining_label(merged[0].expires_at, now), "30d left");

        // Auto-renew within 7-day window rolls forward to now + 30d.
        let soon = vec![Lease {
            site: "google.com".into(),
            expires_at: now + 3 * 86_400,
            auto_renew: true,
            provider: true,
        }];
        let (kept, expired, changed) = evaluate_expiries(soon, now);
        assert!(changed && expired.is_empty());
        assert_eq!(kept[0].expires_at, now + DEFAULT_LEASE_SECS);

        // Non-auto-renew past expiry is marked for wipe.
        let stale = vec![
            Lease { site: "old.org".into(), expires_at: now - 10, auto_renew: false, provider: false },
            Lease { site: "keep.org".into(), expires_at: now + 5 * 86_400, auto_renew: false, provider: false },
        ];
        let (kept, expired, changed) = evaluate_expiries(stale, now);
        assert!(changed);
        assert_eq!(expired, vec!["old.org"]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].site, "keep.org");
        assert_eq!(remaining_label(now - 10, now), "expired");
        assert_eq!(remaining_label(now + 5 * 3_600, now), "5h left");
        assert_eq!(EXTEND_LEASE_SECS, 3 * 86_400);
    }

    fn lease_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lite-lease-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn damaged_lease_file_is_an_error_and_is_left_alone() {
        let d = lease_dir("damaged");
        let now = 1_800_000_000;
        // Missing: an empty store.
        assert_eq!(read_leases_in(&d), Ok(vec![]));
        std::fs::write(d.join("sites.json"), r#"["example.org"]"#).unwrap();
        std::fs::write(d.join("leases.json"), "{not json").unwrap();
        assert!(read_leases_in(&d).is_err());
        // No default 30-day lease is made up for example.org, and the file is not replaced.
        assert!(list_leases_in(&d, now).is_err());
        assert!(expiry_pass_in(&d, now).is_err());
        assert!(note_provider_in(&d, "google.com", now).is_err());
        assert!(renew_lease_in(&d, "example.org", false, now).is_err());
        assert_eq!(std::fs::read_to_string(d.join("leases.json")).unwrap(), "{not json");
        // An entry without an expiry is damage too, not a lease to drop quietly.
        std::fs::write(d.join("leases.json"), r#"[{"site":"example.org"}]"#).unwrap();
        assert!(read_leases_in(&d).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn provider_visit_never_changes_an_existing_lease() {
        let d = lease_dir("visit");
        let now = 1_800_000_000;
        let made = match note_provider_in(&d, "Google.com", now).unwrap() {
            ProviderNote::Created(l) => l,
            other => panic!("expected Created lease, got {other:?}"),
        };
        assert_eq!((made.site.as_str(), made.expires_at, made.provider), ("google.com", now + DEFAULT_LEASE_SECS, true));
        // Extended to 33 days and auto-renew turned off by the person.
        let ext = change_lease_in(&d, "google.com", now, |l| { l.expires_at += EXTEND_LEASE_SECS; l.auto_renew = false; }).unwrap();
        // A later visit (ten days on) leaves both as they are.
        assert_eq!(note_provider_in(&d, "google.com", now + 10 * 86_400), Ok(ProviderNote::Existing));
        assert_eq!(read_leases_in(&d).unwrap(), vec![ext.clone()]);
        // A deliberate sign-in renews, and keeps the auto-renew choice.
        let renewed = renew_lease_in(&d, "google.com", true, now + 10 * 86_400).unwrap();
        assert_eq!(renewed.expires_at, now + 10 * 86_400 + DEFAULT_LEASE_SECS);
        assert!(!renewed.auto_renew);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn lease_changes_report_a_failed_write() {
        let d = lease_dir("nowrite");
        // leases.json is a folder: reading says "damaged/unreadable"; with no file but an
        // unwritable target the write fails. Use a folder in place of the temporary file.
        std::fs::create_dir_all(d.join("leases.tmp")).unwrap();
        assert!(note_provider_in(&d, "google.com", 1_800_000_000).is_err());
        assert!(renew_lease_in(&d, "example.org", false, 1_800_000_000).is_err());
        assert_eq!(read_leases_in(&d), Ok(vec![]));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn expired_site_stays_recoverable_until_everything_is_written_and_cleared() {
        let d = lease_dir("expiry");
        let now = 1_800_000_000;
        std::fs::write(d.join("sites.json"), r#"["old.org","keep.org"]"#).unwrap();
        write_leases_in(&d, &[
            Lease { site: "old.org".into(), expires_at: now - 10, auto_renew: false, provider: false },
            Lease { site: "keep.org".into(), expires_at: now + 86_400, auto_renew: false, provider: false },
            Lease { site: "google.com".into(), expires_at: now - 10, auto_renew: false, provider: true },
        ]).unwrap();

        // The site list cannot be written (its temporary name is a folder): the pass fails,
        // old.org keeps its expired lease (no fresh auto-renewing one appears) and is retried.
        std::fs::create_dir_all(d.join("sites.tmp")).unwrap();
        assert!(expiry_pass_in(&d, now).is_err());
        assert_eq!(sites_in(&d), vec!["old.org", "keep.org"]);
        let l = read_leases_in(&d).unwrap();
        assert!(l.iter().any(|x| x.site == "old.org" && !x.auto_renew && x.expires_at == now - 10));
        std::fs::remove_dir(d.join("sites.tmp")).unwrap();

        // Writable again: both expired entries are to be cleared, the provider-only one too.
        let pass = expiry_pass_in(&d, now + 1).unwrap();
        assert_eq!(pass.live_sites, Some(vec!["keep.org".to_string()]));
        assert!(pass.wipe.contains(&"old.org".to_string()) && pass.wipe.contains(&"google.com".to_string()));
        assert_eq!(read_leases_in(&d).unwrap().iter().map(|x| x.site.clone()).collect::<Vec<_>>(), vec!["keep.org"]);

        // Clearing has not succeeded yet (a crash, a failed clear): the next check, in this
        // or another Lite, still lists both. Nothing brings old.org back as a site.
        let again = expiry_pass_in(&d, now + 2).unwrap();
        assert_eq!(again.wipe.len(), 2);
        assert_eq!(again.live_sites, None);
        wipe_done_in(&d, "old.org").unwrap();
        wipe_done_in(&d, "google.com").unwrap();
        assert!(expiry_pass_in(&d, now + 3).unwrap().wipe.is_empty());
        assert!(!d.join("wipes.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pending_provider_wipes_of_the_previous_version_are_taken_over() {
        let d = lease_dir("legacy");
        std::fs::write(d.join("wipe-providers.json"), r#"["google.com"]"#).unwrap();
        let pass = expiry_pass_in(&d, 1_800_000_000).unwrap();
        assert_eq!(pass.wipe, vec!["google.com"]);
        assert!(d.join("wipes.json").exists() && !d.join("wipe-providers.json").exists());
        wipe_done_in(&d, "google.com").unwrap();
        assert!(expiry_pass_in(&d, 1_800_000_001).unwrap().wipe.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn removing_a_site_notes_the_wipe_before_the_lists_change() {
        let d = lease_dir("remove");
        let now = 1_800_000_000;
        std::fs::write(d.join("sites.json"), r#"["example.org"]"#).unwrap();
        renew_lease_in(&d, "example.org", false, now).unwrap();
        note_provider_in(&d, "google.com", now).unwrap();
        // A provider-only lease can be removed; the site list is untouched.
        assert_eq!(remove_site_in(&d, "google.com"), Ok(None));
        assert_eq!(remove_site_in(&d, "example.org"), Ok(Some(vec![])));
        assert_eq!(read_wipes_in(&d), Ok(vec!["google.com".to_string(), "example.org".to_string()]));
        assert_eq!(read_leases_in(&d), Ok(vec![]));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Two Lites on one store: extensions made while another process runs expiry checks
    /// must all survive (each is a read-change-write of the same file).
    #[test]
    fn concurrent_lease_changes_are_not_lost() {
        let d = lease_dir("race");
        let now = 1_800_000_000;
        note_provider_in(&d, "google.com", now).unwrap();
        let (d1, d2) = (d.clone(), d.clone());
        let ext = std::thread::spawn(move || {
            for _ in 0..40 {
                change_lease_in(&d1, "google.com", now, |l| l.expires_at += 86_400).unwrap();
            }
        });
        let chk = std::thread::spawn(move || {
            for _ in 0..40 {
                expiry_pass_in(&d2, now).unwrap();
            }
        });
        ext.join().unwrap();
        chk.join().unwrap();
        assert_eq!(read_leases_in(&d).unwrap()[0].expires_at, now + DEFAULT_LEASE_SECS + 40 * 86_400);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn damaged_wipe_journal_fails_closed() {
        let d = lease_dir("badwipe");
        std::fs::write(d.join("wipes.json"), "{broken").unwrap();
        assert!(read_wipes_in(&d).is_err());
        assert!(remove_site_in(&d, "example.org").is_err());
        assert!(matches!(record_signin_in(&d, "example.org", 1_800_000_000), Err(SigninErr::Store(_))));
        assert_eq!(std::fs::read_to_string(d.join("wipes.json")).unwrap(), "{broken");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn provider_metadata_write_failure_preserves_existing_lease() {
        let d = lease_dir("metaerr");
        let now = 1_800_000_000;
        write_leases_in(&d, &[Lease { site: "google.com".into(), expires_at: now + 86_400, auto_renew: true, provider: false }]).unwrap();
        std::fs::create_dir_all(d.join("leases.tmp")).unwrap();
        assert!(matches!(note_provider_in(&d, "google.com", now), Ok(ProviderNote::ExistingMetaErr(_))));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn expiry_pass_returns_pending_wipes_when_lease_write_fails() {
        let d = lease_dir("wipeleaseerr");
        let now = 1_800_000_000;
        std::fs::write(d.join("sites.json"), r#"["old.org","keep.org"]"#).unwrap();
        write_leases_in(&d, &[
            Lease { site: "old.org".into(), expires_at: now - 10, auto_renew: false, provider: false },
            Lease { site: "keep.org".into(), expires_at: now + 86_400, auto_renew: false, provider: false },
        ]).unwrap();
        std::fs::create_dir_all(d.join("leases.tmp")).unwrap();
        let pass = expiry_pass_in(&d, now).unwrap();
        assert_eq!(pass.wipe, vec!["old.org".to_string()]);
        assert_eq!(pass.live_sites, Some(vec!["keep.org".to_string()]));
        assert!(pass.lease_err.is_some());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn record_signin_rolls_back_under_lock_when_lease_write_fails() {
        let d = lease_dir("signinroll");
        std::fs::write(d.join("sites.json"), r#"["existing.org"]"#).unwrap();
        std::fs::create_dir_all(d.join("leases.tmp")).unwrap();
        assert!(matches!(record_signin_in(&d, "new.org", 1_800_000_000), Err(SigninErr::Lease(_))));
        assert_eq!(sites_in(&d), vec!["existing.org".to_string()]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn damaged_journal_blocks_expired_site_without_losing_wipes() {
        let d = lease_dir("badwipe_exp");
        let now = 1_800_000_000;
        std::fs::write(d.join("wipes.json"), "{broken").unwrap();
        std::fs::write(d.join("sites.json"), r#"["old.org","keep.org"]"#).unwrap();
        write_leases_in(&d, &[
            Lease { site: "old.org".into(), expires_at: now - 10, auto_renew: false, provider: false },
            Lease { site: "keep.org".into(), expires_at: now + 86_400, auto_renew: false, provider: false },
        ]).unwrap();
        let err = expiry_pass_in(&d, now).unwrap_err();
        assert_eq!(err.expired, vec!["old.org".to_string()]);
        assert_eq!(std::fs::read_to_string(d.join("wipes.json")).unwrap(), "{broken");
        assert!(!in_store_in(&d, "https://old.org/page", now));
        assert!(in_store_in(&d, "https://keep.org/page", now));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn damaged_leases_file_fails_closed_for_in_store() {
        let d = lease_dir("badleases_instore");
        std::fs::write(d.join("sites.json"), r#"["keep.org"]"#).unwrap();
        std::fs::write(d.join("leases.json"), "{broken").unwrap();
        assert!(!in_store_in(&d, "https://keep.org/page", 1_800_000_000));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn busy_expiry_check_still_blocks_expired_lease() {
        let d = lease_dir("busylease");
        let now = 1_800_000_000;
        std::fs::write(d.join("sites.json"), r#"["old.org","keep.org"]"#).unwrap();
        write_leases_in(&d, &[
            Lease { site: "old.org".into(), expires_at: now - 10, auto_renew: false, provider: false },
            Lease { site: "keep.org".into(), expires_at: now + 86_400, auto_renew: false, provider: false },
        ]).unwrap();
        // Hold leases.lock from another thread so lock_store times out with STORE_BUSY_ERR.
        let d_lock = d.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let (rel_tx, rel_rx) = std::sync::mpsc::channel();
        let holder = std::thread::spawn(move || {
            let _lk = lock_store(&d_lock).unwrap();
            tx.send(()).unwrap();
            rel_rx.recv().unwrap();
        });
        rx.recv().unwrap();
        let err = expiry_pass_in(&d, now).unwrap_err();
        assert_eq!(err.msg, STORE_BUSY_ERR);
        assert!(!lease_active_in(&d, "https://old.org/page", now));
        assert!(lease_active_in(&d, "https://keep.org/page", now));
        rel_tx.send(()).unwrap();
        holder.join().unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }
}
