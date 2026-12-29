//! Agent commands (Part B): snapshot, read, click, fill, press, console, net.
//!
//! How it fits together:
//!   - All page work happens in src/agent.js, in lite's isolated script world, so the
//!     page cannot see it. Rust calls it with call_async_javascript_function and gets a
//!     plain object back.
//!   - Commands act on the visible tab. Using one marks that tab "agent attached", which
//!     keeps it awake (A4); the mark moves when the agent moves to another tab.
//!   - Refs: agent.js numbers elements and never reuses a number in a document. lite
//!     stores the document id of the agent's last snapshot; actions carry it, and
//!     agent.js refuses them if the page has changed since (B3).
//!   - Settle (B4, idea 23): snapshot/read first wait until the page is not loading
//!     and the DOM has been quiet for 300 ms (5 s at most). Actions do the same after
//!     acting, then reply with what changed.

use crate::control::Request;
use crate::tabs::{App, State, WORLD};
use gtk4::{gio, glib};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webkit6::prelude::*;
use webkit6::WebView;

/// DOM must be quiet this long before we call the page settled: 300 ms (B4; 50 was tried on 26 Dec and gave a snapshot with no controls on GitHub in 1 of 6 opens), or
/// LITE_QUIET_MS for experiments (read once at start).
fn quiet_ms() -> u64 {
    static Q: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *Q.get_or_init(|| std::env::var("LITE_QUIET_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(300))
}
fn settle_log() -> bool {
    static Q: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *Q.get_or_init(|| std::env::var("LITE_SETTLE_LOG").is_ok())
}
fn load_work_ms() -> u64 {
    std::env::var("LITE_LOAD_WORK_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(700)
}

/// LITE_LOAD_CLOCK (on): a read's waits count from the page's load event. `off`: from the
/// start of each wait, as before.
fn load_clock() -> bool {
    static Q: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *Q.get_or_init(|| crate::tabs::setting("LITE_LOAD_CLOCK", true))
}

fn read_cap_ms() -> u64 {
    static Q: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *Q.get_or_init(|| std::env::var("LITE_READ_CAP_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(1000).clamp(300, 5000))
}
/// Longest we wait for a page to settle.
const CAP: Duration = Duration::from_secs(5);

/// Speed round: after an action whose timers, frames and requests have all finished, the
/// page must be still this long before we reply: LITE_STILL_MS, default 16 ms (one frame);
/// 50 ms with LITE_CALM=off (round 9).
fn still_ms() -> u64 {
    static Q: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *Q.get_or_init(|| std::env::var("LITE_STILL_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(16))
}

/// Called once the page has settled: (app, milliseconds waited, hit the 5 s cap).
type Done = Box<dyn FnOnce(&App, u64, bool)>;
/// r9t frames: `Done` plus the frames' text as a JSON object for agent.js ("null"
/// when the page has no linked frames).
type DoneF = Box<dyn FnOnce(&App, u64, bool, String)>;
/// Stands for the frames' JSON in a call string until it is known (a raw \u{1} never
/// appears in JSON-quoted user text, which escapes it).
const FMARK: &str = "\u{1}F\u{1}";

/// MIME type for `upload`, inferred from lowercase file extension (without leading dot).
pub fn upload_mime(ext: &str) -> &'static str {
    match ext {
        // Video
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "m4v" => "video/x-m4v",
        "ogv" => "video/ogg",
        // Image
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        // Audio
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        // Documents & data
        "txt" => "text/plain",
        "md" => "text/markdown",
        "pdf" => "application/pdf",
        "csv" => "text/csv",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

/// Upload size limit in MB (LITE_UPLOAD_MAX_MB, default 50).
fn upload_max_mb() -> u64 {
    std::env::var("LITE_UPLOAD_MAX_MB").ok().and_then(|v| v.parse::<u64>().ok()).filter(|&n| n > 0).unwrap_or(50)
}

/// Work item 8: LITE_FAST_ACT=on makes click/fill/press reply without the quiet wait
/// (snapshot and read keep it). Off by default; `--fast` opts in per command.
pub fn fast_act() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| crate::tabs::setting("LITE_FAST_ACT", false))
}

/// Remove `--fast` from action args without touching `--confirm` or control names.
pub fn take_fast(args: &mut Vec<String>) -> bool {
    let had = args.iter().any(|a| a == "--fast");
    if had {
        args.retain(|a| a != "--fast");
    }
    had
}

/// Work item 7: wait time limits. Default 5 s, never more than 30 s.
const WAIT_DEFAULT_MS: u64 = 5000;
const WAIT_MAX_MS: u64 = 30_000;

/// What to wait for: `text` to appear (or to be gone), at most `ms`.
#[derive(Clone, Debug, PartialEq)]
pub struct WaitSpec {
    pub text: String,
    pub gone: bool,
    /// "after" (ignore text there before the last action), "now", or "action"
    /// (started by act() itself).
    pub mode: &'static str,
    pub ms: u64,
    /// Set when the asked limit was over 30 s and was cut.
    pub capped: bool,
    /// r9t: match letter case exactly (`--case`); by default case is ignored.
    pub exact: bool,
}

/// Split `--wait TEXT`, `--wait-gone TEXT`, `--timeout S`, `--gone`, `--now` out of
/// `args`. Returns the remaining args and the wait (if any). For the stand-alone
/// `wait` command the text is the remaining words.
pub fn take_wait(args: &[String], standalone: bool) -> (Vec<String>, Option<WaitSpec>) {
    let (mut rest, mut text, mut gone, mut now, mut secs) = (vec![], None::<String>, false, false, None::<f64>);
    let mut exact = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--wait" | "--wait-gone" if i + 1 < args.len() => {
                // fix2 (bug 1): the text is every word up to the next --flag, so
                // `--wait Frame hello Ada` (unquoted, or split by `steps`) waits for all
                // three words, not just "Frame".
                let end = args[i + 1..].iter().position(|x| x.starts_with("--")).map(|k| i + 1 + k).unwrap_or(args.len()).max(i + 2);
                text = Some(args[i + 1..end].join(" "));
                gone = a == "--wait-gone";
                i = end;
                continue;
            }
            "--timeout" if i + 1 < args.len() => {
                secs = args[i + 1].trim_end_matches('s').parse().ok();
                i += 2;
                continue;
            }
            "--gone" if standalone => gone = true,
            // r9t: exact letter case (for `wait` and for --wait on actions).
            "--case" => exact = true,
            "--now" if standalone => now = true,
            _ => rest.push(args[i].clone()),
        }
        i += 1;
    }
    if standalone && text.is_none() && !rest.is_empty() {
        text = Some(rest.join(" "));
        rest.clear();
    }
    // r9u fix8 (LITE_FIX8): `wait TEXT --now` (litectl's check of an until/if condition)
    // may ask for as little as 10 ms, so a false condition costs 10 ms, not 100 ms, each
    // time a loop looks. Other waits keep the 100 ms floor.
    let floor = if now && standalone { 10.0 } else { 100.0 };
    let want = secs.map(|s| (s * 1000.0).max(floor) as u64).unwrap_or(WAIT_DEFAULT_MS);
    let spec = text.filter(|t| !t.trim().is_empty()).map(|t| WaitSpec {
        text: t,
        gone,
        mode: if !standalone { "action" } else if now { "now" } else { "after" },
        ms: want.min(WAIT_MAX_MS),
        capped: want > WAIT_MAX_MS,
        exact,
    });
    (rest, spec)
}

/// Parse a ref the way agents tend to write it: 12, [12], @12, e12.
pub fn parse_ref(s: &str) -> Option<u32> {
    s.trim().trim_start_matches(['[', '@', 'e']).trim_end_matches(']').parse().ok()
}

/// Is this word a tab-qualified ref (`2:7`, `t2:[7]`)? Only when both sides are numbers:
/// a control's name with a colon in it (`Done: Buy rope`, `Region:`) is a name. The same
/// rule as `is_ref` in litectl. Before, any colon made `click NAME` ask for a ref.
pub fn is_tab_ref(s: &str) -> bool {
    s.split_once(':').map(|(t, r)| t.trim_start_matches('t').parse::<u32>().is_ok() && parse_ref(r).is_some()).unwrap_or(false)
}

thread_local! {
    // prod3 (fault C3): the lines of frame controls that have the name of the `click NAME`
    // about to run (set just before it runs, taken by it).
    pub static FRAME_HITS: RefCell<Vec<String>> = RefCell::new(vec![]);
}

/// Value of a `--flag N` argument.
fn flag_num(args: &[String], f: &str) -> Option<u64> {
    args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok())
}

/// First line of `net`, `console` and `scripts` on a crashed tab.
const RECORDS: &str = "tab crashed; records up to the crash";

impl App {
    /// Run `body` (an async function body) in lite's world and hand back its result as JSON.
    pub fn js(&self, v: &WebView, body: String, cb: impl FnOnce(Result<Value, String>) + 'static) {
        // prod5 (fault 4, LITE_JS_DEADLINE): a page whose own scripts keep its main thread
        // busy (CNN, 26 s) answered lite's script only when it was free, so a reply could
        // take 30-60 s or never come. Now the callback gets an error after
        // LITE_JS_TIMEOUT_MS (15000); a late real answer is dropped. The callback runs
        // once either way.
        let slot: Rc<RefCell<Option<Box<dyn FnOnce(Result<Value, String>)>>>> = Rc::new(RefCell::new(Some(Box::new(cb))));
        // Loop 3 (red team 20): the deadline timer is removed when the answer comes.
        // Before, each of lite's script calls left a 15 s timer behind (a settling
        // action makes about 60 calls a second).
        let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
        {
            let ms = std::env::var("LITE_JS_TIMEOUT_MS").ok().and_then(|x| x.parse::<u64>().ok()).unwrap_or(15_000).max(1000);
            let s2 = slot.clone();
            let t2 = timer.clone();
            let sid = glib::timeout_add_local_once(Duration::from_millis(ms), crate::control::g0("drive.rs:174", move || {
                t2.borrow_mut().take(); // fired: nothing to remove later
                if let Some(cb) = s2.borrow_mut().take() {
                    let e = format!("the page did not answer lite within {} s (its own scripts are keeping it busy); an action may still take effect when it frees: check with snapshot", ms / 1000);
                    let _ = crate::control::catch("page script deadline", move || cb(Err(e)));
                }
            }));
            *timer.borrow_mut() = Some(sid);
        }
        let cb = move |r: Result<Value, String>| {
            if let Some(sid) = timer.borrow_mut().take() {
                sid.remove();
            }
            let taken = slot.borrow_mut().take();
            if let Some(cb) = taken {
                cb(r)
            }
        };
        v.call_async_javascript_function(&body, None, Some(WORLD), None, None::<&gio::Cancellable>, crate::control::gjs("drive.rs:187", move |res| {
            let r = match res {
                Ok(val) => Ok(val.to_json(0).and_then(|s| serde_json::from_str(s.as_str()).ok()).unwrap_or(Value::Null)),
                Err(e) => {
                    // prod5: the raw WebKit words go to lite's log for diagnosis.
                    use std::io::Write;
                    let _ = writeln!(std::io::stderr(), "lite: page script error: {e}");
                    Err(plain_js_error(&e.to_string()))
                }
            };
            // prod5 (fault 1): this runs inside a GIO callback (C), where a panic would
            // abort the browser; a caught one drops this command's reply instead (its
            // client gets `error: internal ...`).
            {
                if let Err(e) = crate::control::catch("page script result", move || cb(r)) {
                    crate::control::CAUGHT.with(|c| c.borrow_mut().push(e));
                }
            }
        }));
    }

    /// Wait until tab `id` is not loading and its DOM has been quiet for 300 ms, but
    /// never less than `min` and never more than 5 s. A watchdog answers at the cap even
    /// if a script call never returns (for example while the page is being replaced).
    pub fn settle(&self, id: u32, min: Duration, done: Done) {
        self.settle_q(id, min, quiet_ms(), done)
    }

    /// r9t frames: `settle`, then gather what the page's frames hold (at once when the
    /// page has none, so pages without frames pay nothing).
    fn settle_f(&self, id: u32, done: DoneF) {
        self.settle_fi(id, false, done)
    }

    /// fix2: `settle_f`, with frames' control lines carrying element ids when `ids`.
    fn settle_fi(&self, id: u32, ids: bool, done: DoneF) {
        self.settle_ready(id, Box::new(move |a, ms, capped| crate::frames::dumps(a, id, ids, move |a, f| done(a, ms, capped, f))))
    }

    /// Build 10: `settle` for a read: then ready_gate, whose answer goes into the reply (READY).
    fn settle_ready(&self, id: u32, done: Done) {
        self.settle(id, Duration::ZERO, Box::new(move |a, ms, capped| {
            a.ready_gate(id, Instant::now(), None, true, false, Box::new(move |a, r| {
                READY.with(|m| m.borrow_mut().insert(id, r));
                done(a, ms, capped)
            }))
        }))
    }

    /// Build 10: before a reply, ask the page whether what it shows is the page its address
    /// names (agent.js ready), every 50 ms while it says to wait (3 s at most, its own clock).
    /// `since`: the newest request before the action. `done` gets the page's last answer.
    fn ready_gate(&self, id: u32, t0: Instant, since: Option<u64>, page: bool, waited: bool, done: Box<dyn FnOnce(&App, Value)>) {
        let Some(v) = self.view_of(id) else { return done(self, Value::Null) };
        // A page load took over: the usual wait is for that.
        if v.is_loading() && (waited || since.is_some()) {
            let done: Done = Box::new(move |a, _, _| done(a, Value::Null));
            // (`page` is off when the next step waits for that page itself: loaded is enough)
            return if page { self.settle(id, Duration::ZERO, done) } else { self.settle_loaded(id, t0, done) };
        }
        let busy = crate::netlog::running(id, 0);
        let act = since.map(|s| crate::netlog::running(id, s)).unwrap_or(false);
        let me = self.me.clone();
        self.js(&v, format!("const l = window.__lite; return l && l.ready ? l.ready({busy}, {act}, {page}) : null"), move |r| {
            let Some(a) = me.upgrade() else { return };
            let r = r.unwrap_or(Value::Null);
            if settle_log() {
                eprintln!("ready tab {id} at {} ms busy={busy} act={act} page={page} {r}", t0.elapsed().as_millis());
            }
            if r["wait"] == true && t0.elapsed() < Duration::from_millis(3500) {
                glib::timeout_add_local_once(Duration::from_millis(50), crate::control::g0("drive.rs:ready_gate", move || {
                    if let Some(a) = me.upgrade() {
                        a.ready_gate(id, t0, since, page, true, done)
                    }
                }));
            } else if waited && r["s"] == "ok" {
                // It came: the rest of it may come in parts.
                a.settle(id, Duration::ZERO, Box::new(move |a, _, _| done(a, r)))
            } else {
                done(&a, r)
            }
        });
    }

    /// r9t frames: read REF / read --section REF for a ref inside a frame.
    fn frame_read(&self, id: u32, n: u32, op: &str, from: u64, send: Rc<dyn Fn(Value)>) {
        let Some((fid, _, url)) = crate::frames::by_k(id, n / crate::frames::BASE) else {
            return send(json!({"ok":false,"tab":id,"error":format!("no [{n}]: its frame has gone or loaded a new page"),"next":"litectl snapshot"}));
        };
        crate::frames::request(self, id, &fid, json!({"op":op,"n":n,"from":from}), 4000, move |_a, res| match res {
            Some(Value::Object(mut o)) if o.get("replaced").is_none() => {
                o.remove("doc");
                if o.get("ok") != Some(&Value::Bool(false)) {
                    o.insert("ok".into(), true.into());
                    o.insert("untrusted".into(), true.into());
                    o.insert("frame".into(), crate::frames::label(&url).into());
                }
                o.insert("tab".into(), id.into());
                send(Value::Object(o))
            }
            _ => send(json!({"ok":false,"tab":id,"error":"the frame did not answer; it may be loading a new page","next":"litectl snapshot"})),
        });
    }

    /// Build 9: ask every 25 ms whether the named control can be used; `done` once, when it
    /// can. Ends by itself when `slot` is taken (the page went quiet first) or after 5 s.
    fn act_tick<S: 'static>(&self, id: u32, t0: Instant, ask: String, slot: Rc<RefCell<Option<S>>>, done: Rc<dyn Fn(u64)>) {
        if slot.borrow().is_none() || t0.elapsed() >= CAP {
            return;
        }
        let Some(v) = self.view_of(id) else { return };
        let me = self.me.clone();
        let later = {
            let (me, ask, slot, done) = (me.clone(), ask.clone(), slot.clone(), done.clone());
            move || {
                glib::timeout_add_local_once(Duration::from_millis(25), crate::control::g0("drive.rs:act_tick", move || {
                    if let Some(a) = me.upgrade() {
                        a.act_tick(id, t0, ask, slot, done)
                    }
                }));
            }
        };
        if v.is_loading() {
            return later();
        }
        self.js(&v, ask, move |r| {
            let Some(a) = me.upgrade() else { return };
            // Only the page that was asked for may answer (as in settle_tick).
            let here = a.view_of(id).and_then(|v| v.uri()).map(|u| u.split('#').next().unwrap_or("").to_string());
            let want = a.with(id, |t| t.uri.split('#').next().unwrap_or("").to_string());
            let go = r.as_ref().ok().map(|x| x["go"] == true && x["href"].as_str().is_some() && x["href"].as_str() == here.as_deref() && here == want).unwrap_or(false);
            if !go || a.view_of(id).map(|v| v.is_loading()).unwrap_or(true) {
                return later();
            }
            let end = move |_: &App| done(t0.elapsed().as_millis() as u64);
            // The one check a page gets before its first command (lean.rs) comes first still.
            if a.way_unchecked(id) {
                let gen = a.with(id, |t| t.nav_gen);
                return a.way_check(id, Box::new(move |a: &App| {
                    a.with(id, |t| if Some(t.nav_gen) == gen { t.way.checked = gen });
                    // Loaded again in full: the usual wait answers for that page.
                    if a.with(id, |t| t.nav_gen) == gen && !a.view_of(id).map(|v| v.is_loading()).unwrap_or(true) {
                        end(a)
                    }
                }));
            }
            end(&a)
        });
    }

    /// Build 9: an action that loaded a new page, when the next step waits for something of
    /// its own there: reply once that page has loaded, with no quiet time.
    fn settle_loaded(&self, id: u32, t0: Instant, done: Done) {
        let Some(v) = self.view_of(id) else { return done(self, t0.elapsed().as_millis() as u64, true) };
        let me = self.me.clone();
        if t0.elapsed() >= CAP {
            return done(self, t0.elapsed().as_millis() as u64, true);
        }
        let again = move |done: Done| {
            glib::timeout_add_local_once(Duration::from_millis(15), crate::control::g0("drive.rs:settle_loaded", move || {
                if let Some(a) = me.upgrade() {
                    a.settle_loaded(id, t0, done)
                }
            }));
        };
        if v.is_loading() {
            return again(done);
        }
        let me = self.me.clone();
        self.js(&v, "return window.__lite ? window.__lite.idle() : null".into(), move |r| {
            let Some(a) = me.upgrade() else { return };
            let here = a.view_of(id).and_then(|v| v.uri()).map(|u| u.split('#').next().unwrap_or("").to_string());
            // Loaded since the action, and the page the tab is at.
            let new = r.as_ref().ok().map(|x| x["ready"] == "complete" && x["href"].as_str() == here.as_deref()
                && x["sl"].as_i64().map(|s| s >= 0 && (s as u128) < t0.elapsed().as_millis()).unwrap_or(false)).unwrap_or(false);
            if new {
                return done(&a, t0.elapsed().as_millis() as u64, false);
            }
            // Not a new page after all (a download, a stopped load): the usual wait decides.
            if t0.elapsed() > Duration::from_millis(1500) && !a.view_of(id).map(|v| v.is_loading()).unwrap_or(false) {
                return a.settle(id, Duration::from_millis(quiet_ms()), done);
            }
            again(done)
        });
    }

    /// `settle` with its own quiet time (0 = reply as soon as the page is not loading).
    pub fn settle_q(&self, id: u32, min: Duration, quiet: u64, done: Done) {
        let t0 = Instant::now();
        let slot: Rc<RefCell<Option<Done>>> = Rc::new(RefCell::new(Some(done)));
        let (me, s) = (self.me.clone(), slot.clone());
        glib::timeout_add_local_once(CAP + Duration::from_millis(250), crate::control::g0("drive.rs:255", move || {
            if let (Some(a), Some(d)) = (me.upgrade(), s.borrow_mut().take()) {
                d(&a, t0.elapsed().as_millis() as u64, true)
            }
        }));
        self.settle_tick(id, t0, min, quiet, slot);
    }

    fn settle_tick(&self, id: u32, t0: Instant, min: Duration, quiet_want: u64, slot: Rc<RefCell<Option<Done>>>) {
        if slot.borrow().is_none() {
            return; // the watchdog already answered
        }
        let finish = |a: &App, capped: bool| {
            if let Some(d) = slot.borrow_mut().take() {
                d(a, t0.elapsed().as_millis() as u64, capped)
            }
        };
        let Some(v) = self.view_of(id) else { return finish(self, true) };
        if t0.elapsed() >= CAP {
            return finish(self, true);
        }
        let again = {
            let (me, slot) = (self.me.clone(), slot.clone());
            move || {
                glib::timeout_add_local_once(Duration::from_millis(15), crate::control::g0("drive.rs:279", move || {
                    if let Some(a) = me.upgrade() {
                        a.settle_tick(id, t0, min, quiet_want, slot)
                    }
                }));
            }
        };
        // Loop 2: a page whose adverts keep it "loading" for a minute made every read in
        // that time wait the whole 5 s (a quiz loop: 15 s a round). Once its own
        // document is read in (readyState past "loading"), such a page gets 2 s.
        let loading = v.is_loading();
        if loading && (!min.is_zero() || t0.elapsed() < Duration::from_millis(2 * read_cap_ms())) {
            return again();
        }
        let me = self.me.clone();
        let slot2 = slot.clone();
        self.js(&v, "return window.__lite ? window.__lite.idle() : null".into(), move |r| {
            // ...and only the page that was asked for: while it has not arrived, the
            // script that answers here is the previous page's (prod5 stale guard).
            let here = me.upgrade().and_then(|a| a.view_of(id)).and_then(|v| v.uri()).map(|u| u.split('#').next().unwrap_or("").to_string());
            let arrived = r.as_ref().ok().map(|x| (x["ready"] == "interactive" || x["ready"] == "complete") && x["href"].as_str().map(|h| h.starts_with("http")).unwrap_or(false) && x["href"].as_str() == here.as_deref()).unwrap_or(false);
            // LITE_SETTLE_LOG=1: what each look at the page said, in lite.log (to trace a slow read).
            if settle_log() {
                eprintln!("settle tab {id} at {} ms (clock {}) loading={loading} {}", t0.elapsed().as_millis(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % 100000).unwrap_or(0),
                    r.as_ref().map(|x| x.to_string()).unwrap_or_else(|e| format!("error {e}")));
            }
            if loading && !arrived {
                return again();
            }
            let Some(a) = me.upgrade() else { return };
            // No agent script (about:blank and the like): nothing to wait for, unless the
            // tab was asked for a real page that has not started loading yet (a new
            // tab's web process can take a moment; replying now gave "no agent script").
            let not_started = {
                let want = a.with(id, |t| t.uri.clone()).unwrap_or_default();
                let now = a.view_of(id).and_then(|v| v.uri()).map(|u| u.to_string()).unwrap_or_default();
                want != "about:blank" && !want.is_empty() && (now.is_empty() || now == "about:blank")
            };
            // fix2: with a content filter on the tab (now in every mode, to block ad frames)
            // WebKit starts a new tab's load a moment after the address is set, so "not
            // loading and no agent script" can come just before the load: wait if the load
            // has begun by now, or for the first 600 ms of a web address.
            let late_start = {
                let loading_now = a.view_of(id).map(|v| v.is_loading()).unwrap_or(false);
                let web = a.view_of(id).and_then(|v| v.uri()).map(|u| u.starts_with("http")).unwrap_or(false);
                loading_now || (web && t0.elapsed() < Duration::from_millis(600))
            };
            // Mac checks: WKWebView runs lite's script in about:blank too, so the answer there
            // is not "no script" but a finished blank page, and the first `look` after a start
            // was answered with it before the load had begun (fix10, prod3_targets and
            // prod5_stale on the Mac). A blank page counts as no answer here.
            let on_blank = match &r {
                Ok(Value::Null) => true,
                Ok(x) => x["href"].as_str().map(|h| h.starts_with("about:")).unwrap_or(false),
                Err(_) => false,
            };
            // Mac checks, second run: there the view already names the asked-for address while
            // its script still answers from the blank page, and a cold start's filters took
            // 0.9 s, past late_start's 600 ms. A web address asked for and a blank page
            // answering is "not arrived" for the whole 3 s on the Mac.
            let want_web = cfg!(target_os = "macos") && a.with(id, |t| t.uri.starts_with("http")).unwrap_or(false);
            if on_blank && (not_started || late_start || want_web) && t0.elapsed() < Duration::from_secs(3) {
                return again();
            }
            let since_load = r.as_ref().ok().and_then(|x| x["sl"].as_i64()).filter(|s| *s >= 0 && load_clock()).map(|s| s as u64);
            // An action's wait (min above 0) that ended on a page loaded since the action: that
            // page is read like any newly opened one, not held to the action's longer rules.
            let new_page = since_load.map(|s| (s as u128) < t0.elapsed().as_millis()).unwrap_or(false);
            let free = min.is_zero() || new_page;
            let quiet = match &r {
                Ok(Value::Null) => u64::MAX,
                Ok(x) => x["ms"].as_u64().unwrap_or(0),
                Err(_) => 0,
            };
            // Web test 33: something is fading in or out (agent.js movingNow): up to 700 ms.
            if t0.elapsed() < Duration::from_millis(700) && r.as_ref().ok().map(|x| x["moving"] == true).unwrap_or(false) {
                return again();
            }
            // Speed round: a web page with no text and no controls yet (IMDb and Stack
            // Overflow start that way) gets up to 2.5 s to show something.
            if quiet_want == quiet_ms() && t0.elapsed() < Duration::from_millis(2500)
                && r.as_ref().ok().map(|x| x["blank"] == true).unwrap_or(false) {
                return again();
            }
            // Idea 1: after a settled smart action on this same document, a snapshot or
            // read needs only 50 ms of quiet (the action's causes are already followed).
            let quiet_want = match &r {
                // Build 8: nothing on the page can change it (agent.js noScripts).
                Ok(x) if quiet_want == quiet_ms() && free && !loading && x["plain"] == true
                    && x["pt"].as_u64().unwrap_or(0) == 0 && x["pn"].as_u64().unwrap_or(0) == 0 => 0,
                Ok(x) if quiet_want == quiet_ms() && free
                    && x["doc"].as_str().is_some()
                    && a.with(id, |t| t.smart_doc.as_deref() == x["doc"].as_str()).unwrap_or(false)
                    && x["pt"].as_u64().unwrap_or(0) == 0 && x["pn"].as_u64().unwrap_or(0) == 0 => quiet_want.min(still_ms()),
                // Speed round (LITE_LOAD_TRACK): a loaded page with nothing left running
                // needs 150 ms of quiet, not 300 (50 ms missed controls on GitHub and the Met
                // Office in 2 of 54 opens). With work left, the old rule holds.
                Ok(x) if quiet_want == quiet_ms() && free && x["ready"] == "complete"
                    && x["pt"].as_u64().unwrap_or(0) == 0 && x["pn"].as_u64().unwrap_or(0) == 0 => quiet_want.min(150),
                _ => quiet_want,
            };
            // Loop 1 (LITE_READ_CAP_MS, default 1000): a page that has finished loading and
            // still changes all the time (adverts, a ticking clock) will not go quiet: a
            // read waited out the whole 5 s cap, every time (BuzzFeed: outline 5.1 s).
            // Such a page gets 1 s, then the reply (marked busy, as at the 5 s cap).
            // The time counts from the page's own load event when there is one (`sl`), 700 ms:
            // `look` waits twice (after loading, then before reading), and each wait used to
            // give such a page a new second (BBC News Scotland: loaded at 0.7 s, read at 1.6 s).
            let steady = free
                && (since_load.map(|s| s >= load_work_ms().min(read_cap_ms())).unwrap_or(false)
                    || ((loading || r.as_ref().ok().map(|x| x["ready"] == "complete").unwrap_or(false)) && t0.elapsed() >= Duration::from_millis(read_cap_ms())));
            // Evals 3 (LITE_LOAD_WORK_MS, default 700): a page whose list arrives by a
            // request and a short timer after loading was read while still empty (quiet for
            // 300 ms between the two). While work the page started is still counted as
            // pending, a read waits, up to 0.7 s in all.
            let (pt, pn) = r.as_ref().ok().map(|x| (x["pt"].as_u64().unwrap_or(0), x["pn"].as_u64().unwrap_or(0))).unwrap_or((0, 0));
            // Dozens of timers at once are adverts and tracking (BBC News: over 300), not a
            // list on its way: they do not hold a read. Requests still do.
            let work = pn > 0 || (pt > 0 && (pt <= 40 || !load_clock()));
            // Only before the first action on this document (after one, the action's own
            // wait has followed its work, and stale counts made every read slow).
            let fresh = r.as_ref().ok().map(|x| x["ready"] == "complete" && a.with(id, |t| t.smart_doc.as_deref() != x["doc"].as_str()).unwrap_or(false)).unwrap_or(false);
            // At most 0.7 s of this wait, and no longer than 0.7 s after the load event (1.2 s
            // while a request is open).
            let work_left = t0.elapsed() < Duration::from_millis(load_work_ms())
                && since_load.map(|s| s < load_work_ms() + if pn > 0 { 500 } else { 0 }).unwrap_or(true);
            if work && fresh && free && work_left {
                return again();
            }
            if quiet >= quiet_want && (new_page || t0.elapsed() >= min) {
                if let Some(d) = slot2.borrow_mut().take() {
                    d(&a, t0.elapsed().as_millis() as u64, false)
                }
            } else if steady {
                if let Some(d) = slot2.borrow_mut().take() {
                    d(&a, t0.elapsed().as_millis() as u64, true)
                }
            } else {
                again()
            }
        });
    }

    /// Idea 1 (LITE_SMART_WAIT): after an action, reply once (a) the timers, frames and
    /// requests the action started have finished (timers count for 5 s at most), (b) the
    /// DOM has been quiet for 50 ms, and (c) 40 ms have passed. A page that keeps
    /// changing (an animation) gets its reply 900 ms after the action, or 500 ms after its
    /// last request finished. If a page load starts, the usual settle takes over.
    /// `soon` (build 9): then only until that page has loaded (settle_loaded).
    pub fn settle_smart(&self, id: u32, t0: Instant, most: Duration, soon: bool, done: Done) {
        let slot: Rc<RefCell<Option<Done>>> = Rc::new(RefCell::new(Some(done)));
        let free_at: Rc<RefCell<Option<Instant>>> = Rc::new(RefCell::new(None));
        self.smart_tick(id, t0, most, soon, slot, free_at);
    }

    fn smart_tick(&self, id: u32, t0: Instant, most: Duration, soon: bool, slot: Rc<RefCell<Option<Done>>>, free_at: Rc<RefCell<Option<Instant>>>) {
        if slot.borrow().is_none() {
            return;
        }
        let Some(v) = self.view_of(id) else {
            if let Some(d) = slot.borrow_mut().take() {
                d(self, t0.elapsed().as_millis() as u64, true)
            }
            return;
        };
        if v.is_loading() {
            // A page load started after all: hand over to the usual settle.
            let d = slot.borrow_mut().take();
            if let Some(d) = d {
                if soon {
                    return self.settle_loaded(id, t0, d);
                }
                self.settle(id, Duration::from_millis(quiet_ms()), d);
            }
            return;
        }
        let me = self.me.clone();
        let q = still_ms();
        // prod7 (LITE_HIDDEN_FAST): a tab that cannot draw (not shown, or no frames reach
        // the window at all) leaves its pending animation frames out of the wait (they
        // cannot come), and after the 300 ms cutoff waits 100 ms, not 500, for "animation"
        // that cannot be drawn anyway. Timers and requests are still waited for.
        let cannot_draw = (self.current.get() != Some(id) || self.frames_known_off()) && crate::sessions::prod6("LITE_HIDDEN_FRAMES");
        let fast = cannot_draw;
        // Speed round: the page answers when it is calm (at most 150 ms, so a page load or
        // a busy page is still noticed here); LITE_CALM=off asks every 15 ms as before.
        // Cloud race: a tab that cannot draw has its page timers slowed by WebKit to about
        // one a second, and calm() waits on a page timer: every click that changed nothing
        // took 1 s to reply (measured: 0.99 s median). There, lite asks idle() itself every
        // 15 ms (its own timer is not slowed). LITE_HIDDEN_POLL=off: as before.
        let use_calm = !(cannot_draw);
        let ask = if use_calm {
            format!("return window.__lite ? await window.__lite.calm({q}, 150, {fast}) : null")
        } else {
            "return window.__lite ? window.__lite.idle() : null".to_string()
        };
        self.js(&v, ask, move |r| {
            let Some(a) = me.upgrade() else { return };
            let e = t0.elapsed();
            let (quiet, pt, pn) = match &r {
                Ok(Value::Null) | Err(_) => (u64::MAX, 0, 0),
                Ok(x) => (x["ms"].as_u64().unwrap_or(0), x["pt"].as_u64().unwrap_or(0), x["pn"].as_u64().unwrap_or(0)),
            };
            // prod7: frames that cannot come are not waited for (see `fast` above).
            // Web test 24: ...but frames now come there by timer, so for the first 150 ms a
            // frame the action asked for is waited for (a sidebar shown in the next frame was
            // "no visible change"); after that a page that asks for frames without end is not.
            // Web test 33: 600 ms, not 150: a menu that opens 150 ms after the pointer arrives
            // asks for its frames only then. Frames are counted to a depth of 4, so a page
            // that asks for them without end stops being waited for by itself.
            let pt = if fast && e.as_millis() > 600 { pt.saturating_sub(r.as_ref().ok().and_then(|x| x["pf"].as_u64()).unwrap_or(0)) } else { pt };
            let doc = r.as_ref().ok().and_then(|x| x["doc"].as_str()).map(String::from);
            // `most` is 5 s, or 1.5 s for keys that only scroll (Speed round: Reuters kept
            // a request open, so every scroll took 5 s).
            // prod6 (LITE_HIDDEN_FRAMES): a tab that is not shown draws no frames, so an
            // animation frame the action asked for never comes and the wait ran to its 5 s
            // limit on every action in a hidden (session) tab. There, after 300 ms, pending
            // timers and frames no longer block; requests still do, and so does quiet.
            let hidden = (a.current.get() != Some(id) || a.frames_known_off()) && crate::sessions::prod6("LITE_HIDDEN_FRAMES");
            let pt = if hidden && e >= Duration::from_millis(300) { 0 } else { pt };
            let blocked = (pt > 0 || pn > 0) && e < most;
            let mut fin = None;
            if !blocked {
                let f = *free_at.borrow_mut().get_or_insert_with(Instant::now);
                let settled = quiet >= q && (use_calm || e >= Duration::from_millis(40));
                // Never blocked: free since the first tick, so 900 ms after the action.
                let was_blocked = f.duration_since(t0) > Duration::from_millis(30);
                // Web test 18: while a script-driven fade is moving, up to 700 ms (it was cut
                // at 100 ms in a tab that cannot draw, before the faded-in words showed).
                let fading = r.as_ref().ok().map(|x| x["fade"] == true).unwrap_or(false) && e < Duration::from_millis(900);
                let anim_ms = if fading { 700 } else if fast { 100 } else { 500 };
                let animated = if was_blocked { f.elapsed() >= Duration::from_millis(anim_ms) } else { e >= Duration::from_millis(900) };
                if settled || animated {
                    fin = Some(false);
                }
            } else {
                free_at.borrow_mut().take();
            }
            if e >= CAP {
                fin = Some(true);
            }
            if let Some(capped) = fin {
                a.with(id, |t| t.smart_doc = if capped { None } else { doc });
                if let Some(d) = slot.borrow_mut().take() {
                    d(&a, e.as_millis() as u64, capped)
                }
                return;
            }
            let me2 = a.me.clone();
            glib::timeout_add_local_once(Duration::from_millis(15), crate::control::g0("drive.rs:436", move || {
                if let Some(a) = me2.upgrade() {
                    a.smart_tick(id, t0, most, soon, slot, free_at)
                }
            }));
        });
    }

    /// Mark tab `id` as the one the agent works on (kept awake); clear the others.
    fn attach(&self, id: u32) {
        for t in self.tabs.borrow_mut().iter_mut() {
            t.agent = t.id == id;
            // prod4 (fault 1a): an agent used it, so it is no longer an unused wake.
            if t.id == id {
                t.switch_woken = false;
            }
        }
    }

    /// Work item 7: wait until `spec` holds on tab `id`, then call `done` with
    /// {ok, ms} or {ok:false, timeout, ms, seen}. Survives page changes: when the main
    /// frame commits or finishes a new page, the wait starts again there (a new page
    /// counts any visible copy; `gone` waits for the new page to finish loading).
    pub fn wait_text(&self, id: u32, spec: WaitSpec, done: Box<dyn FnOnce(&App, Value)>) {
        let t0 = Instant::now();
        // r9t frames: with frames, the text may show in any of them too; a Join takes
        // the first answer that settles it (see frames.rs). No frames: as before.
        // fix2 (bug 2): also when no frame is linked yet, so a frame a script adds while
        // the wait runs joins it (join_new_frame). With no frames the Join only passes
        // the top page's answer through unchanged and sends nothing.
        let done: Box<dyn FnOnce(&App, Value)> = {
            let j = crate::frames::join_new(id, &spec, t0, done);
            crate::frames::join_start(self, &j);
            Box::new(move |a: &App, v: Value| crate::frames::join_top(a, &j, v))
        };
        let slot: Rc<RefCell<Option<Box<dyn FnOnce(&App, Value)>>>> = Rc::new(RefCell::new(Some(done)));
        let token = Rc::new(std::cell::Cell::new(0u64));
        // Watchdog: answers even if the page never replies (for example mid-navigation).
        {
            let (me, slot) = (self.me.clone(), slot.clone());
            glib::timeout_add_local_once(Duration::from_millis(spec.ms + 1500), crate::control::g0("drive.rs:478", move || {
                if let (Some(a), Some(d)) = (me.upgrade(), slot.borrow_mut().take()) {
                    d(&a, json!({"ok":false,"timeout":true,"ms":t0.elapsed().as_millis() as u64,"seen":[]}))
                }
            }));
        }
        let first = if spec.mode == "action" { "action" } else { spec.mode };
        self.wait_issue(id, spec, first, t0, slot, token);
    }

    fn wait_issue(
        &self,
        id: u32,
        spec: WaitSpec,
        mode: &'static str,
        t0: Instant,
        slot: Rc<RefCell<Option<Box<dyn FnOnce(&App, Value)>>>>,
        token: Rc<std::cell::Cell<u64>>,
    ) {
        if slot.borrow().is_none() {
            return;
        }
        let Some((v, gen)) = self.with(id, |t| (t.view.clone(), t.nav_gen)).and_then(|(v, g)| v.map(|v| (v, g))) else {
            if let Some(d) = slot.borrow_mut().take() {
                d(self, self.gone(id));
            }
            return;
        };
        let my = token.get() + 1;
        token.set(my);
        let left = spec.ms.saturating_sub(t0.elapsed().as_millis() as u64);
        // On the next commit or finished load of this tab: if the page changed, start again
        // on the new page (stale hooks do nothing).
        let rearm = {
            let (me, spec, slot, token) = (self.me.clone(), spec.clone(), slot.clone(), token.clone());
            move || {
                let Some(a) = me.upgrade() else { return };
                let (me2, spec2, slot2, token2) = (me.clone(), spec.clone(), slot.clone(), token.clone());
                a.trim_load_hooks(id);
                a.load_hooks.borrow_mut().push((
                    id,
                    Box::new(move |a: &App| {
                        if token2.get() != my || slot2.borrow().is_none() {
                            return;
                        }
                        let changed = a.with(id, |t| t.nav_gen != gen).unwrap_or(true);
                        let loading = a.view_of(id).map(|v| v.is_loading()).unwrap_or(false);
                        if spec2.gone && loading {
                            // --gone on a new page: wait for it to finish loading first.
                            let _ = me2;
                            return a.wait_rearm_later(id, spec2, t0, slot2, token2, my);
                        }
                        a.wait_issue(id, spec2, if changed { "new" } else { "now" }, t0, slot2, token2);
                    }),
                ));
            }
        };
        rearm();
        if left == 0 {
            if let Some(d) = slot.borrow_mut().take() {
                d(self, json!({"ok":false,"timeout":true,"ms":t0.elapsed().as_millis() as u64,"seen":[]}));
            }
            return;
        }
        let js_text = Value::String(spec.text.clone()).to_string();
        let body = if mode == "action" {
            "return window.__lite ? await window.__lite.waited() : null".to_string()
        } else {
            format!("return window.__lite ? await window.__lite.wait({js_text}, {}, '{mode}', {left}, {}) : null", spec.gone, spec.exact)
        };
        let me = self.me.clone();
        self.js(&v, body, move |res| {
            let Some(a) = me.upgrade() else { return };
            if slot.borrow().is_none() {
                return;
            }
            match res {
                Ok(Value::Object(o)) if o.get("ok") == Some(&Value::Bool(true)) => {
                    if let Some(d) = slot.borrow_mut().take() {
                        d(&a, json!({"ok":true,"ms":t0.elapsed().as_millis() as u64}));
                    }
                }
                Ok(Value::Object(o)) if token.get() == my => {
                    // Timed out on this page and no newer page took over.
                    if let Some(d) = slot.borrow_mut().take() {
                        d(&a, json!({"ok":false,"timeout":true,"ms":t0.elapsed().as_millis() as u64,"seen":o.get("seen").cloned().unwrap_or(json!([])),
                            "new_controls":o.get("new_controls").cloned().unwrap_or(json!([]))}));
                    }
                }
                // No agent script yet, an error (page being replaced), or no pending
                // action wait: the load hook above starts it again on the next page.
                _ => {}
            }
        });
    }

    /// --gone after a page change: check again when this tab's load finishes.
    fn wait_rearm_later(
        &self,
        id: u32,
        spec: WaitSpec,
        t0: Instant,
        slot: Rc<RefCell<Option<Box<dyn FnOnce(&App, Value)>>>>,
        token: Rc<std::cell::Cell<u64>>,
        my: u64,
    ) {
        self.trim_load_hooks(id);
        self.load_hooks.borrow_mut().push((
            id,
            Box::new(move |a: &App| {
                if token.get() != my || slot.borrow().is_none() {
                    return;
                }
                if a.view_of(id).map(|v| v.is_loading()).unwrap_or(false) {
                    return a.wait_rearm_later(id, spec, t0, slot, token, my);
                }
                a.wait_issue(id, spec, "new", t0, slot, token);
            }),
        ));
    }

    /// Build 10: `action_reply` once ready_gate has let it through (`soon`: the next step asks
    /// about the page itself).
    fn ready_reply(&self, id: u32, mut out: Value, act_doc: Option<String>, n_opened: usize, t0: Instant, soon: bool, since: u64, send: Rc<dyn Fn(Value)>) {
        self.ready_gate(id, Instant::now(), Some(since), !soon, false, Box::new(move |a, r| {
            not_ready(&r, &mut out);
            a.action_reply(id, out, act_doc, n_opened, t0, false, send)
        }))
    }

    /// The reply to click/fill/press once it is time to answer: what changed, tabs the
    /// page opened, or "page: new" when the document was replaced.
    fn action_reply(&self, id: u32, mut out: Value, act_doc: Option<String>, n_opened: usize, t0: Instant, fast: bool, send: Rc<dyn Fn(Value)>) {
        out["ms"] = (t0.elapsed().as_millis() as u64).into();
        // prod8 (LITE_RELOAD_NOTE): remember the page this action's reply describes.
        {
            let did = out["did"].as_str().map(|d| d.chars().take(60).collect::<String>()).unwrap_or_else(|| "the action".into());
            self.with(id, |t| t.act_gen = Some((t.nav_gen, did, std::time::Instant::now())));
        }
        let new_tabs: Vec<String> =
            self.opened.borrow().iter().skip(n_opened).filter(|(f, _)| *f == id).map(|(_, t)| format!("tab {t}")).collect();
        if !new_tabs.is_empty() {
            out["opened"] = format!("{} (behind; litectl tab N to see it)", new_tabs.join(", ")).into();
        }
        let Some(v) = self.view_of(id) else { return send(out) };
        let vv = v.clone();
        self.js(&v, format!("const l = window.__lite; return l ? {{doc: l.doc, ch: l.changes({fast})}} : null"), move |res| {
            let same = res.as_ref().ok().and_then(|x| x["doc"].as_str()).map(String::from) == act_doc;
            match res {
                Ok(x) if same => {
                    if let Value::Object(ch) = x["ch"].clone() {
                        for (k, v) in ch {
                            out[k] = v;
                        }
                    }
                    out["untrusted"] = true.into();
                }
                _ => {
                    // A new document: refs are void, say where we are now.
                    out["page"] = "new".into();
                    out["url"] = vv.uri().map(|s| s.to_string()).unwrap_or_default().into();
                    out["title"] = vv.title().map(|s| s.to_string()).unwrap_or_default().into();
                    out["untrusted"] = true.into();
                    out["next"] = "litectl snapshot".into();
                }
            }
            send(out)
        });
    }

    /// Entry point from App::handle for the Part B commands.
    pub fn drive(&self, r: Request) {
        // prod5 (fault 2): a pinned request acts on its own tab (App::handle checked it
        // exists and is awake), shown or not; otherwise on the shown tab as before.
        let Some(id) = r.pin.filter(|_| true).or(self.current.get()) else {
            let _ = r.reply.send(json!({"ok":false,"error":"no tab","next":"litectl tabs # or open a page: litectl open ADDRESS"}));
            return;
        };
        // Agent mode (lean.rs): once for each page, before the first command that works on it.
        if !r.args.iter().any(|a| a == "--way-done") && self.way_unchecked(id) && matches!(r.cmd.as_str(), "snapshot" | "read" | "find" | "outline" | "query" | "data" | "look" | "click" | "fill" | "press" | "pictures") && self.dialog_text(id).is_none() {
            return self.settle(id, Duration::ZERO, Box::new(move |a: &App, _, _| {
                let gen = a.with(id, |t| t.nav_gen);
                a.way_check(id, Box::new(move |a: &App| {
                    // Asked once, whatever came of it (a page still loading, no script).
                    a.with(id, |t| if Some(t.nav_gen) == gen { t.way.checked = gen });
                    let mut r = r;
                    r.args.push("--way-done".into());
                    a.drive(r)
                }))
            }));
        }
        let mut r = r;
        r.args.retain(|a| a != "--way-done");
        if matches!(r.cmd.as_str(), "click" | "fill" | "press") {
            self.with(id, |t| t.way.acted = Some(t.nav_gen));
        }
        // prod3 (fault C3): `click NAME` on a page with frames asks every frame for the
        // name first, then runs the click with what they hold: if the name is also in a
        // frame, the top page refuses and lists both (before, the top page's control was
        // clicked and the frames were never asked). The request comes back here once,
        // marked --frames-asked.
        let mut r = r;
        if r.cmd == "click" && crate::frames::has_frames(id) {
            let marked = r.args.iter().any(|a| a == "--frames-asked");
            let by_name = r.args.first().map(|a| parse_ref(a).is_none() && !a.starts_with("--") && (!is_tab_ref(a) || a.starts_with("name:"))).unwrap_or(false);
            if by_name && !marked {
                let name: String = r.args.iter().take_while(|a| !a.starts_with("--")).cloned().collect::<Vec<_>>().join(" ");
                let name = name.strip_prefix("name:").unwrap_or(&name).trim().trim_matches('"').trim_matches('\'').to_string();
                let mut args = r.args.clone();
                args.push("--frames-asked".into());
                let r2 = Request { cmd: r.cmd.clone(), args, reply: r.reply.clone(), pin: r.pin, client: r.client.clone(), session: r.session.clone(), any: r.any };
                return crate::frames::request_all(self, id, json!({"op":"names","arg":name}), 1500, move |a, list| {
                    let lines: Vec<String> = list.iter().filter_map(|(_, _, _, x)| x.as_ref())
                        .flat_map(|x| x["hits"].as_array().cloned().unwrap_or_default())
                        .filter_map(|h| h["line"].as_str().map(String::from)).collect();
                    FRAME_HITS.with(|f| *f.borrow_mut() = lines);
                    a.drive(r2);
                });
            }
            if marked {
                r.args.retain(|a| a != "--frames-asked");
            } else {
                FRAME_HITS.with(|f| f.borrow_mut().clear());
            }
        } else {
            FRAME_HITS.with(|f| f.borrow_mut().clear());
        }
        // Loop 1 (LITE_AGENT_SHOWN=on; default off: measured slower, 45 s against 22 s on a
        // quiz, and animation frames still did not come): an agent's tab sits behind the shown one, and the tab
        // stack unmaps it, so WebKit treats its page as hidden: no animation frames, no
        // IntersectionObserver, timers at 1/s, no scroll events. Kept mapped (still not
        // drawn in the window), WebKit runs the page as a shown one.
        if agent_shown() {
            self.with(id, |t| if t.owner.is_some() && t.view.is_some() && !t.page.is_child_visible() { t.page.set_child_visible(true) });
        }
        // Round 6 (idea 2): replies go through a slot, so a page dialog that opens while
        // this command runs can answer first (see dialog.rs).
        let send = {
            let out = crate::dialog::begin(id, r.reply.clone());
            Rc::new(move |v: Value| crate::dialog::send(&out, v)) as Rc<dyn Fn(Value)>
        };
        // Round 9 (LITE_DOWNLOADS): an action that started a download says so.
        let dl_before = crate::downloads::count();
        let is_act = matches!(r.cmd.as_str(), "click" | "press" | "fill");
        let (me_ob, by_agent) = (self.me.clone(), r.session.is_some());
        let tells = matches!(r.cmd.as_str(), "snapshot" | "read" | "find" | "outline" | "query" | "data" | "look" | "wait");
        // fix3: requests started from here on that fail are named in the action's reply.
        let net_before = crate::netlog::seq();
        // prod6 (LITE_NOSCRIPT_GUARD): in a tab whose page scripts are off (mode
        // noscripts), a click or key that changed nothing almost surely did nothing (the
        // page's buttons run on scripts). It was answered "clicked" with exit 0: the
        // tester's 10-12 false successes after another client's `mode noscripts`.
        let me_ns = self.me.clone();
        let ns_guard = matches!(r.cmd.as_str(), "click" | "press");
        let send = move |mut v: Value| {
            // The page may have moved to a block-listed address while the command ran.
            if let Some(no) = me_ob.upgrade().and_then(|a| a.out_of_bounds(id, by_agent)) {
                return send(no);
            }
            // Something the page tried to send to a block-listed address was stopped.
            // A read says it each time; an action once. `settle` and the like do not show it.
            if let Some(m) = me_ob.upgrade().filter(|_| by_agent && (is_act || tells)).and_then(|a| a.with(id, |t| if is_act { t.listed_said.take() } else { t.listed_said.clone() }).flatten()) {
                v["block_list"] = m.into();
            }
            // prod6: "this page has no agent script" told an agent nothing it could act on.
            // Say why in plain words and what to do next.
            if v["error"].as_str().map(|e| e.starts_with("this page has no agent script")).unwrap_or(false) {
                if let Some(a) = me_ns.upgrade() {
                    let (e, n) = a.no_script_reason(id);
                    v["error"] = e.into();
                    v["next"] = n.into();
                }
            }
            // "Changed nothing": none of the page-change fields (a moved focus alone does
            // not count: the click itself moves it).
            let changed = ["new", "gone", "text_new", "text_gone", "url", "title", "reordered", "frame_loaded", "scrolled", "scrolled_box", "page", "opened", "download"]
                .iter().any(|k| v.get(*k).is_some());
            // prod6: the page's own click handler threw and nothing changed: the click
            // did not do its job, whatever the mode.
            if ns_guard && v["ok"] == true && !changed && v.get("handler_error").is_some() {
                let e = v["handler_error"].as_str().unwrap_or("").to_string();
                v = json!({"ok":false,"tab":id,"untrusted":true,
                    "error":"the page's own script for this control failed, and nothing on the page changed; the action did not take effect",
                    "page_error":e, "next":"litectl reload # then try again; litectl console shows the page's errors"});
            }
            if ns_guard && v["ok"] == true && !changed {
                let off = me_ns.upgrade().map(|a| {
                    a.view_of(id).and_then(|w| WebViewExt::settings(&w)).map(|st| !st.enables_javascript_markup()).unwrap_or(false)
                        || !a.with(id, |t| t.scripts_at_commit).unwrap_or(true)
                }).unwrap_or(false);
                if off {
                    v = json!({"ok":false,"tab":id,
                        "error":"page scripts are off in this tab (mode noscripts), and nothing on the page changed: the action most likely did nothing",
                        "next":"litectl mode full # then try again"});
                }
            }
            // prod5 (fault 2): every page reply names its tab, so litectl can pin the
            // rest of a multi-step command to it (litectl does not print it).
            if v.get("tab").is_none() && v.is_object() {
                v["tab"] = id.into();
            }
            if is_act {
                let bad = crate::netlog::failed_since(id, net_before);
                if !bad.is_empty() {
                    v["failed"] = bad.into();
                    v["untrusted"] = true.into();
                }
            }
            if is_act && crate::downloads::enabled() && crate::downloads::count() > dl_before {
                let names: Vec<String> = crate::downloads::list(dl_before)
                    .iter()
                    .map(|d| {
                        let n = d["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("(name not known yet)").to_string();
                        // prod5 (fault 5): and where it is saved.
                        match d["saved_to"].as_str().filter(|p| !p.is_empty()) {
                            Some(p) => format!("{n} -> {p}"),
                            None => n,
                        }
                    })
                    .collect();
                v["download"] = format!("started: {} (litectl downloads)", names.join(", ")).into();
                v["untrusted"] = true.into();
            }
            send(v)
        };
        // prod4 (fault 5J): while an address an agent asked for has not arrived, reads
        // would give the previous page's text, title and address. They reply with an
        // error instead, said at the moment the reply is ready.
        let reads = matches!(r.cmd.as_str(), "snapshot" | "read" | "find" | "outline" | "query" | "data" | "look");
        let me_gw = self.me.clone();
        let first_look = r.cmd == "look" && flag_num(&r.args, "--from").unwrap_or(0) == 0;
        let send = move |mut v: Value| {
            if reads {
                if let Some(r) = READY.with(|m| m.borrow_mut().remove(&id)).filter(|_| v["ok"] == true) {
                    not_ready(&r, &mut v);
                }
            }
            // prod4: an error page (HTTP 4xx/5xx) says so, with its status number.
            if reads && v["ok"] == true && crate::tabs::prod4("LITE_PROD4_REPLIES") {
                let code = me_gw.upgrade().and_then(|a| a.with(id, |t| t.doc_status.split(' ').next().and_then(|c| c.parse::<u32>().ok()))).flatten();
                // prod8 (LITE_BLANK_STATUS): only a web page has a status; about:blank kept
                // the last page's "HTTP 500".
                let web = me_gw.upgrade().and_then(|a| a.with(id, |t| t.uri.starts_with("http"))).unwrap_or(true);
                // Agent mode: how the page was loaded, on `look` and when it has just changed.
                if let Some(a) = me_gw.upgrade() {
                    if a.with(id, |t| std::mem::take(&mut t.way.tell)).unwrap_or(false) || first_look {
                        let m = a.way_line(id);
                        if m.starts_with("stopped") {
                            v.as_object_mut().map(|o| o.remove("playbook"));
                        }
                        if !m.is_empty() {
                            v["mode"] = m.into();
                        }
                        if a.with(id, |t| t.signed).unwrap_or(false) {
                            v["signed_in"] = crate::signed::SIGNED_LINE.into();
                        }
                        if a.with(id, |t| t.owner.is_some()).unwrap_or(false) {
                            let uri = a.view_of(id).and_then(|v| v.uri()).map(|u| u.to_string()).unwrap_or_default();
                            if let Some(l) = crate::signed::block_line(&uri) {
                                v["block_list"] = l.into();
                            }
                        }
                    }
                }
                if let Some(c) = code.filter(|c| *c >= 400 && web) {
                    v["status"] = format!("HTTP {c}: the server answered with an error page").into();
                }
            }
            // Only while that load is really under way: a load that became a download,
            // was refused, or waits behind a page dialog (the dialog reply is given then)
            // does not block reads.
            let pending = me_gw.upgrade().filter(|_| reads && v.get("dialog").is_none()).and_then(|a| {
                let gw = a.with(id, |t| t.go_wait.clone()).flatten()?;
                let live = a.view_of(id).map(|w| w.is_loading()).unwrap_or(false) && a.dialog_text(id).is_none();
                live.then_some(gw)
            });
            // prod5 (faults 3, 6, LITE_STALE_GUARD): the asked address failed (dead
            // host, refused port...), or its load stopped without a new page: an error
            // naming the address and the reason, never the previous page.
            if reads && v.get("dialog").is_none() && pending.is_none() {
                if let Some(a) = me_gw.upgrade() {
                    let (fail, gw) = a.with(id, |t| (t.go_fail.clone(), t.go_wait.clone())).unwrap_or((None, None));
                    let shown = a.view_of(id).and_then(|w| w.uri()).map(|s| s.to_string()).unwrap_or_default();
                    if let Some((u, e)) = fail {
                        return send(json!({"ok":false,"tab":id,"untrusted":true,
                            "error":format!("could not load the address asked for ({}): {}", u.chars().take(200).collect::<String>(), plain_load_error(&e)),
                            "loading": u.chars().take(200).collect::<String>(),
                            "next":format!("litectl look {} # is the address right?", crate::drive::shell_word(&u))}));
                    }
                    if let Some((_, u)) = gw {
                        // The view shows the asked address as soon as its load starts; the
                        // page has arrived only once a document at it was committed (seen:
                        // a dead host read before its load-failed signal gave WebKit's
                        // error text as a page, exit 0).
                        let committed = a.with(id, |t| t.committed_uri.clone()).unwrap_or_default();
                        if crate::tabs::same_addr(&u, &shown) && crate::tabs::same_addr(&u, &committed) {
                            a.with(id, |t| t.go_wait = None);
                        } else {
                            return send(json!({"ok":false,"tab":id,"untrusted":true,
                                "error":format!("the address asked for ({}) did not arrive (its load stopped before any page came), so nothing of the previous page is given", u.chars().take(200).collect::<String>()),
                                "loading": u.chars().take(200).collect::<String>(),
                                "next":format!("litectl look {}", crate::drive::shell_word(&u))}));
                        }
                    }
                }
            }
            if reads {
                if let Some((t0, u)) = pending {
                    let s = t0.elapsed().as_secs();
                    return send(json!({"ok":false,"tab":id,
                        // prod5 (fault 3): name the address asked for in the words too.
                        "error": format!("still loading after {s} s: the page asked for ({}) has not arrived yet, so nothing of the previous page is given", u.chars().take(200).collect::<String>()),
                        "loading": u.chars().take(200).collect::<String>(), "untrusted": true,
                        "next":"litectl sleep 10 # then the same command again"}));
                }
            }
            send(v)
        };
        let args = r.args.clone();
        // A dialog is open: the page cannot run anything until it is answered.
        if r.cmd != "console" {
            if let Some(t) = self.dialog_text(id) {
                return send(json!({"ok":false,"tab":id,"untrusted":true,"error":"a page dialog is open on this tab (see dialog)",
                    "dialog":t,"next":"litectl dialog dismiss # says no; to say yes: litectl dialog accept (and the words a prompt asks for)"}));
            }
        }

        // prod5 (fault 4): `settle` only waits for the page to load and go quiet (5 s at
        // most) and runs no reading script; litectl's `look` uses it after loading an
        // address instead of a snapshot it threw away (on a busy page that snapshot's
        // script alone waited up to 26 s).
        // Build 9: `settle --for click|fill NAME` replies as soon as that control can be used
        // (agent.js canAct), or once the page is quiet, whichever comes first.
        if r.cmd == "settle" {
            let named = (args.len() >= 3 && args[0] == "--for").then(|| (args[1].clone(), args[2..].join(" ")));
            let slot = Rc::new(RefCell::new(Some(send)));
            if let Some((kind, name)) = named {
                let s = slot.clone();
                self.act_tick(id, Instant::now(), format!("const l = window.__lite; return l && l.canAct ? l.canAct({}, {}) : null", json!(kind), json!(name)), slot.clone(), Rc::new(move |ms| {
                    if let Some(send) = s.borrow_mut().take() {
                        send(json!({"ok":true,"tab":id,"ms":ms,"capped":false,"script":true,"early":true}))
                    }
                }));
            }
            return self.settle(id, Duration::ZERO, Box::new(move |a: &App, ms: u64, capped: bool| {
                let Some(send) = slot.borrow_mut().take() else { return };
                let Some(v) = a.view_of(id) else { return send(a.gone(id)) };
                a.js(&v, "return !!window.__lite".into(), move |r| {
                    send(json!({"ok":true,"tab":id,"ms":ms,"capped":capped,"script":r.map(|x| x == Value::Bool(true)).unwrap_or(false)}))
                });
            }));
        }
        // Build 9: what a page-turning loop compares, with no wait (agent.js pageState).
        if r.cmd == "pagestate" {
            let Some(v) = self.view_of(id) else { return send(self.gone(id)) };
            return self.js(&v, "const l = window.__lite; return l && l.pageState ? l.pageState() : null".into(), move |res| match res {
                Ok(Value::Object(o)) => send(Value::Object(o)),
                _ => send(json!({"ok":false,"error":"no page state"})),
            });
        }
        // console needs no live page: it is lite's own record.
        if r.cmd == "console" {
            let clear = args.iter().any(|a| a == "--clear");
            let all = args.iter().any(|a| a == "--all");
            let n = flag_num(&args, "-n").unwrap_or(30) as usize;
            let lines = self
                .with(id, |t| {
                    let mut v: Vec<String> = t.console.iter().rev().take(n).rev().cloned().collect();
                    if clear {
                        t.console.clear();
                    }
                    // r9u fix7 (LITE_FIX7; `console --all` keeps all): only the lines of the
                    // page now shown, from its "(navigated to ...)" line on; older pages'
                    // lines are counted, not printed.
                    let mut earlier = 0;
                    if !all {
                        if let Some(k) = v.iter().rposition(|l| l.starts_with("(navigated to ")) {
                            earlier = k;
                            v.drain(..k);
                        }
                    }
                    (v, earlier)
                })
                .unwrap_or_default();
            let (lines, earlier) = lines;
            let mut o = json!({"ok":true,"tab":id,"untrusted":true,"lines":lines,
                "note": if self.debug {"page errors and console.* calls"} else {"page errors only; console.log needs lite --debug"}});
            if self.with(id, |t| t.state == State::Crashed).unwrap_or(false) {
                o["records"] = RECORDS.into();
            }
            if earlier > 0 {
                o["earlier"] = format!("{earlier} line(s) from earlier pages in this tab left out (console --all)").into();
            }
            return send(o);
        }

        let (view, state, doc) = self.with(id, |t| (t.view.clone(), t.state, t.snap_doc.clone())).unwrap_or((None, State::Asleep, None));
        // Build 15: what was recorded up to the crash.
        if state == State::Crashed && crate::tabs::records(&r.cmd) {
            let url = self.with(id, |t| t.committed_uri.clone()).unwrap_or_default();
            let done = move |mut o: Value| {
                o["records"] = RECORDS.into();
                o["tab"] = id.into();
                o["url"] = url.into();
                send(o)
            };
            if r.cmd == "scripts" {
                return done(crate::scripts::recorded(id, &args));
            }
            if args.iter().any(|a| a == "--body") {
                return done(json!({"ok":false,"error":"the replies' text went with the page; the list of requests is kept","next":"litectl net"}));
            }
            return crate::netlog::cmd(id, &args, Box::new(done));
        }
        let Some(view) = view.filter(|_| state == State::Awake) else {
            return send(json!({"ok":false,"error":format!("tab {id} is {}", state.name()),
                "next": if state == State::Crashed { format!("litectl reload {id}") } else { format!("litectl tab {id}") }}));
        };
        self.attach(id);
        // Round 7 (#155, LITE_REF_TAB): commands that hand out refs tie them to this tab.
        if matches!(r.cmd.as_str(), "snapshot" | "find" | "outline" | "read" | "look" | "query" | "data") {
            self.refs_tab.set(Some(id));
            self.refs_by.borrow_mut().insert(r.session.clone(), id);
        }
        // prod6 (sessions): refs belong to the session that was given them; another
        // session's `read` on its own tab no longer makes this session's refs "from
        // another tab" (tester 4: refusals because another client switched tabs).
        let refs_want = { self.refs_by.borrow().get(&r.session).copied() };
        let js_str = |s: &str| Value::String(s.to_string()).to_string();
        let doc_js = doc.as_deref().map(js_str).unwrap_or_else(|| "null".into());

        match r.cmd.as_str() {
            // r9t: the page's script text (src/scripts.rs).
            "scripts" => crate::scripts::cmd(self, id, args, Rc::new(send)),
            // fix2 (gaps A, B): elements by CSS selector, top page and frames.
            "query" => query_cmd(self, id, args, Rc::new(send)),
            // prod4 (fault D): radio group and form heading of the given refs, for
            // litectl's fill by name (not a command for agents).
            "fieldinfo" => {
                let refs: Vec<u32> = args.iter().filter_map(|a| a.parse().ok()).collect();
                let Some(v) = self.view_of(id) else { return send(self.gone(id)) };
                self.js(&v, format!("return window.__lite && window.__lite.fieldInfo ? window.__lite.fieldInfo({}) : null", json!(refs)), move |res| match res {
                    Ok(Value::Object(o)) => send(Value::Object(o)),
                    _ => send(json!({"ok":false,"error":"no field info"})),
                });
            }
            // Which control brings out a field that is on the page but not shown (litectl
            // asks when a fill finds no shown field).
            "hiddenfield" => {
                let Some(v) = self.view_of(id) else { return send(self.gone(id)) };
                self.js(&v, format!("return window.__lite && window.__lite.hiddenField ? window.__lite.hiddenField({}) : null", js_str(&args.join(" "))), move |res| match res {
                    Ok(Value::Object(o)) => send(Value::Object(o)),
                    _ => send(json!({"ok":false,"error":"no hidden field"})),
                });
            }
            "snapshot" => {
                let from = flag_num(&args, "--from").unwrap_or(1);
                // fix2 (gap A): --ids adds each control's id to its line.
                let ids = args.iter().any(|a| a == "--ids");
                let ids_js = if ids { ", true" } else { "" };
                self.settle_fi(id, ids, Box::new(move |a, ms, capped, f| {
                    let Some(v) = a.view_of(id) else { return send(a.gone(id)) };
                    let me = a.me.clone();
                    a.js(&v, format!("return window.__lite ? window.__lite.snap({from}, {f}{ids_js}) : null"), move |res| {
                        let Some(a) = me.upgrade() else { return };
                        match res {
                            Ok(Value::Object(mut o)) => {
                                let d = o.remove("doc").and_then(|d| d.as_str().map(String::from));
                                let old = a.with(id, |t| std::mem::replace(&mut t.snap_doc, d.clone())).flatten();
                                let mut out = json!({"ok":true,"tab":id,"untrusted":true});
                                // Round 5 (#130): say so when numbers start again.
                                if a.set.refs_note && old.is_some() && old != d {
                                    out["refs"] = "renumbered: new page, earlier refs are void".into();
                                }
                                for (k, v) in o {
                                    out[k] = v;
                                }
                                if capped {
                                    out["busy"] = format!("page still changing after {ms} ms").into();
                                }
                                send(out)
                            }
                            Ok(_) => send(json!({"ok":false,"error":"this page has no agent script (about:blank, a PDF or an error page)","next":"litectl tabs # or open a page: litectl open ADDRESS"})),
                            Err(e) => send(json!({"ok":false,"error":format!("snapshot failed: {e}"),"next":"litectl snapshot"})),
                        }
                    });
                }));
            }
            "upload" => {
                // Round 9 (LITE_UPLOAD, default on): upload REF PATH. litectl sends a full
                // path; lite reads the file (a regular file, 10 MB at most).
                
                let (Some(n), Some(path)) = (args.first().and_then(|a| parse_ref(a)), args.get(1).cloned()) else {
                    return send(json!({"ok":false,"error":"usage: upload REF PATH","next":"litectl snapshot # then litectl upload, the ref of the file field, and the file's full path"}));
                };
                if self.set.ref_tab && refs_want.map(|w| w != id).unwrap_or(false) {
                    return send(json!({"ok":false,"error":"refs are from another tab; nothing was done","next":"litectl snapshot"}));
                }
                let p = std::path::PathBuf::from(&path);
                let meta = match std::fs::metadata(&p) {
                    Ok(m) => m,
                    Err(e) => return send(json!({"ok":false,"error":format!("cannot read that file: {e}"),"next":"litectl snapshot # the file field; upload needs the full path of a file that exists"})),
                };
                if crate::tabs::private_path(&p) {
                    return send(json!({"ok":false,"error":"upload does not take hidden files or files in hidden folders (names starting with a dot); nothing was done","next":"copy the file to an ordinary folder first, if the person asked for it"}));
                }
                if let Ok(dir) = std::env::var("LITE_UPLOAD_DIR") {
                    let real = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
                    if !real.starts_with(std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone().into())) {
                        return send(json!({"ok":false,"error":"upload takes files from the upload folder only (LITE_UPLOAD_DIR); nothing was done"}));
                    }
                }
                let max_mb = upload_max_mb();
                if !p.is_absolute() || !meta.is_file() || meta.len() > max_mb * 1024 * 1024 {
                    return send(json!({"ok":false,"error":format!("upload takes a full path to a regular file of {max_mb} MB or less"),"next":"litectl snapshot # the file field; upload needs the full path of an ordinary file"}));
                }
                let bytes = match std::fs::read(&p) {
                    Ok(b) => b,
                    Err(e) => return send(json!({"ok":false,"error":format!("cannot read that file: {e}")})),
                };
                let b64 = glib::base64_encode(&bytes).to_string();
                let name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
                let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                let mime = upload_mime(&ext);
                self.touch(id, "upload");
                let d = glib::VariantDict::new(None);
                d.insert_value("n", &(n as f64).to_variant());
                d.insert_value("doc", &doc.clone().unwrap_or_default().to_variant());
                d.insert_value("name", &name.to_variant());
                d.insert_value("b64", &b64.to_variant());
                d.insert_value("type", &mime.to_variant());
                let argv = d.end();
                let guard = if by_agent { crate::signed::js_guard(&crate::signed::js_list()) } else { String::new() };
                view.call_async_javascript_function(
                    &format!("{guard}return window.__lite && window.__lite.upload ? window.__lite.upload(n, doc || null, name, b64, type) : null"),
                    Some(&argv), Some(WORLD), None, None::<&gio::Cancellable>,
                    crate::control::gjs("drive.rs:986", move |res| {
                        let v: Value = res.ok().and_then(|x| x.to_json(0)).and_then(|s| serde_json::from_str(s.as_str()).ok()).unwrap_or(Value::Null);
                        match v {
                            Value::Object(mut o) => {
                                o.insert("tab".into(), id.into());
                                send(crate::signed::listed_reply(Value::Object(o)))
                            }
                            _ => send(json!({"ok":false,"error":"this page has no agent script"})),
                        }
                    }),
                );
            }
            "look" => {
                // Round 9 (LITE_LOOK, default on): look [--for TEXT]... [--limit N] [--from N].
                // litectl's `look` command calls this once per page and part.
                
                let from = flag_num(&args, "--from").unwrap_or(0);
                // r9u fix7: up to 40,000 (litectl look --limit; was 20,000).
                let limit = flag_num(&args, "--limit").unwrap_or(6000).clamp(500, 40000);
                let mut qs: Vec<Value> = vec![];
                let mut k = 0;
                while k < args.len() {
                    if args[k] == "--for" && k + 1 < args.len() {
                        qs.push(Value::String(args[k + 1].clone()));
                    }
                    k += if args[k].starts_with("--") { 2 } else { 1 };
                }
                let lean = self.with(id, |t| t.way.lean).unwrap_or(false);
                let words = !qs.is_empty(); // the matches carry refs
                let call = format!("window.__lite.look({}, {from}, {limit}, {FMARK}, {lean})", Value::Array(qs));
                let session = r.session.clone().unwrap_or_default();
                self.settle_f(id, Box::new(move |a, ms, capped, f| {
                    let Some(v) = a.view_of(id) else { return send(a.gone(id)) };
                    let (call, me) = (call.replace(FMARK, &f), a.me());
                    a.js(&v, format!("return window.__lite && window.__lite.look ? {call} : null"), move |res| match res {
                        Ok(Value::Object(mut o)) => {
                            let doc = o.remove("doc");
                            if words && o.get("given").and_then(|g| g.as_str()).map(|g| g.contains("matches only")).unwrap_or(false) {
                                gave_refs(&me, id, doc);
                            }
                            // Scorecard: a playbook is named once to each session, not on every look.
                            if let Some(p) = o.get("playbook").and_then(|p| p.as_str()).filter(|p| !p.starts_with("none")).map(String::from) {
                                match hint_once(&session, &p) {
                                    Some(p) => o.insert("playbook".into(), p.into()),
                                    None => o.remove("playbook"),
                                };
                            }
                            // (big: a part holds 3,000 characters of text at most. Cut at the usual reply size
                            // GitHub's came back as raw data with its end missing, for its list of pictures.)
                            let mut out = json!({"ok":true,"big":true,"tab":id,"untrusted":true});
                            for (k, v) in o {
                                out[k] = v;
                            }
                            if capped {
                                out["busy"] = format!("page still changing after {ms} ms").into();
                            }
                            send(out)
                        }
                        Ok(_) => send(json!({"ok":false,"error":"this page has no agent script (about:blank, a PDF or an error page)"})),
                        Err(e) => send(json!({"ok":false,"error":format!("look failed: {e}")})),
                    });
                }));
            }
            "pictures" => self.pictures_cmd(id, &args, Rc::new(send)),
            // For `litectl crawl`: the shown text and every link of the page, in one reply.
            "crawlpage" => {
                if self.with(id, |t| t.signed).unwrap_or(false) {
                    return send(json!({"ok":false,"error":"a signed-in site, which is not crawled","next":"litectl help"}));
                }
                self.settle_f(id, Box::new(move |a, _ms, _capped, _f| {
                    let Some(v) = a.view_of(id) else { return send(a.gone(id)) };
                    let way = a.way_line(id);
                    a.js(&v, "return window.__lite && window.__lite.crawl ? window.__lite.crawl() : null".into(), move |res| match res {
                        Ok(Value::Object(mut o)) => {
                            for (k, v) in [("ok", json!(true)), ("big", json!(true)), ("tab", json!(id)), ("mode", json!(way))] {
                                o.insert(k.into(), v);
                            }
                            send(Value::Object(o))
                        }
                        _ => send(json!({"ok":false,"error":"the page could not be read"})),
                    });
                }));
            }
            // data ROW NAME=SELECTOR[@ATTR]... [--from N]: records as JSON, one a line.
            "data" => {
                let from = flag_num(&args, "--from").unwrap_or(1).max(1) as usize;
                let limit = flag_num(&args, "--limit").unwrap_or(12000).clamp(500, 40000) as usize;
                // Build 10: `title=h3\ a@title` in a step comes as two words; the backslash joins them.
                let mut a: Vec<String> = vec![];
                for x in &args {
                    match a.last_mut().filter(|l| l.ends_with('\\')) {
                        Some(l) => l.push_str(&format!(" {x}")),
                        None => a.push(x.clone()),
                    }
                }
                for f in ["--from", "--limit"] {
                    if let Some(i) = a.iter().position(|x| x == f) {
                        a.drain(i..(i + 2).min(a.len()));
                    }
                }
                let spec: Option<Vec<Value>> = a.iter().skip(1).map(|p| {
                    let (n, s) = p.split_once('=')?;
                    let ok = !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-');
                    // `@attr` at the end only (a selector may hold an @ inside quotes).
                    let (sel, at) = match s.rsplit_once('@') {
                        Some((x, y)) if !y.is_empty() && y.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') => (x, y),
                        _ => (s, ""),
                    };
                    ok.then(|| json!([n, sel.trim(), at.to_ascii_lowercase()]))
                }).collect();
                // No fields named: every field the page's rows have (agent.js).
                let Some(spec) = spec.filter(|s| !a.is_empty() && s.len() <= 20) else {
                    return send(json!({"ok":false,"error":"data takes a row selector, then NAME=SELECTOR (or NAME=SELECTOR@ATTRIBUTE) for each field, 20 at most; with no fields it gives all it finds",
                        "next":"litectl data 'li.item' name=h3 price=.price link='a@href'"}));
                };
                let call = format!("window.__lite.data({}, {})", js_str(&a[0]), Value::Array(spec));
                self.settle_f(id, Box::new(move |a, _ms, _capped, _f| {
                    let Some(v) = a.view_of(id) else { return send(a.gone(id)) };
                    a.js(&v, format!("return window.__lite && window.__lite.data ? {call} : null"), move |res| match res {
                        Ok(Value::Object(o)) if o.get("ok") == Some(&Value::Bool(false)) => send(Value::Object(o)),
                        Ok(Value::Object(o)) => {
                            let lines: Vec<Value> = o["lines"].as_array().cloned().unwrap_or_default();
                            let (mut size, mut found) = (0, vec![]);
                            for l in lines.iter().skip(from - 1) {
                                size += l.as_str().map(|s| s.len()).unwrap_or(0) + 1;
                                if size > limit && !found.is_empty() {
                                    break;
                                }
                                found.push(l.clone());
                            }
                            let to = from - 1 + found.len();
                            let mut out = json!({"ok":true,"big":true,"tab":id,"untrusted":true,"count":o["count"],"url":o["url"],"data":found});
                            if let Some(r) = o.get("read_as").and_then(|r| r.as_str()) {
                                out["read_as"] = format!("{r} (without the backslash; in quotes a space needs none: title='h3 a@title')").into();
                            }
                            if to < lines.len() {
                                out["more"] = format!("{} more records: the same command with --from {}", lines.len() - to, to + 1).into();
                            }
                            if lines.is_empty() {
                                out["next"] = "litectl snapshot --ids # no element matches the row selector".into();
                            }
                            send(out)
                        }
                        Ok(_) => send(json!({"ok":false,"error":"this page has no agent script"})),
                        Err(e) => send(json!({"ok":false,"error":format!("data failed: {e}")})),
                    });
                }));
            }
            "find" | "outline" => {
                // Round 5, idea 2: find TEXT [--from N] / outline [--from N].
                let from = flag_num(&args, "--from").unwrap_or(1);
                let mut words: Vec<String> = vec![];
                let mut k = 0;
                while k < args.len() {
                    if args[k] == "--from" { k += 2; continue; }
                    words.push(args[k].clone());
                    k += 1;
                }
                let call = if r.cmd == "find" {
                    if words.is_empty() {
                        return send(json!({"ok":false,"error":"usage: find TEXT [--from N]","next":"litectl find \"words\""}));
                    }
                    format!("window.__lite.find({}, {from}, {FMARK})", js_str(&words.join(" ")))
                } else {
                    format!("window.__lite.outline({from}, {FMARK})")
                };
                self.settle_f(id, Box::new(move |a, _ms, _capped, f| {
                    let Some(v) = a.view_of(id) else { return send(a.gone(id)) };
                    let (call, me) = (call.replace(FMARK, &f), a.me());
                    a.js(&v, format!("return window.__lite && window.__lite.find ? {call} : null"), move |res| match res {
                        Ok(Value::Object(mut o)) => {
                            gave_refs(&me, id, o.remove("doc"));
                            if o.get("ok") == Some(&Value::Bool(false)) {
                                return send(Value::Object(o));
                            }
                            let mut out = json!({"ok":true,"tab":id,"untrusted":true});
                            for (k, v) in o {
                                out[k] = v;
                            }
                            send(out)
                        }
                        Ok(_) => send(json!({"ok":false,"error":"this page has no agent script"})),
                        Err(e) => send(json!({"ok":false,"error":format!("failed: {e}")})),
                    });
                }));
            }
            "read" if args.iter().any(|a| a == "--article" || a == "--section") => {
                // Round 5, idea 2: read --article / read --section REF, with --from N.
                let from = flag_num(&args, "--from").unwrap_or(0);
                let call = if args.iter().any(|a| a == "--article") {
                    format!("window.__lite.article({from}, {FMARK})")
                } else if let Some(n) = flag_num(&args, "--section") {
                    if n >= crate::frames::BASE as u64 {
                        // r9t frames: the ref is inside a frame; that frame answers.
                        return self.frame_read(id, n as u32, "section", from, Rc::new(send));
                    }
                    format!("window.__lite.section({n}, {from}, {doc_js}, {FMARK}, null)")
                } else {
                    // r9t: read --section NAME (a heading's words) as well as a ref.
                    let at = args.iter().position(|a| a == "--section").unwrap_or(0);
                    let name = args[at + 1..].iter().take_while(|a| !a.starts_with("--")).cloned().collect::<Vec<_>>().join(" ");
                    let name = parse_ref(&name).map(|_| String::new()).unwrap_or(name);
                    if name.trim().is_empty() {
                        return send(json!({"ok":false,"error":"usage: read --section REF or read --section HEADING WORDS",
                            "next":"litectl outline # then litectl read --section with one of its headings"}));
                    }
                    format!("window.__lite.section(null, {from}, null, {FMARK}, {})", js_str(name.trim()))
                };
                self.settle_f(id, Box::new(move |a, _ms, _capped, f| {
                    let Some(v) = a.view_of(id) else { return send(a.gone(id)) };
                    let call = call.replace(FMARK, &f);
                    a.js(&v, format!("return window.__lite && window.__lite.article ? {call} : null"), move |res| match res {
                        Ok(Value::Object(mut o)) => {
                            o.remove("doc");
                            if o.get("ok") == Some(&Value::Bool(false)) {
                                return send(Value::Object(o));
                            }
                            let mut out = json!({"ok":true,"tab":id,"untrusted":true});
                            for (k, v) in o {
                                out[k] = v;
                            }
                            send(out)
                        }
                        Ok(_) => send(json!({"ok":false,"error":"this page has no agent script"})),
                        Err(e) => send(json!({"ok":false,"error":format!("read failed: {e}")})),
                    });
                }));
            }
            "read" => {
                let n = args.first().and_then(|a| parse_ref(a)).filter(|_| !args[0].starts_with("--"));
                let all = args.iter().any(|a| a == "--all");
                let from = flag_num(&args, "--from").unwrap_or(0);
                let n_js = n.map(|x| x.to_string()).unwrap_or("null".into());
                if let Some(n) = n.filter(|n| *n >= crate::frames::BASE) {
                    // r9t frames: the ref is inside a frame; that frame answers.
                    return self.frame_read(id, n, "read", from, Rc::new(send));
                }
                // prod6 (LITE_PLAIN_ERRORS): a blank tab has nothing to read; say so (it
                // gave an empty, successful reply).
                let vu = self.view_of(id).and_then(|v| v.uri()).map(|u| u.to_string()).unwrap_or_default();
                let blank = vu == "about:blank" || (vu.is_empty() && self.with(id, |t| t.uri.is_empty() || t.uri == "about:blank").unwrap_or(false));
                if blank {
                    let (e, nx) = self.no_script_reason(id);
                    return send(json!({"ok":false,"tab":id,"error":e,"next":nx}));
                }
                let lean = self.with(id, |t| t.way.lean).unwrap_or(false);
                self.settle_f(id, Box::new(move |a, _ms, _capped, f| {
                    let Some(v) = a.view_of(id) else { return send(a.gone(id)) };
                    a.js(&v, format!("const l = window.__lite; if (!l) return null; const r = l.read({n_js}, {all}, {from}, {doc_js}, {f}); if (r && {lean} && l.picsOut) r.pics_out = l.picsOut(); return r;"), move |res| match res {
                        Ok(Value::Object(mut o)) => {
                            o.remove("doc");
                            if o.get("ok") == Some(&Value::Bool(false)) {
                                return send(Value::Object(o));
                            }
                            let mut out = json!({"ok":true,"tab":id,"untrusted":true});
                            for (k, v) in o {
                                out[k] = v;
                            }
                            send(out)
                        }
                        Ok(_) => send(json!({"ok":false,"error":"this page has no agent script"})),
                        Err(e) => send(json!({"ok":false,"error":format!("read failed: {e}")})),
                    });
                }));
            }
            "click" | "fill" | "press" => {
                let (kind, session) = (r.cmd.clone(), r.session.clone());
                // Round 3: an agent action counts as someone acting on the page.
                self.touch(id, &kind);
                // 7: --wait TEXT / --wait-gone TEXT / --timeout S come out first.
                let (mut args, wait) = take_wait(&args, false);
                // Build 9: the next step waits for what it names (litectl steps, look).
                let soon = args.iter().any(|a| a == "--soon");
                args.retain(|a| a != "--soon");
                // Fast reply (skip settle_smart & ready_gate when no navigation started).
                let fast = take_fast(&mut args) || fast_act();
                // signed.rs: which controls an agent needs `--confirm` for. A command with no
                // session is a person's own and is never judged.
                let signed = self.with(id, |t| t.signed).unwrap_or(false);
                let off = crate::signed::confirm_off(&self.view_of(id).and_then(|v| v.uri()).map(|u| u.to_string()).unwrap_or_default());
                let judge = if session.is_none() { 0 } else if args.iter().any(|a| a == "--confirm") { 2 } else if off.is_some() { 3 } else { 1 };
                args.retain(|a| a != "--confirm");
                // The block list goes with the action and is checked in the document acted on.
                let listed = if session.is_some() && crate::signed::acts_on_page(&kind, &args) { crate::signed::js_list() } else { Value::Null };
                let guard = crate::signed::js_guard(&listed);
                let listed_frames = if listed.is_null() { Value::Null } else { crate::frames::listed_frames(id, "") };
                let send = {
                    let (cmd, given) = (r.cmd.clone(), r.args.clone());
                    move |v: Value| {
                        let mut v = crate::signed::listed_reply(v);
                        if v["held"] == true {
                            return send(crate::signed::refusal(v["error"].as_str().unwrap_or(""), &cmd, &given));
                        }
                        if let Some(o) = v.as_object_mut() {
                            if o.remove("unasked").is_some() {
                                o.insert("confirm".into(), off.clone().unwrap_or_default().into());
                            }
                        }
                        send(v)
                    }
                };
                // Keep `--confirm` out of typed text unless `--literal` was explicitly passed
                // (e.g. via `fill TARGET --file PATH` or `--literal` for social posts).
                let literal = kind == "fill" && args.iter().any(|a| a == "--literal");
                if literal {
                    args.retain(|a| a != "--literal");
                }
                if kind == "fill" && !literal {
                    for a in args.iter_mut().skip(1) {
                        *a = crate::signed::no_flag(a);
                    }
                }
                // Evals 1: `--at X,Y` (click only) comes out before the name is read.
                let mut at_js = "null".to_string();
                if let Some(i) = args.iter().position(|a| a == "--at") {
                    let xy: Vec<f64> = args.get(i + 1).map(|v| v.split(',').filter_map(|n| n.trim().parse().ok()).collect()).unwrap_or_default();
                    if kind != "click" || xy.len() != 2 || xy.iter().any(|v| !(0.0..=20000.0).contains(v)) {
                        return send(json!({"ok":false,"error":"usage: click REF|css:SELECTOR --at X,Y (a point in the picture litectl shot gives)","next":"litectl shot /tmp/page.png"}));
                    }
                    at_js = format!("[{},{}]", xy[0], xy[1]);
                    args.drain(i..=i + 1);
                }
                // Evals 3: `--hover` (sent by `litectl hover TARGET`): move the pointer there, no click.
                let mut hover_js = "false";
                if let Some(i) = args.iter().position(|a| a == "--hover") {
                    if kind == "click" { hover_js = "true"; }
                    args.remove(i);
                }
                // Evals 4: `click TARGET --right`: the secondary button (a page's own menu).
                let mut right_js = "false";
                if let Some(i) = args.iter().position(|a| a == "--right") {
                    if kind == "click" { right_js = "true"; }
                    args.remove(i);
                }
                // `click TARGET --double`: two clicks and the double-click event.
                let mut dbl_js = "false";
                if let Some(i) = args.iter().position(|a| a == "--double") {
                    if kind == "click" { dbl_js = "true"; }
                    args.remove(i);
                }
                // Web test 12: `click TARGET --hold S`: press, keep down S seconds, let go.
                let mut hold_js = "0".to_string();
                if let Some(i) = args.iter().position(|a| a == "--hold") {
                    if kind == "click" && i + 1 < args.len() {
                        if let Ok(v) = args[i + 1].parse::<f64>() {
                            if v > 0.0 { hold_js = format!("{}", v.min(10.0)); }
                        }
                        args.remove(i + 1);
                    }
                    args.remove(i);
                }
                // Evals 4: `--drag-to TARGET` (sent by `litectl drag SOURCE TARGET`).
                let mut drag_js = "null".to_string();
                if let Some(i) = args.iter().position(|a| a == "--drag-to") {
                    let Some(to) = args.get(i + 1).cloned().filter(|_| kind == "click") else {
                        return send(json!({"ok":false,"error":"usage: drag SOURCE TARGET (each a ref, a name or css:SELECTOR)","next":"litectl drag css:#card-3 css:#done"}));
                    };
                    drag_js = serde_json::to_string(&to).unwrap_or_else(|_| "null".into());
                    args.drain(i..=i + 1);
                }
                // Evals 4: an option lite does not know was ignored and the plain action done
                // (`click 1 --button right` clicked). Now refused, with the options there are.
                if kind == "click" && args.len() > 1 {
                    if let Some(bad) = args.iter().skip(1).find(|a| a.starts_with("--") && a.len() > 2 && a[2..].chars().all(|c| c.is_ascii_lowercase() || c == '-')) {
                        let b: String = bad.chars().take(24).collect();
                        return send(json!({"ok":false,"error":format!("click has no option {b}; nothing was done"),
                            "next":"litectl help # click takes --wait TEXT, --wait-gone TEXT, --timeout S, --at X,Y, --right, --double, --hold S"}));
                    }
                }
                // Round 8 (LITE_NAME_CLICK): `click Reject all` clicks the one shown control
                // with exactly that name; no ref, so no snapshot is needed first.
                // prod3 (fault C2): `click name:3` (or `click '"3"'`) is the control named
                // 3; a bare number is always a ref.
                // prod4 (fault E): what was typed for a ref click (`3`, `[3]`), so agent.js
                // can refuse when another control is named exactly that; `ref:3` is the ref
                // only, with no such check.
                let mut typed_ref: Option<String> = None;
                if kind == "click" {
                    if let Some(a0) = args.first().cloned() {
                        if let Some(rest) = a0.strip_prefix("name:") {
                            args[0] = format!("\"{}\"", rest.trim_matches('"'));
                        } else if let Some(rest) = a0.strip_prefix("ref:").filter(|_| crate::tabs::prod4("LITE_PROD4_NAMES")) {
                            args[0] = rest.to_string();
                        } else if parse_ref(&a0).is_some() && crate::tabs::prod4("LITE_PROD4_NAMES") {
                            // A tab-qualified ref (2:7) is the ref part.
                            typed_ref = Some(a0.rsplit(':').next().unwrap_or(&a0).to_string());
                        }
                    }
                }
                let by_name = kind == "click"
                    && args.first().map(|a| parse_ref(a).is_none() && !a.starts_with("--") && (!is_tab_ref(a) || is_css(a) || (a.starts_with('"')))).unwrap_or(false);
                let name_arg = if by_name {
                    let t = args.iter().filter(|a| !a.starts_with("--")).cloned().collect::<Vec<_>>().join(" ");
                    let t = t.trim();
                    let t = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(t);
                    let t = t.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')).unwrap_or(t);
                    Some(t.to_string())
                } else {
                    None
                };
                // Round 7 (#155, LITE_REF_TAB): refs belong to one tab. `TAB:N` names it;
                // otherwise it is the tab refs were last given for. On another shown tab
                // the action is refused and nothing is done.
                if self.set.ref_tab && !by_name {
                    let mut named: Option<u32> = None;
                    let ref_at: &[usize] = if kind == "press" { &[0, 1] } else { &[0] };
                    for &k in ref_at {
                        if let Some(a) = args.get(k).cloned() {
                            if let Some((t, n)) = a.split_once(':') {
                                if let (Ok(t), Some(_)) = (t.trim_start_matches('t').parse::<u32>(), parse_ref(n)) {
                                    named = Some(t);
                                    args[k] = n.to_string();
                                }
                            }
                        }
                    }
                    let has_ref = match kind.as_str() {
                        "press" => args.iter().take(2).filter(|a| parse_ref(a).is_some()).count() > 0 && args.len() > 1,
                        _ => true,
                    };
                    let want = named.or(refs_want);
                    if has_ref {
                        if let Some(w) = want.filter(|w| *w != id) {
                            return send(json!({"ok":false,"tab":id,
                                "error":format!("refs are from tab {w}, but tab {id} is shown; nothing was done"),
                                "next":format!("litectl snapshot # new refs for tab {id}; or go back: litectl tab {w}")}));
                        }
                    }
                }
                // click N | fill N TEXT... | press KEY [N] | press N KEY
                let (n, arg): (Option<u32>, String) = match kind.as_str() {
                    "click" => (args.first().and_then(|a| parse_ref(a)), String::new()),
                    "fill" => (args.first().and_then(|a| parse_ref(a)), args.get(1..).map(|x| x.join(" ")).unwrap_or_default()),
                    _ => match (args.first(), args.get(1)) {
                        (Some(a), Some(b)) if parse_ref(a).is_some() => (parse_ref(a), b.clone()),
                        (Some(a), Some(b)) => (parse_ref(b), a.clone()),
                        (Some(a), None) => (None, a.clone()),
                        _ => (None, String::new()),
                    },
                };
                let (n, arg) = match &name_arg { Some(t) => (None, t.clone()), None => (n, arg) };
                // Web test 16: `press KEY TARGET` with a target that is not a ref was sent
                // to whatever had the focus, with no word of it. Refused now.
                if kind == "press" && n.is_none() {
                    if let Some(t) = args.get(1).filter(|t| !t.starts_with("--")) {
                        return send(json!({"ok":false,"error":format!("press takes a ref or css:SELECTOR as its target, and {} is neither (or matches nothing shown); no key was sent", t.chars().take(60).collect::<String>()),
                            "next":"litectl snapshot # then litectl press, the key, and a ref or css:SELECTOR (neither: what has the focus gets it)"}));
                    }
                }
                let doc_js = if by_name { "null".to_string() } else { doc_js.clone() };
                if (kind != "press" && n.is_none() && !by_name) || (kind == "press" && arg.is_empty()) {
                    return send(json!({"ok":false,"error":format!("usage: {}", match kind.as_str() {
                        "click" => "click REF [--wait TEXT] | click NAME", "fill" => "fill REF TEXT [--wait TEXT]", _ => "press KEY [REF] [--wait TEXT]"}),"next":"litectl snapshot"}));
                }
                // r9t frames: a ref inside a frame goes to that frame (it acts and says
                // what changed there).
                if let Some(n) = n.filter(|n| *n >= crate::frames::BASE) {
                    return match crate::frames::by_k(id, n / crate::frames::BASE) {
                        Some((fid, _, _)) => {
                            let opts = serde_json::from_str::<Value>(&format!("{{\"at\":{at_js},\"hover\":{hover_js},\"dragTo\":{drag_js},\"right\":{right_js},\"dbl\":{dbl_js},\"hold\":{hold_js},\"judge\":{judge},\"signed\":{signed},\"listed\":{listed}}}")).ok();
                            crate::frames::ACT_OPTS.with(|o| *o.borrow_mut() = opts);
                            crate::frames::act(self, id, fid, Some(n), kind, arg, wait, Rc::new(send))
                        }
                        None => send(json!({"ok":false,"tab":id,"error":format!("no [{n}]: its frame has gone or loaded a new page; nothing was done"),"next":"litectl snapshot"})),
                    };
                }
                // Text already in the frames does not count for this action's --wait.
                let framed = crate::frames::has_frames(id);
                if framed {
                    crate::frames::broadcast(self, id, json!({"op":"mark"}), None);
                }
                let n_js = n.map(|x| x.to_string()).unwrap_or("null".into());
                let w_js = wait
                    .as_ref()
                    .map(|w| json!({"text": w.text, "gone": w.gone, "ms": w.ms, "exact": w.exact}).to_string())
                    .unwrap_or_else(|| "null".into());
                // prod3 (fault C3): `click NAME` on a page with frames asks the frames
                // first; if the name is also in a frame, the top page refuses and lists both
                // (before, the top page's control was clicked and the frame never asked).
                let frame_hits = FRAME_HITS.with(|f| std::mem::take(&mut *f.borrow_mut()));
                let typed_js = typed_ref.as_deref().map(js_str).unwrap_or_else(|| "null".into());
                // Web test 17: kept for a click by name that turns out to be in a frame.
                let frame_opts = serde_json::from_str::<Value>(&format!("{{\"at\":{at_js},\"hover\":{hover_js},\"dragTo\":{drag_js},\"right\":{right_js},\"dbl\":{dbl_js},\"hold\":{hold_js},\"judge\":{judge},\"signed\":{signed},\"listed\":{listed}}}")).ok();
                let body = format!(
                    "const l = window.__lite; if (!l) return null; if (l.hydWait) await l.hydWait(); {guard}l.listedFrames = {listed_frames}; l.typedRef = {typed_js}; l.at = {at_js}; l.hover = {hover_js}; l.dragTo = {drag_js}; l.right = {right_js}; l.dbl = {dbl_js}; l.hold = {hold_js}; l.judge = {judge}; l.signedIn = {signed}; let r; try {{ r = await l.act({}, {n_js}, {}, {doc_js}, {w_js}, {}); }} finally {{ l.typedRef = null; l.at = null; l.hover = false; l.dragTo = null; l.right = false; l.dbl = false; l.hold = 0; l.judge = 0; l.signedIn = false; l.listedFrames = null; }} r.doc = l.doc; return r;",
                    js_str(&kind),
                    js_str(&arg),
                    json!(frame_hits)
                );
                let me = self.me.clone();
                let t0 = Instant::now();
                // 3: tabs a page opens during this action are reported in the reply.
                let n_opened = self.opened.borrow().len();
                let send: Rc<dyn Fn(Value)> = Rc::new(send);
                // r9u fix6 (LITE_FIX6): a top-page action on a page with frames whose reply
                // says "nothing" is checked against the frames' addresses (a frame told to
                // load a new page without its src attribute changing). Loop 3: it waits (up
                // to 1 s) only while a frame is being left; see frames::note_other_frames.
                let send: Rc<dyn Fn(Value)> = if framed {
                    let (inner, furls, me2) = (send, crate::frames::frame_state(id), self.me.clone());
                    Rc::new(move |v: Value| match v {
                        Value::Object(o) if o.contains_key("nothing") => crate::frames::note_other_frames(me2.clone(), id, furls.clone(), o, 20, inner.clone()),
                        v => inner(v),
                    })
                } else {
                    send
                };
                self.js(&view, body, move |res| {
                    let Some(a) = me.upgrade() else { return };
                    let mut first = match res {
                        Ok(Value::Object(o)) => o,
                        Ok(_) => return send(json!({"ok":false,"error":"this page has no agent script","next":"litectl tabs # or open a page: litectl open ADDRESS"})),
                        Err(e) => return send(json!({"ok":false,"error":format!("{kind} failed: {e}"),"next":"litectl snapshot"})),
                    };
                    let act_doc = first.remove("doc").and_then(|d| d.as_str().map(String::from));
                    // r9t frames: a key with no ref while the focus is inside a frame.
                    if let Some(j) = first.get("route").and_then(|r| r.as_array()).and_then(|r| r.first()).and_then(|j| j.as_u64()) {
                        return match crate::frames::by_path(id, &j.to_string()) {
                            Some(fid) => {
                                crate::frames::ACT_OPTS.with(|o| *o.borrow_mut() = frame_opts.clone());
                                crate::frames::act(&a, id, fid, None, kind, arg, wait, send)
                            }
                            None => send(json!({"ok":false,"tab":id,"error":"the focus is in a frame lite cannot reach; nothing was done","next":"litectl snapshot # then press the key with a ref"})),
                        };
                    }
                    // r9t frames: `click NAME` with no such control on the top page: look in
                    // the frames. Exactly one match there is clicked.
                    let no_name = first.get("error").and_then(|e| e.as_str()).map(|e| e.starts_with("no shown control has exactly that name")).unwrap_or(false);
                    if no_name && framed && by_name {
                        return name_in_frames(&a, id, arg, wait, first, frame_opts.clone(), send);
                    }
                    if first.get("ok") != Some(&Value::Bool(true)) {
                        if first.contains_key("candidates") {
                            a.refs_by.borrow_mut().insert(session.clone(), id);
                            gave_refs(&a.me(), id, act_doc.map(Value::from));
                        }
                        return send(Value::Object(first)); // refused: nothing was done
                    }
                    let mut out = json!({"ok":true,"tab":id});
                    for (k, v) in first {
                        out[k] = v;
                    }
                    if let Some(w) = wait {
                        // 7: reply as soon as the text shows (or is gone); no quiet wait.
                        let did = out["did"].as_str().unwrap_or("done").to_string();
                        let (gone, ms, capped) = (w.gone, w.ms, w.capped);
                        a.wait_text(id, w, Box::new(move |a, res| {
                            if res["ok"] != true {
                                return send(wait_failed(&res, gone, ms, Some(&did)));
                            }
                            out["waited"] = format!("{} ms", res["ms"]).into();
                            if capped {
                                out["note"] = "wait limit cut to 30 s".into();
                            }
                            a.action_reply(id, out, act_doc, n_opened, t0, false, send);
                        }));
                    } else if fast && out.get("nav").is_none() && !a.view_of(id).map(|v| v.is_loading()).unwrap_or(false) {
                        // Skip settle_smart and ready_gate for non-navigating fast actions.
                        a.action_reply(id, out, act_doc, n_opened, t0, true, send);
                    } else if fast && (out.get("nav").is_some() || a.view_of(id).map(|v| v.is_loading()).unwrap_or(false)) {
                        // A load started after all: wait for load completion, then reply fast.
                        a.settle_loaded(id, t0, Box::new(move |a, _ms, capped| {
                            if capped {
                                out["busy"] = "page still changing after 5 s".into();
                            }
                            a.action_reply(id, out, act_doc, n_opened, t0, true, send);
                        }));
                    } else if out.get("nav").is_none() {
                        // Idea 1: follow what the action started instead of a fixed quiet time.
                        let scrolls = kind == "press" && matches!(arg.as_str(), "PageDown" | "PageUp" | "End" | "Home" | "ArrowDown" | "ArrowUp" | "Space");
                        let most = if scrolls { Duration::from_millis(1500) } else { CAP };
                        a.settle_smart(id, t0, most, soon, Box::new(move |a, _ms, capped| {
                            if capped {
                                out["busy"] = "page still changing after 5 s".into();
                            }
                            a.ready_reply(id, out, act_doc, n_opened, t0, soon, net_before, send);
                        }));
                    } else if soon {
                        a.settle_loaded(id, t0, Box::new(move |a, _ms, capped| {
                            if capped {
                                out["busy"] = "page still changing after 5 s".into();
                            }
                            a.ready_reply(id, out, act_doc, n_opened, t0, soon, net_before, send);
                        }));
                    } else if fast_act() {
                        // 8: reply once the page is not loading; no quiet wait.
                        a.settle_q(id, Duration::ZERO, 0, Box::new(move |a, _ms, _capped| {
                            a.action_reply(id, out, act_doc, n_opened, t0, true, send);
                        }));
                    } else {
                        a.settle(id, Duration::from_millis(quiet_ms()), Box::new(move |a, _ms, capped| {
                            if capped {
                                out["busy"] = "page still changing after 5 s".into();
                            }
                            a.ready_reply(id, out, act_doc, n_opened, t0, soon, net_before, send);
                        }));
                    }
                });
            }
            "wait" => {
                let (_, spec) = take_wait(&args, true);
                let Some(spec) = spec else {
                    return send(json!({"ok":false,"error":"usage: wait TEXT [--gone] [--now] [--timeout S]","next":"litectl wait \"Saved\""}));
                };
                let (gone, ms, capped) = (spec.gone, spec.ms, spec.capped);
                self.wait_text(id, spec, Box::new(move |_a, res| {
                    if res["ok"] != true {
                        return send(wait_failed(&res, gone, ms, None));
                    }
                    let mut v = json!({"ok":true,"tab":id,"waited":format!("{} ms", res["ms"])});
                    if capped {
                        v["note"] = "wait limit cut to 30 s".into();
                    }
                    send(v)
                }));
            }
            "net" => {
                // fix3: rows come from lite's own request record (src/netlog.rs), which has
                // status codes and failures; the page's timing entries had neither.
                let args = args.clone();
                self.settle(id, Duration::ZERO, Box::new(move |a, _ms, _capped| {
                    let url = a.view_of(id).and_then(|v| v.uri()).map(|s| s.to_string()).unwrap_or_default();
                    crate::netlog::cmd(id, &args, Box::new(move |mut out| {
                        if out["ok"] == true {
                            out["tab"] = id.into();
                            out["url"] = url.into();
                        }
                        send(out)
                    }));
                }));
            }
            _ => send(json!({"ok":false,"error":"not an agent command"})),
        }
    }
}

/// r9t frames: `click NAME` found nothing on the top page (`top` is that refusal). Ask
/// every frame; exactly one control with that name in all of them is clicked there.
fn name_in_frames(a: &App, id: u32, name: String, wait: Option<WaitSpec>, top: serde_json::Map<String, Value>, opts: Option<Value>, send: Rc<dyn Fn(Value)>) {
    crate::frames::request_all(a, id, json!({"op":"names","arg":name}), 1500, move |a, list| {
        let mut hits: Vec<(String, u32, String)> = vec![];
        let mut near: Vec<String> = top.get("candidates").and_then(|c| c.as_array()).cloned().unwrap_or_default()
            .iter().filter_map(|x| x.as_str().map(String::from)).collect();
        for (fid, _, _, r) in &list {
            let Some(r) = r else { continue };
            for h in r["hits"].as_array().cloned().unwrap_or_default() {
                if let Some(n) = h["ref"].as_u64() {
                    hits.push((fid.clone(), n as u32, h["line"].as_str().unwrap_or("").to_string()));
                }
            }
            near.extend(r["near"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(String::from)));
        }
        if hits.len() == 1 {
            let (fid, n, _) = hits.remove(0);
            crate::frames::ACT_OPTS.with(|o| *o.borrow_mut() = opts);
            return crate::frames::act(a, id, fid, Some(n), "click".into(), String::new(), wait, send);
        }
        if hits.len() > 1 {
            return send(json!({"ok":false,"tab":id,"error":format!("{} controls in frames have that name; nothing was done", hits.len()),
                "next":format!("litectl click {} # or another of the refs below", hits[0].1),"candidates":hits.iter().take(8).map(|h| h.2.clone()).collect::<Vec<_>>()}));
        }
        let mut v = Value::Object(top);
        if !near.is_empty() {
            near.truncate(8);
            v["candidates"] = json!(near);
            if let Some(n) = near[0].trim_start_matches('[').split(']').next().filter(|n| n.parse::<u32>().is_ok()) {
                v["next"] = format!("litectl click {n} # or another of the refs below").into();
            }
        }
        send(v)
    });
}

/// fix2 (gaps A, B): `query SELECTOR [--attrs] [--nth N] [--from N]`. Asks the top page
/// and every linked frame (agent.js lite.query; the selector is only data for
/// querySelectorAll) and numbers the matches in page order, frames after the top page,
/// each frame's under a "(frame ADDRESS)" line. `--nth N` gives match N alone; otherwise
/// about 3,300 characters of lines from match `--from` on. (`--scroll` is litectl's.)
fn query_cmd(a: &App, id: u32, args: Vec<String>, send: Rc<dyn Fn(Value)>) {
    let attrs = args.iter().any(|x| x == "--attrs");
    let nth = flag_num(&args, "--nth").map(|n| n as usize);
    let from = flag_num(&args, "--from").unwrap_or(1).max(1) as usize;
    let mut sel = vec![];
    let mut k = 0;
    while k < args.len() {
        match args[k].as_str() {
            "--nth" | "--from" => k += 2,
            "--attrs" | "--scroll" => k += 1,
            // Web test 2: `query .quote --help` ran as a query for nothing. An option
            // lite does not know is refused (a selector never starts with --).
            x if x.starts_with("--") && x.len() > 2 && x[2..].chars().all(|c| c.is_ascii_lowercase() || c == '-') => {
                let b: String = x.chars().take(24).collect();
                return send(json!({"ok":false,"error":format!("query has no option {b}; nothing was done"),"next":"litectl query 'li a' --attrs # an example; also --nth N, --from N, --scroll"}));
            }
            _ => {
                sel.push(args[k].clone());
                k += 1;
            }
        }
    }
    let sel = sel.join(" ");
    if sel.trim().is_empty() {
        return send(json!({"ok":false,"error":"usage: query SELECTOR [--attrs] [--nth N] [--from N] [--scroll]","next":"litectl query 'input#entries' --attrs"}));
    }
    let call = format!(
        "return window.__lite && window.__lite.query ? window.__lite.query({}, {attrs}) : null",
        Value::String(sel.clone())
    );
    let me = a.me.clone();
    a.settle_ready(id, Box::new(move |a, _ms, _capped| {
        let Some(v) = a.view_of(id) else { return send(a.gone(id)) };
        a.js(&v, call, move |res| {
            let Some(a) = me.upgrade() else { return };
            let mut top = match res {
                Ok(Value::Object(o)) => o,
                Ok(_) => return send(json!({"ok":false,"error":"this page has no agent script (about:blank, a PDF or an error page)","next":"litectl tabs # or open a page: litectl open ADDRESS"})),
                Err(e) => return send(json!({"ok":false,"error":format!("query failed: {e}")})),
            };
            if top.get("ok") != Some(&Value::Bool(true)) {
                top.insert("tab".into(), id.into());
                return send(Value::Object(top)); // bad selector: lite's own words only
            }
            // Cloud race 3: refs that query gives are refs of the page as it is now, as a
            // snapshot's are. Before, a click on one was refused ("the page has changed
            // since your last snapshot") whenever the last snapshot was of an earlier page.
            if let Some(d) = top.get("doc").and_then(|d| d.as_str()).map(String::from) {
                a.with(id, |t| t.snap_doc = Some(d));
            }
            let req = json!({"op":"query","sel":sel.clone(),"attrs":attrs});
            crate::frames::request_all(&a, id, req, 1500, move |_a, mut list| {
                // (frame header or None, line); numbered later.
                let lines = |o: &Value| -> Vec<String> { o["lines"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(String::from)).collect() };
                let mut count = top.get("count").and_then(|c| c.as_u64()).unwrap_or(0);
                // prod3 (fault D6): how many of the matches are shown (page and frames).
                let mut shown = top.get("count_shown").and_then(|c| c.as_u64());
                let mut rows: Vec<(Option<String>, String)> = lines(&Value::Object(top.clone())).into_iter().map(|l| (None, l)).collect();
                list.sort_by(|x, y| x.1.cmp(&y.1));
                let mut unanswered = 0;
                for (_, _, url, r) in list {
                    match r {
                        Some(r) if r["ok"] == true => {
                            count += r["count"].as_u64().unwrap_or(0);
                            if let Some(k) = shown.as_mut() {
                                *k += r["count_shown"].as_u64().unwrap_or(0);
                            }
                            let head = format!("(frame {})", crate::frames::label(&url));
                            rows.extend(lines(&r).into_iter().map(|l| (Some(head.clone()), l)));
                        }
                        _ => unanswered += 1,
                    }
                }
                let mut out = json!({"ok":true,"tab":id,"untrusted":true,"count":count});
                if let Some(k) = shown {
                    out["count_shown"] = k.into();
                }
                if let Some(u) = top.get("url") {
                    out["url"] = u.clone();
                }
                // Web test 13: the page's own note (matches inside open shadow roots).
                if let Some(nt) = top.get("note").and_then(|n| n.as_str()) {
                    out["note"] = nt.into();
                }
                if unanswered > 0 {
                    out["note"] = format!("{unanswered} frame(s) did not answer and are not counted").into();
                }
                let q = if sel.contains('\'') { format!("\"{sel}\"") } else { format!("'{sel}'") };
                let mut found: Vec<String> = vec![];
                let mut last_head: Option<String> = None;
                let mut push = |found: &mut Vec<String>, head: &Option<String>, line: String| {
                    if head != &last_head {
                        if let Some(h) = head {
                            found.push(h.clone());
                        }
                        last_head = head.clone();
                    }
                    found.push(line);
                };
                if let Some(n) = nth {
                    match rows.get(n.wrapping_sub(1)) {
                        Some((h, l)) if n >= 1 => push(&mut found, h, format!("{n}. {l}")),
                        _ => {
                            return send(json!({"ok":false,"tab":id,"count":count,
                                "error":format!("there is no match {n}: the selector matches {count} element(s) now"),
                                "next":format!("litectl query {q} --nth {n} --scroll # loads more of a list first")}));
                        }
                    }
                } else {
                    let mut size = 0;
                    let mut i = from - 1;
                    while i < rows.len() {
                        let (h, l) = &rows[i];
                        if size + l.len() > 3300 && !found.is_empty() {
                            break;
                        }
                        size += l.len() + 6;
                        push(&mut found, h, format!("{}. {l}", i + 1));
                        i += 1;
                    }
                    if i < rows.len() {
                        out["more"] = format!("{} more matches: litectl query {q} --from {}", rows.len() - i, i + 1).into();
                    } else if (rows.len() as u64) < count {
                        out["more"] = format!("{} more matches not listed (500 per page or frame)", count - rows.len() as u64).into();
                    }
                }
                if count == 0 {
                    out["next"] = "litectl snapshot --ids # no element matches".into();
                }
                out["found"] = json!(found);
                send(out)
            });
        });
    }));
}

/// Reply for a wait that ran out of time: one error line (saying what was done, if
/// an action came first), then at most two lines of what did appear (page text, so it
/// is printed below the marker). Exit code 1.
/// prod5 (fault 6): WebKit's load error in plain words.
/// prod5 (fault 6, LITE_PLAIN_ERRORS): WebKit's script-call errors in plain words
/// ("read failed: Unsupported result type" told an agent nothing).
pub fn plain_js_error(e: &str) -> String {
    
    if e.contains("Unsupported result type") {
        "the page gave lite no usable answer (it was busy running its own scripts, or being replaced); try the command again in a few seconds".into()
    } else if e.contains("context") && (e.contains("destroyed") || e.contains("invalid")) {
        format!("the page was replaced while lite read it ({e}); try the command again")
    } else {
        e.to_string()
    }
}

pub fn plain_load_error(e: &str) -> String {
    let l = e.to_lowercase();
    if l.contains("resolve") || l.contains("unknown host") || l.contains("name or service") {
        format!("the host name could not be found (no such site, or no network) ({e})")
    } else if l.contains("refused") {
        format!("the connection was refused (nothing answers at that address and port) ({e})")
    } else if l.contains("timed out") || l.contains("timeout") {
        format!("the site did not answer in time ({e})")
    } else if l.contains("certificate") || l.contains("tls") {
        format!("the site's security certificate was not accepted ({e})")
    } else if l.contains("cancel") {
        format!("the load was stopped ({e})")
    } else {
        e.to_string()
    }
}

/// A reply just gave refs of page `doc` in tab `id`: they are good until the page changes.
/// (Only `snapshot` and `query` said so, and a ref from `find`, `look --for` or a refused
/// click's list was then refused as an old page's.)
fn gave_refs(me: &std::rc::Weak<App>, id: u32, doc: Option<Value>) {
    if let (Some(a), Some(d)) = (me.upgrade(), doc.and_then(|d| d.as_str().map(String::from))) {
        a.with(id, |t| t.snap_doc = Some(d));
    }
}

/// `s` as one word of a shell line.
pub fn shell_word(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).take(300).collect();
    if s.chars().all(|c| c.is_ascii_alphanumeric() || "/:.-_~%=,@+".contains(c)) { s } else { format!("'{}'", s.replace('\'', "%27")) }
}

// Build 10: what ready_gate said for the read now under way in a tab, for its reply.
thread_local! { static READY: RefCell<std::collections::HashMap<u32, Value>> = RefCell::new(Default::default()); }

/// Build 10: put the page's answer (agent.js ready) into a reply. Lite's own words only: these
/// lines stand above the page block. Build 11: the page's text is always given with `stale:`,
/// and it is not called the old page's: a page may well keep its text at both addresses.
fn not_ready(r: &Value, out: &mut Value) {
    if r["s"] == "stale" {
        out["stale"] = "the address changed but the text did not; if you expect new text: wait TEXT".into();
    } else if r["s"] == "bare" {
        out["not ready"] = if r["notice"] == true { "the page shows only a loading notice after 3 s; wait TEXT" } else { "the page shows almost no text after 3 s and is still fetching; wait TEXT" }.into();
    } else if r["same"] == true {
        // Build 12: printed as `note:`. Never the old text in silence.
        out["same_text"] = "address changed, text did not; wait TEXT if you expected new text".into();
    }
}

fn agent_shown() -> bool {
    matches!(std::env::var("LITE_AGENT_SHOWN").as_deref(), Ok("on") | Ok("1") | Ok("yes"))
}

/// Cloud race 3: `click css:SELECTOR` (the first shown match).
fn is_css(a: &str) -> bool {
    a.get(..4).map(|p| p.eq_ignore_ascii_case("css:")).unwrap_or(false)
}

pub fn wait_failed(res: &Value, gone: bool, ms: u64, did: Option<&str>) -> Value {
    if res.get("timeout").is_none() {
        return json!({"ok":false,"error":res["error"].as_str().unwrap_or("wait failed")});
    }
    let what = if gone { "was still there" } else { "did not appear" };
    let head = did.map(|d| format!("{d}, but the text {what}")).unwrap_or_else(|| format!("the text {what}"));
    let mut v = json!({"ok":false,"error":format!("{head} within {:.1} s", ms as f64 / 1000.0)});
    match res["seen"].as_array() {
        Some(a) if !a.is_empty() => {
            let j: Vec<String> = a.iter().take(2).filter_map(|x| x.as_str().map(String::from)).collect();
            v["seen_on_page"] = j.join(" | ").chars().take(160).collect::<String>().into();
        }
        _ => v["nothing"] = "no new text appeared".into(),
    }
    // Cloud race 3: controls that came while waiting (the text may need one of them).
    if let Some(a) = res["new_controls"].as_array().filter(|a| !a.is_empty()) {
        v["new_controls"] = a.clone().into();
        v["next"] = "litectl snapshot # a control appeared while you waited (new_controls); the text may need a click on it".into();
    }
    v
}

/// The names in a `playbook:` line ("game (a canvas: ...), cookies: litectl playbook NAME")
/// that this session has not been told yet; None when it knows them all.
fn hint_once(session: &str, line: &str) -> Option<String> {
    thread_local!(static TOLD: std::cell::RefCell<std::collections::HashSet<(String, String)>> = Default::default());
    let list = line.strip_suffix(": litectl playbook NAME")?;
    // A name's note in brackets may hold a comma: split only outside them.
    let (mut names, mut depth) = (vec![String::new()], 0);
    for c in list.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                names.push(String::new());
                continue;
            }
            _ => {}
        }
        names.last_mut().unwrap().push(c);
    }
    let new: Vec<String> = TOLD.with(|t| {
        let mut t = t.borrow_mut();
        names.iter().map(|n| n.trim().to_string()).filter(|n| t.insert((session.to_string(), n.split(' ').next().unwrap_or("").to_string()))).collect()
    });
    (!new.is_empty()).then(|| format!("{}: litectl playbook NAME", new.join(", ")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_playbook_is_named_once_a_session() {
        let l = "game (a canvas: shot, then click), cookies: litectl playbook NAME";
        assert_eq!(super::hint_once("a", l).as_deref(), Some(l));
        assert_eq!(super::hint_once("a", l), None);
        assert_eq!(super::hint_once("a", "cookies, form: litectl playbook NAME").as_deref(), Some("form: litectl playbook NAME"));
        assert_eq!(super::hint_once("b", l).as_deref(), Some(l));
    }

    // prod5 (fault 6): WebKit's "Unsupported result type" becomes plain words.
    #[test]
    fn plain_js_error_words() {
        let m = super::plain_js_error("Unsupported result type");
        assert!(!m.contains("Unsupported"), "{m}");
        assert!(m.contains("try the command again"), "{m}");
        assert!(super::plain_load_error("Error resolving \"x.invalid\": Name or service not known").contains("could not be found"));
        assert!(super::plain_load_error("Could not connect to 127.0.0.1: Connection refused").contains("refused"));
    }
    use super::*;
    #[test]
    fn refs_parse() {
        for s in ["12", "[12]", "@12", "e12", " 12 "] {
            assert_eq!(parse_ref(s), Some(12), "{s}");
        }
        assert_eq!(parse_ref("Enter"), None);
        // a name with a colon is a name; only NUMBER:REF is a tab-qualified ref
        for s in ["Done:", "Done: Buy rope", "Region:", "10:30", "name:Save", "a:b"] {
            assert_eq!(is_tab_ref(s), s == "10:30", "{s}");
        }
        for s in ["2:7", "t2:[7]", "3:@e9"] {
            assert!(is_tab_ref(s), "{s}");
        }
        assert_eq!(parse_ref("--all"), None);
    }
    #[test]
    fn wait_args() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (rest, w) = take_wait(&a(&["4", "hello", "--wait", "Saved ok", "--timeout", "60"]), false);
        assert_eq!(rest, a(&["4", "hello"]));
        let w = w.unwrap();
        assert_eq!((w.text.as_str(), w.gone, w.mode, w.ms, w.capped), ("Saved ok", false, "action", 30_000, true));
        let (_, w) = take_wait(&a(&["Done", "7", "--gone"]), true);
        let w = w.unwrap();
        assert_eq!((w.text.as_str(), w.gone, w.mode, w.ms), ("Done 7", true, "after", 5000));
        let (_, w) = take_wait(&a(&["--now", "x"]), true);
        assert_eq!(w.unwrap().mode, "now");
        let (rest, w) = take_wait(&a(&["3"]), false);
        assert!(w.is_none() && rest == a(&["3"]));
        // fix2 (bug 1): unquoted words after --wait all belong to the text.
        let (rest, w) = take_wait(&a(&["100002", "--wait", "Frame", "hello", "Ada", "--timeout", "2"]), false);
        let w = w.unwrap();
        assert_eq!((rest, w.text.as_str(), w.ms), (a(&["100002"]), "Frame hello Ada", 2000));
    }
    #[test]
    fn fast_flag() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut args = a(&["4", "hello", "--fast", "--confirm"]);
        assert!(take_fast(&mut args));
        assert_eq!(args, a(&["4", "hello", "--confirm"]));
        let mut plain = a(&["Save changes", "--confirm"]);
        assert!(!take_fast(&mut plain));
        assert_eq!(plain, a(&["Save changes", "--confirm"]));
    }
    #[test]
    fn upload_mime_types() {
        assert_eq!(upload_mime("mp4"), "video/mp4");
        assert_eq!(upload_mime("mov"), "video/quicktime");
        assert_eq!(upload_mime("webm"), "video/webm");
        assert_eq!(upload_mime("webp"), "image/webp");
        assert_eq!(upload_mime("gif"), "image/gif");
        assert_eq!(upload_mime("png"), "image/png");
        assert_eq!(upload_mime("jpg"), "image/jpeg");
        assert_eq!(upload_mime("unknown"), "application/octet-stream");
    }
}
