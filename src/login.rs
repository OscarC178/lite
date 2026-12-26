//! Round 7 (idea 2, off unless LITE_OP_BIN is set): `litectl login [ITEM]` fills the
//! user name and password of a 1Password login item into the sign-in form of the shown
//! tab. lite runs only the program at the full path in LITE_OP_BIN (never one found on
//! PATH) and refuses a path that resolves to /usr/bin/op, so tests use a fake `op`.
//!
//! Rules: the page must be https and its host must be the item's host or below it,
//! never a public suffix (`co.uk`); top frame only; refused under `--debug` (where
//! `eval` could read the field); the address is checked again just before filling;
//! the form is never sent. The password goes to the page as a script argument, never
//! in script text, replies or lite's log.
use crate::tabs::{site, App, State};
use gtk4::glib;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use webkit6::prelude::*;

const WORLD: &str = "lite";

/// The op program to run, or why there is none.
fn op_bin() -> Result<PathBuf, String> {
    let p = std::env::var("LITE_OP_BIN").map_err(|_| "login is off (LITE_OP_BIN is not set)".to_string())?;
    let p = PathBuf::from(p);
    if !p.is_absolute() {
        return Err("LITE_OP_BIN must be a full path".into());
    }
    let real = std::fs::canonicalize(&p).map_err(|e| format!("LITE_OP_BIN: {e}"))?;
    let banned = std::fs::canonicalize("/usr/bin/op").unwrap_or_else(|_| PathBuf::from("/usr/bin/op"));
    if real == banned || real == PathBuf::from("/usr/bin/op") {
        return Err("LITE_OP_BIN points at the real 1Password program; refused in this build".into());
    }
    Ok(real)
}

fn host_of(uri: &str) -> String {
    let rest = uri.split("://").nth(1).unwrap_or("");
    let hp = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hp = hp.rsplit('@').next().unwrap_or("");
    hp.split(':').next().unwrap_or("").trim_end_matches('.').to_lowercase()
}

fn is_ip(h: &str) -> bool {
    h.split('.').count() == 4 && h.split('.').all(|x| !x.is_empty() && x.parse::<u8>().is_ok())
}

/// Round 9 (LITE_LOGIN_STRICT, default on; ledger 176): scheme, host and port of an
/// address, lower case, with the default port filled in. None for an IPv6 address
/// (refused), user info, or anything that is not http(s).
pub fn origin_of(uri: &str) -> Option<(String, String, u16)> {
    let (scheme, rest) = uri.split_once("://")?;
    let scheme = scheme.to_lowercase();
    let def = match scheme.as_str() {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    let hp = rest.split(['/', '?', '#']).next().unwrap_or("");
    if hp.contains('@') || hp.contains('[') || hp.contains(']') || hp.matches(':').count() > 1 {
        return None;
    }
    let (h, port) = match hp.split_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (hp, def),
    };
    let h = h.trim_end_matches('.').to_lowercase();
    if h.is_empty() {
        return None;
    }
    Some((scheme, h, port))
}

fn strict() -> bool {
    std::env::var("LITE_LOGIN_STRICT").as_deref() != Ok("off")
}

/// Strict rule: the item's saved address and the page have the same scheme, host and
/// port exactly.
pub fn origin_ok(item_url: &str, page_url: &str) -> bool {
    match (origin_of(item_url), origin_of(page_url)) {
        (Some(a), Some(b)) => a == b && a.0 == "https",
        _ => false,
    }
}

/// Only one op run at a time (round 9).
static OP_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// May an item saved for `item_host` fill a page on `page_host`? Same host, or the page
/// is below the item's host and the item's host is not a public suffix.
pub fn host_ok(item_host: &str, page_host: &str) -> bool {
    let (i, h) = (item_host.to_lowercase(), page_host.to_lowercase());
    if i.is_empty() || h.is_empty() {
        return false;
    }
    if i == h {
        return true;
    }
    if is_ip(&i) || is_ip(&h) {
        return false;
    }
    let reg = site(&format!("https://{h}/"));
    h.ends_with(&format!(".{i}")) && i.len() >= reg.len() && i.ends_with(&reg)
}

/// Run op with `args`; standard output as text. The child gets no inherited secrets
/// in its arguments (only item ids).
fn run_op(bin: &PathBuf, args: &[&str]) -> Result<String, String> {
    if !strict() {
        let out = std::process::Command::new(bin)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("op did not run: {e}"))?;
        if !out.status.success() {
            return Err(format!("op failed (exit {})", out.status.code().unwrap_or(-1)));
        }
        return String::from_utf8(out.stdout).map_err(|_| "op output is not text".into());
    }
    // Round 9: at most 30 s (LITE_OP_TIMEOUT_S, for tests); the child we started is
    // ended by its own PID when the time is up.
    let limit = std::env::var("LITE_OP_TIMEOUT_S").ok().and_then(|v| v.parse().ok()).unwrap_or(30u64).min(30);
    let mut child = std::process::Command::new(bin)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("op did not run: {e}"))?;
    let mut so = child.stdout.take().ok_or("op has no output")?;
    let reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = std::io::Read::read_to_end(&mut so, &mut b);
        b
    });
    let end = std::time::Instant::now() + Duration::from_secs(limit);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if std::time::Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("op did not answer within {limit} s; stopped"));
            }
        }
    };
    let stdout = reader.join().unwrap_or_default();
    let out = std::process::Output { status, stdout, stderr: vec![] };
    if !out.status.success() {
        return Err(format!("op failed (exit {})", out.status.code().unwrap_or(-1)));
    }
    String::from_utf8(out.stdout).map_err(|_| "op output is not text".into())
}

/// Item list -> (id, title, hosts).
fn items(list: &str) -> Vec<(String, String, Vec<String>)> {
    let v: Value = serde_json::from_str(list).unwrap_or(Value::Null);
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|it| {
                    let hosts = it["urls"]
                        .as_array()
                        .map(|u| u.iter().filter_map(|x| x["href"].as_str()).filter(|h| h.starts_with("https://")).map(host_of).collect())
                        .unwrap_or_default();
                    (it["id"].as_str().unwrap_or("").to_string(), it["title"].as_str().unwrap_or("").to_string(), hosts)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Item list -> (id, title, saved https addresses), for the strict rule.
fn items_urls(list: &str) -> Vec<(String, String, Vec<String>)> {
    let v: Value = serde_json::from_str(list).unwrap_or(Value::Null);
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|it| {
                    let us = it["urls"]
                        .as_array()
                        .map(|u| u.iter().filter_map(|x| x["href"].as_str()).filter(|h| h.starts_with("https://")).map(String::from).collect())
                        .unwrap_or_default();
                    (it["id"].as_str().unwrap_or("").to_string(), it["title"].as_str().unwrap_or("").to_string(), us)
                })
                .collect()
        })
        .unwrap_or_default()
}

enum Got {
    Fail(String),
    Many(Vec<String>),
    Creds { title: String, user: String, pass: String },
}

/// The slow part, on a worker thread: list items, pick one for `host`, read it.
fn fetch(bin: PathBuf, host: String, page: String, want: Option<String>) -> Got {
    let list = match run_op(&bin, &["item", "list", "--categories", "Login", "--format", "json"]) {
        Ok(l) => l,
        Err(e) => return Got::Fail(e),
    };
    let mut m: Vec<(String, String, Vec<String>)> = if strict() {
        // Round 9: the saved address must have the page's scheme, host and port.
        items_urls(&list).into_iter().filter(|(_, _, us)| us.iter().any(|u| origin_ok(u, &page))).collect()
    } else {
        items(&list).into_iter().filter(|(_, _, hs)| hs.iter().any(|ih| host_ok(ih, &host))).collect()
    };
    if let Some(w) = &want {
        m.retain(|(id, t, _)| id == w || t == w);
    }
    match m.len() {
        0 => return Got::Fail(format!("no login item for {host}")),
        1 => {}
        _ => return Got::Many(m.into_iter().map(|(_, t, _)| t).collect()),
    }
    let (id, title, _) = m.remove(0);
    let item = match run_op(&bin, &["item", "get", &id, "--fields", "label=username,label=password", "--reveal", "--format", "json"]) {
        Ok(s) => s,
        Err(e) => return Got::Fail(e),
    };
    let v: Value = serde_json::from_str(&item).unwrap_or(Value::Null);
    let field = |name: &str| {
        v.as_array()
            .and_then(|a| a.iter().find(|f| f["label"] == name || f["id"] == name))
            .and_then(|f| f["value"].as_str())
            .map(String::from)
    };
    match (field("username"), field("password")) {
        (Some(user), Some(pass)) => Got::Creds { title, user, pass },
        _ => Got::Fail("the item has no username and password fields".into()),
    }
}

/// Fill script, run in lite's world with arguments u, p and want (the address).
const FILL_JS: &str = r#"
if (location.href !== want) return {ok: false, error: 'the page changed before filling'};
if (window.top !== window) return {ok: false, error: 'not the top frame'};
const vis = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden'; };
const pw = [...document.querySelectorAll('input[type=password]')].find(vis);
if (!pw) return {ok: false, error: 'no password field in the top frame (a form inside a frame is not filled)'};
const scope = pw.form || document;
const texts = [...scope.querySelectorAll('input')].filter((e) => vis(e) && ['text', 'email', ''].includes((e.getAttribute('type') || '').toLowerCase()));
const before = texts.filter((e) => e.compareDocumentPosition(pw) & Node.DOCUMENT_POSITION_FOLLOWING);
const user = before.length ? before[before.length - 1] : null;
const put = (el, v) => {
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
  el.focus(); set.call(el, v);
  el.dispatchEvent(new Event('input', {bubbles: true})); el.dispatchEvent(new Event('change', {bubbles: true}));
};
if (user) put(user, u);
put(pw, p);
pw.blur();
return {ok: true, user: !!user};
"#;

impl App {
    /// `login [ITEM]`: see the module comment.
    pub fn login_cmd(&self, target: Option<u32>, args: &[String], tx: mpsc::Sender<Value>) {
        let fail = |m: String| {
            let _ = tx.send(json!({"ok":false,"error":m,"next":"litectl snapshot"}));
        };
        let bin = match op_bin() {
            Ok(b) => b,
            Err(e) => return fail(e),
        };
        if self.debug {
            return fail("login is refused when lite runs with --debug (eval could read the field)".into());
        }
        // prod6: the request's tab (a session's own tab may be hidden).
        let Some(id) = target else { return fail("no tab".into()) };
        let (uri, state) = self.with(id, |t| (t.uri.clone(), t.state)).unwrap_or((String::new(), State::Asleep));
        let live = self.view_of(id).and_then(|v| v.uri()).map(|s| s.to_string()).unwrap_or(uri);
        if state != State::Awake {
            return fail(format!("tab {id} is not awake"));
        }
        if !live.starts_with("https://") {
            return fail("login fills only https pages".into());
        }
        let host = host_of(&live);
        if strict() && origin_of(&live).is_none() {
            return fail("login refuses this address (IPv6 or user info in the address)".into());
        }
        if strict() && OP_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return fail("another login is still running; nothing was done".into());
        }
        let want = args.first().cloned();
        let slot: Arc<Mutex<Option<Got>>> = Arc::new(Mutex::new(None));
        let s2 = slot.clone();
        let h2 = host.clone();
        let l2 = live.clone();
        std::thread::spawn(move || {
            let g = fetch(bin, h2, l2, want);
            *s2.lock().unwrap() = Some(g);
            OP_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
        });
        let me = self.me.clone();
        glib::timeout_add_local(Duration::from_millis(20), crate::control::gm("login.rs:299", move || {
            let Some(got) = slot.lock().unwrap().take() else { return glib::ControlFlow::Continue };
            let Some(a) = me.upgrade() else { return glib::ControlFlow::Break };
            let send = |v: Value| {
                let _ = tx.send(v);
            };
            match got {
                Got::Fail(e) => send(json!({"ok":false,"error":e})),
                Got::Many(t) => send(json!({"ok":false,"untrusted":true,"error":"more than one login item matches; name one","items":t,"next":"litectl help # give login the whole name of one of the items below"})),
                Got::Creds { title, user, pass } => {
                    // Same tab, same address as when asked.
                    let now = a.view_of(id).and_then(|v| v.uri()).map(|s| s.to_string()).unwrap_or_default();
                    if a.with(id, |_| ()).is_none() || now != live {
                        send(json!({"ok":false,"error":"the page or tab changed while the item was read; nothing was filled"}));
                        return glib::ControlFlow::Break;
                    }
                    let Some(v) = a.view_of(id) else {
                        send(a.gone(id));
                        return glib::ControlFlow::Break;
                    };
                    let d = glib::VariantDict::new(None);
                    d.insert_value("u", &user.to_variant());
                    d.insert_value("p", &pass.to_variant());
                    d.insert_value("want", &live.to_variant());
                    let argv = d.end();
                    drop(pass);
                    let tx2 = tx.clone();
                    v.call_async_javascript_function(FILL_JS, Some(&argv), Some(WORLD), None, None::<&gtk4::gio::Cancellable>, crate::control::gjs("login.rs:326", move |res| {
                        let r: Value = res.ok().and_then(|x| x.to_json(0)).and_then(|s| serde_json::from_str(s.as_str()).ok()).unwrap_or(Value::Null);
                        let v = if r["ok"] == true {
                            json!({"ok":true,"untrusted":true,"did":format!("filled {} from a 1Password item; the form was not sent", if r["user"] == true {"user name and password"} else {"password"}),"item":title})
                        } else {
                            json!({"ok":false,"error":r["error"].as_str().unwrap_or("fill failed").to_string()})
                        };
                        let _ = tx2.send(v);
                    }));
                    a.note(format!("tab {id}: login filled from a 1Password item"));
                }
            }
            glib::ControlFlow::Break
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn origins() {
        assert!(origin_ok("https://example.org/", "https://example.org/login"));
        assert!(origin_ok("https://example.org:443/", "https://EXAMPLE.org/x"));
        assert!(!origin_ok("https://127.0.0.1:8443/", "https://127.0.0.1:9443/signin"), "port");
        assert!(!origin_ok("https://example.org/", "http://example.org/"), "scheme");
        assert!(!origin_ok("https://example.org/", "https://login.example.org/"), "host");
        assert!(!origin_ok("https://[::1]:8443/", "https://[::1]:8443/"), "ipv6");
        assert!(!origin_ok("https://example.org/", "https://example.org@evil.com/"), "user info");
        assert!(origin_of("https://[::1]/").is_none());
    }
    #[test]
    fn hosts() {
        assert!(host_ok("example.co.uk", "example.co.uk"));
        assert!(host_ok("example.co.uk", "login.example.co.uk"));
        assert!(!host_ok("co.uk", "example.co.uk"), "public suffix");
        assert!(!host_ok("example.co.uk", "example.co.uk.evil.com"), "lookalike");
        assert!(!host_ok("example.co.uk", "examp1e.co.uk"), "lookalike");
        assert!(!host_ok("login.example.com", "example.com"), "parent of the item");
        assert!(!host_ok("example.com", "evilexample.com"));
        assert!(host_ok("127.0.0.1", "127.0.0.1"));
        assert!(!host_ok("127.0.0.1", "127.0.0.2"));
        assert_eq!(host_of("https://user@Example.com:8443/x?y"), "example.com");
    }
}
