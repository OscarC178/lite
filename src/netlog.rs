//! fix3: lite's own record of the requests each tab makes, for `litectl net`, the
//! `failed:` line in action replies and the console hint on a JSON parse failure.
//!
//! Filled from WebKit's resource-load-started signal (every request of the page and its
//! frames: the page itself, sub-resources, fetch/XHR, frame documents). The status code
//! comes from WebKit's own response object, so it is there even where the page's
//! Resource Timing entries leave `responseStatus` empty (WebKitGTK does). A request
//! that never got an answer is marked `network` (with WebKit's reason) or `blocked`
//! (refused by a content blocker); one dropped because the page moved on is
//! `cancelled` and does not count as failed.
//!
//! Cost on a page with no failures: one small record per request (at most KEEP per
//! tab). Only replies with status 400 or more have their first BODY characters kept.

use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::time::Instant;
use webkit6::prelude::*;
use webkit6::{URIRequest, WebResource, WebView};

/// Requests kept per tab (oldest dropped first).
const KEEP: usize = 300;
/// KEEP, or LITE_NET_KEEP (a survey of what pages call wants every request).
fn keep() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| crate::tabs::env_u64("LITE_NET_KEEP", KEEP as u64) as usize)
}
/// Characters of a failed reply's body kept for `net --body N`.
const BODY: usize = 500;
/// Most `failed:` lines in an action reply.
const MOST_LINES: usize = 3;
/// A reply counts for the console hint only if it arrived this recently.
const HINT_SECS: u64 = 5;

/// One request.
struct Row {
    seq: u64,
    at: Instant,
    url: String,
    method: String,
    /// page, frame, fetch, img, css, script, font, or req (not known yet).
    kind: &'static str,
    /// HTTP status (0: no answer yet, or none).
    status: u32,
    mime: String,
    bytes: u64,
    /// When the answer's headers arrived.
    resp_at: Option<Instant>,
    ms: Option<u64>,
    /// "network: REASON", "blocked" or "cancelled".
    fail: Option<String>,
    /// WebKit's handle on a 400+ reply, for `net --body N` (read only when asked).
    res: Option<WebResource>,
    /// Already named in a console hint (each reply explains one failure at most).
    hinted: bool,
}

impl Row {
    /// Failed: status 400 or more, or no answer at all (not counting cancelled loads).
    fn bad(&self) -> bool {
        self.status >= 400 || self.fail.as_deref().map(|f| f != "cancelled").unwrap_or(false)
    }
}

#[derive(Default)]
struct TabNet {
    rows: VecDeque<Row>,
    /// Sequence number of the current page's own request (rows before it are an older page).
    page: u64,
    /// Sequence number of the most recent provisional blocked-frame row added by nav_asked.
    provisional_nav: Option<u64>,
}

thread_local! {
    static LOG: RefCell<HashMap<u32, TabNet>> = RefCell::new(HashMap::new());
    static SEQ: Cell<u64> = const { Cell::new(0) };
}

/// The newest sequence number handed out (an action notes it before it starts).
pub fn seq() -> u64 {
    SEQ.with(|s| s.get())
}

/// Build 10: are scripts or data the page asked for (after request `since`) on their way, or
/// here for under 250 ms (a script an action asked for: 800 ms, as React shows what it brings
/// up to half a second later)? Not pictures, styles, fonts and event streams, and nothing that has
/// been open for over 10 s (a page that is told of news that way).
pub fn running(tab: u32, since: u64) -> bool {
    LOG.with(|l| {
        l.borrow().get(&tab).map(|t| {
            t.rows.iter().rev().take(80).any(|r| {
                let age = r.at.elapsed().as_millis() as u64;
                r.seq > since && r.seq > t.page && matches!(r.kind, "req" | "fetch" | "script") && r.fail.is_none() && age < 10_000
                    && r.mime != "text/event-stream" && r.ms.map(|m| age < m + if since > 0 && r.kind == "script" { 800 } else { 250 }).unwrap_or(true)
            })
        }).unwrap_or(false)
    })
}

/// The tab closed.
pub fn forget(tab: u32) {
    LOG.with(|l| l.borrow_mut().remove(&tab));
}

fn edit(tab: u32, seq: u64, f: impl FnOnce(&mut Row)) {
    LOG.with(|l| {
        if let Some(r) = l.borrow_mut().get_mut(&tab).and_then(|t| t.rows.iter_mut().rev().find(|r| r.seq == seq)) {
            f(r)
        }
    });
}

/// Kind from the answer's type (when the request alone did not say).
fn kind_of(mime: &str, was: &'static str) -> &'static str {
    if was == "page" || was == "frame" {
        return was;
    }
    let m = mime.to_ascii_lowercase();
    if m.starts_with("image/") {
        "img"
    } else if m == "text/css" {
        "css"
    } else if m.contains("javascript") || m.contains("ecmascript") {
        "script"
    } else if m.starts_with("font/") || m.contains("woff") {
        "font"
    } else if was == "req" && !m.is_empty() {
        "fetch"
    } else {
        was
    }
}

/// Copy status, type and size from the resource's answer into its row.
fn take_response(tab: u32, seq: u64, res: &WebResource) {
    let Some(rp) = res.response() else { return };
    let (status, mime, len) = (rp.status_code(), rp.mime_type().map(|m| m.to_string()).unwrap_or_default(), rp.content_length());
    edit(tab, seq, |r| {
        if status > 0 && r.status != status {
            r.status = status;
            r.resp_at = Some(Instant::now());
        }
        if !mime.is_empty() {
            r.kind = kind_of(&mime, r.kind);
            r.mime = mime;
        }
        if len > 0 {
            r.bytes = len;
        }
    });
}

/// Called from resource-load-started: start a row and follow the request to its end.
pub fn watch(tab: u32, view: &WebView, res: &WebResource, req: &URIRequest) {
    let seq = SEQ.with(|s| {
        s.set(s.get() + 1);
        s.get()
    });
    // At most 300 characters kept: a data: address can be megabytes long.
    let url: String = res.uri().map(|u| u.chars().take(300).collect()).unwrap_or_default();
    let method = req.http_method().map(|m| m.to_string()).unwrap_or_else(|| "GET".into());
    let main = view.main_resource().as_ref() == Some(res);
    // Document loads (frames) ask for HTML first; anything else is decided by its answer.
    let accept = req.http_headers().and_then(|h| h.one("Accept")).map(|s| s.to_string()).unwrap_or_default();
    let kind = if main {
        "page"
    } else if accept.starts_with("text/html") {
        "frame"
    } else if accept.starts_with("image/") {
        "img"
    } else if accept.starts_with("text/css") {
        "css"
    } else {
        "req"
    };
    LOG.with(|l| {
        let mut l = l.borrow_mut();
        let t = l.entry(tab).or_default();
        if main {
            t.page = seq;
            // A main-page load to a tracker host was noted as a blocked frame by
            // nav_asked (it cannot tell frames from the main page); revoke only that row.
            if let Some(pseq) = t.provisional_nav.take() {
                if let Some(pos) = t.rows.iter().position(|r| r.seq == pseq && r.fail.as_deref() == Some("blocked") && r.url == url) {
                    if let Some(removed) = t.rows.remove(pos) {
                        if removed.kind == "frame" && crate::modes::tracker_url(&removed.url) {
                            crate::stats::dec("trackers", 1);
                        }
                    }
                }
            }
        }
        t.rows.push_back(Row {
            seq, at: Instant::now(), url, method, kind, status: 0, mime: String::new(), bytes: 0,
            resp_at: None, ms: None, fail: None, res: None, hinted: false,
        });
        while t.rows.len() > keep() {
            t.rows.pop_front();
        }
    });
    // Headers arrived: the status is known from here on (before the body has finished).
    res.connect_response_notify(move |r| take_response(tab, seq, r));
    res.connect_finished(move |r| {
        take_response(tab, seq, r);
        let r = r.clone();
        edit(tab, seq, |x| {
            x.ms = Some(x.at.elapsed().as_millis() as u64);
            // Item 5: keep a handle on a 400+ reply; its body is read from WebKit's own
            // copy only if `net --body N` asks (no new request, no cost until then).
            if x.status >= 400 {
                x.res = Some(r);
            }
        });
    });
    res.connect_failed(move |r, e| {
        take_response(tab, seq, r);
        let m = e.message().to_string();
        let lo = m.to_lowercase();
        // WebKit's words: "The URL was blocked by a content blocker", "Load request cancelled".
        let f = if lo.contains("blocked") {
            "blocked".to_string()
        } else if lo.contains("cancel") {
            "cancelled".to_string()
        } else {
            format!("network: {}", m.chars().take(80).collect::<String>())
        };
        edit(tab, seq, |x| {
            x.ms = Some(x.at.elapsed().as_millis() as u64);
            if x.status == 0 || !f.starts_with("cancelled") {
                x.fail = Some(f);
            }
        });
    });
}

/// A navigation WebKit asked lite about (decide-policy). lite's frame filter (the
/// tracker list, third-party document loads) refuses such a frame before any request,
/// so resource-load-started never fires for it: record it here as blocked, by the same
/// list and the same third-party rule the filter uses. A main-page load to such a host
/// is removed again when it starts (watch).
pub fn nav_asked(tab: u32, view: &WebView, url: &str) {
    if !crate::modes::tracker_url(url) {
        return;
    }
    let top = view.uri().map(|u| u.to_string()).unwrap_or_default();
    if top.is_empty() || crate::tabs::site(&top) == crate::tabs::site(url) {
        return;
    }
    if let Some(pseq) = blocked(tab, url, "frame") {
        LOG.with(|l| {
            l.borrow_mut().entry(tab).or_default().provisional_nav = Some(pseq);
        });
    }
}

/// Hosts of the tracker list this tab's page was refused, as recorded (at most 10).
pub fn blocked_hosts(tab: u32) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    LOG.with(|l| {
        for r in l.borrow().get(&tab).into_iter().flat_map(|t| t.rows.iter().filter(|r| r.seq > t.page && r.fail.as_deref() == Some("blocked"))) {
            let h = r.url.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("").to_string();
            if v.len() < 10 && crate::modes::tracker_url(&r.url) && !v.contains(&h) {
                v.push(h);
            }
        }
    });
    v
}

/// A request the tracker filter refused. WebKit makes no request for it and gives no
/// signal, so it comes from decide-policy (frames) or from the element's own load error
/// (scripts, pictures, style sheets in any frame: LOST_JS). A page's fetch, XHR and beacon
/// leave no trace lite can see. The same address again adds no row.
pub fn blocked(tab: u32, url: &str, kind: &'static str) -> Option<u64> {
    let url: String = url.chars().take(300).collect();
    if LOG.with(|l| l.borrow().get(&tab).map(|t| t.rows.iter().any(|r| r.seq > t.page && r.url == url && r.fail.as_deref() == Some("blocked"))).unwrap_or(false)) {
        return None;
    }
    if crate::modes::tracker_url(&url) {
        crate::stats::inc("trackers", 1);
    } else if kind == "script" {
        crate::stats::inc("scripts", 1);
    }
    let seq = SEQ.with(|s| {
        s.set(s.get() + 1);
        s.get()
    });
    LOG.with(|l| {
        let mut l = l.borrow_mut();
        let t = l.entry(tab).or_default();
        t.rows.push_back(Row {
            seq, at: Instant::now(), url, method: "GET".into(), kind, status: 0, mime: String::new(),
            bytes: 0, resp_at: None, ms: Some(0), fail: Some("blocked".into()), res: None, hinted: false,
        });
        while t.rows.len() > keep() {
            t.rows.pop_front();
        }
    });
    Some(seq)
}

fn short(u: &str, n: usize) -> String {
    if u.chars().count() > n {
        u.chars().take(n - 1).collect::<String>() + "…"
    } else {
        u.to_string()
    }
}

/// One line of `net`: `#SEQ STATUS KIND METHOD SIZE TIME TYPE URL`.
fn line(r: &Row) -> String {
    let st = match (&r.fail, r.status) {
        (Some(f), 0) if f == "blocked" => if crate::modes::tracker_url(&r.url) { "blocked tracker" } else { "blocked" }.to_string(),
        (Some(f), 0) if f == "cancelled" => "cancelled".to_string(),
        (Some(f), 0) => format!("failed ({f})"),
        (_, 0) => "waiting".to_string(),
        (_, s) => s.to_string(),
    };
    let ms = r.ms.map(|m| format!(" {m}ms")).unwrap_or_default();
    let size = if r.bytes > 0 { format!(" {:.1}KB", r.bytes as f64 / 1024.0) } else { String::new() };
    let mime = if r.mime.is_empty() { String::new() } else { format!(" {}", r.mime) };
    format!("#{} {st} {} {}{size}{ms}{mime} {}", r.seq, r.kind, r.method, short(&r.url, 150))
}

/// `failed:` lines for an action reply: requests started after `since` that failed.
/// At most MOST_LINES lines; empty when nothing failed.
/// The site of an address: the last two labels of its host ("log.example.com" -> "example.com").
fn site_of(url: &str) -> String {
    let host = url.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("");
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() <= 2 || parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())) { host.to_string() } else { parts[parts.len() - 2..].join(".") }
}

pub fn failed_since(tab: u32, since: u64) -> Vec<String> {
    let bad: Vec<String> = LOG.with(|l| {
        l.borrow().get(&tab).map(|t| {
            t.rows.iter().filter(|r| r.seq > since && r.bad()).map(|r| {
                // "404 GET URL", "blocked GET URL", "network error GET URL (reason)".
                match (&r.fail, r.status) {
                    (Some(f), 0) if f.starts_with("network: ") => format!("network error {} {} ({})", r.method, short(&r.url, 150), &f[9..]),
                    (Some(f), 0) => format!("{f} {} {}", r.method, short(&r.url, 150)),
                    (_, s) => format!("{s} {} {}", r.method, short(&r.url, 150)),
                }
            }).collect()
        }).unwrap_or_default()
    });
    // Evals 4: a request to another site that never got an answer (a blocked tracker, an
    // analytics host that is down) was listed after every action on the page. Those are
    // now one count; failures on the page's own site and every 400+ answer stay listed.
    let own = LOG.with(|l| l.borrow().get(&tab).and_then(|t| t.rows.iter().rev().find(|r| r.kind == "page").map(|r| site_of(&r.url)))).unwrap_or_default();
    let (mut bad, mut elsewhere) = (bad, 0usize);
    if !own.is_empty() {
        let n0 = bad.len();
        bad.retain(|l| !(l.starts_with("network error ") || l.starts_with("blocked ")) || l.split(' ').find(|w| w.starts_with("http")).map(|u| site_of(u) == own).unwrap_or(true));
        elsewhere = n0 - bad.len();
    }
    if elsewhere > 0 {
        bad.push(format!("{elsewhere} request(s) to other sites got no answer (trackers, mostly; litectl net --failed lists them)"));
    }
    if bad.len() <= MOST_LINES {
        return bad;
    }
    let mut v: Vec<String> = bad[..MOST_LINES - 1].to_vec();
    v.push(format!("and {} more (litectl net --failed)", bad.len() - (MOST_LINES - 1)));
    v
}

/// `net --body N`: the first BODY characters of request N's reply (400+ only), read
/// from WebKit's own copy. WebKit keeps none for some replies (fetch/XHR): then a note.
fn body(tab: u32, n: u64, done: Box<dyn FnOnce(Value)>) {
    let got = LOG.with(|l| l.borrow().get(&tab).and_then(|t| t.rows.iter().find(|r| r.seq == n)).map(|r| (line(r), r.res.clone())));
    let Some((head, res)) = got else {
        return done(json!({"ok":false,"error":format!("no request #{n} kept for this tab"),"next":"litectl net --failed"}));
    };
    let Some(res) = res else {
        return done(json!({"ok":true,"untrusted":true,"request":head,"note":"no body kept: only replies with status 400 or more"}));
    };
    res.data(None::<&gtk4::gio::Cancellable>, move |d| {
        // WebKit answers an empty copy as one NUL byte: count that as none.
        let b: Vec<u8> = d.unwrap_or_default().into_iter().filter(|c| *c != 0).collect();
        if b.is_empty() {
            return done(json!({"ok":true,"untrusted":true,"request":head,
                "note":"no body: WebKit kept no copy of this reply (it keeps none for fetch/XHR replies)"}));
        }
        let s: String = String::from_utf8_lossy(&b[..b.len().min(BODY * 4)]).chars().take(BODY).collect();
        done(json!({"ok":true,"untrusted":true,"request":head,"body":s}))
    });
}

/// The reply to `net [N] [--failed] [--hosts] [--body N]` (`done` is called once).
pub fn cmd(tab: u32, args: &[String], done: Box<dyn FnOnce(Value)>) {
    let failed = args.iter().any(|a| a == "--failed");
    if let Some(i) = args.iter().position(|a| a == "--body") {
        return match args.get(i + 1).and_then(|x| x.trim_start_matches('#').parse::<u64>().ok()) {
            Some(n) => body(tab, n, done),
            None => done(json!({"ok":false,"error":"usage: net --body N (N: the #number net shows)","next":"litectl net --failed"})),
        };
    }
    // `net --hosts`: every other site's host this page called, with what for and how often.
    if args.iter().any(|a| a == "--hosts") {
        let rows = LOG.with(|l| {
            let l = l.borrow();
            let Some(t) = l.get(&tab) else { return vec![] };
            let own = t.rows.iter().rev().find(|r| r.kind == "page").map(|r| crate::tabs::site(&r.url)).unwrap_or_default();
            let mut by: std::collections::BTreeMap<String, (usize, std::collections::BTreeSet<&str>)> = Default::default();
            for r in t.rows.iter().filter(|r| r.seq >= t.page && r.url.starts_with("http") && crate::tabs::site(&r.url) != own) {
                let h = r.url.split("://").nth(1).unwrap_or("").split(['/', '?', '#', ':']).next().unwrap_or("").to_string();
                let e = by.entry(h).or_default();
                e.0 += 1;
                e.1.insert(r.kind);
            }
            by.into_iter().map(|(h, (n, k))| format!("{h} {n} {}", k.into_iter().collect::<Vec<_>>().join(","))).collect::<Vec<_>>()
        });
        return done(json!({"ok":true,"untrusted":true,"total":rows.len(),"rows":rows}));
    }
    let n = args.iter().find_map(|a| a.parse::<usize>().ok()).unwrap_or(30).max(1);
    let v = LOG.with(|l| {
        let l = l.borrow();
        let empty = TabNet::default();
        let t = l.get(&tab).unwrap_or(&empty);
        let rows: Vec<&Row> = t.rows.iter().filter(|r| r.seq >= t.page && (!failed || r.bad())).collect();
        let total = rows.len();
        let shown: Vec<String> = rows[total.saturating_sub(n)..].iter().map(|r| line(r)).collect();
        let mut v = json!({"ok":true,"untrusted":true,"total":total,"shown":shown.len(),"rows":shown});
        if failed && total > 0 {
            v["note"] = "failed = status 400 or more, network (no answer) or blocked; litectl net --body N shows the start of a 400+ reply".into();
        }
        v
    });
    done(v)
}

/// Item 3: a console line that reports a JSON parse failure gets a short hint when this
/// tab's page has just received a reply that was 400+ or not JSON (a fetch-type request,
/// answered within HINT_SECS, not yet used for a hint). No such reply: no hint.
pub fn hint(tab: u32, line: &str) -> String {
    let parse = ["The string did not match the expected pattern", "JSON Parse error", "is not valid JSON", "Unexpected token"];
    if !(line.starts_with("unhandled rejection:") || line.starts_with("error:")) || !parse.iter().any(|p| line.contains(p)) {
        return line.to_string();
    }
    let got = LOG.with(|l| {
        let mut l = l.borrow_mut();
        let t = l.get_mut(&tab)?;
        let page = t.page;
        let r = t.rows.iter_mut().rev().find(|r| {
            let jsonish = r.mime.contains("json");
            r.seq >= page
                && !r.hinted
                && matches!(r.kind, "fetch" | "req")
                && r.resp_at.map(|a| a.elapsed().as_secs() < HINT_SECS).unwrap_or(false)
                && (r.status >= 400 || !jsonish)
        })?;
        r.hinted = true;
        let what = if r.mime == "text/html" { "HTML".to_string() } else if r.mime.is_empty() { "no type".to_string() } else { r.mime.clone() };
        let not = if r.mime.contains("json") { "" } else { ", not JSON" };
        Some(format!(" (likely: the reply to {} was {} {what}{not})", short(&r.url, 120), r.status))
    });
    match got {
        Some(h) => format!("{line}{h}"),
        None => line.to_string(),
    }
}
