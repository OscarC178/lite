//! Tabs, their states and the memory budget (A4), plus the control commands (B2 entry).
//!
//! States:
//!   Awake   - web process running.
//!   Frozen  - web process stopped by cgroup freeze and squeezed with memory.reclaim.
//!             Wakes in tens of ms. At most ONE frozen tab, and only while lite's total
//!             memory is under LITE_FREEZE_MB (450). Only tabs whose web process was
//!             born in their own cgroup (A1 placement) and that have not navigated to
//!             another site since may freeze; after freezing we check the kernel says
//!             "frozen 1" and that the page really stops answering. Otherwise: sleep.
//!   Asleep  - session state saved, web process killed. Wakes by reloading (~1 s).
//!   Crashed - web process died on its own; the tab shows a Reload button.
//!
//! Kept awake whatever the budget: the visible tab, a tab playing audio, a tab with an
//! edited form, a tab an agent is attached to (the agent flag is set by Part B).

use crate::cgroup::Cg;
use crate::control::{Inbox, Msg, Request};
use crate::mem;
use crate::modes::{Block, Mode, Modes};
use gtk4::prelude::*;
use gtk4::{gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use webkit6::prelude::*;
use webkit6::{
    LoadEvent, NetworkSession, PolicyDecisionType, UserContentFilter, UserContentFilterStore, UserContentInjectedFrames,
    UserContentManager, UserScript,
    UserScriptInjectionTime, WebContext, WebProcessTerminationReason, WebView, WebViewSessionState,
};

/// Name of lite's isolated JavaScript world (agent.js lives there).
pub const WORLD: &str = "lite";
/// Round 4: characters of tab records per `tabs` page (the reply cap is 4,000).
const TABS_PAGE_CHARS: usize = 2600;
const AGENT_JS: &str = include_str!("agent.js");
/// 5: tiny edit watcher put into every frame, in lite's isolated world. It tells lite
/// once per document that the user typed something (trusted input or beforeinput).
const FRAME_WATCH_JS: &str = r#"(() => { if (window.__liteFrameWatch) return; window.__liteFrameWatch = true;
  let sent = 0;
  // prod4 (fault 5A): sent at most once a second (not once only), with the frame's
  // origin; lite decides whether a person typed it (see the "edited" message handler).
  const on = (e) => { if (!e.isTrusted || window.__liteAgentTyping || Date.now() - sent < 1000) return; sent = Date.now();
    try { webkit.messageHandlers.lite.postMessage(JSON.stringify({ t: 'edited', f: String(location.href).slice(0, 100),
      e: e.type, i: e.inputType || '', top: window === window.top, o: String(location.origin) })); } catch (_) {} };
  document.addEventListener('input', on, true);
  document.addEventListener('beforeinput', on, true);
})();"#;
/// Build 15: a script, picture or style sheet that did not load, told from any frame (at most
/// 60 a frame), so that `net` can name what the tracker filter refused. In lite's own world.
const LOST_JS: &str = r#"(() => { if (window.__liteLost) return; window.__liteLost = 1;
  addEventListener('error', (e) => { const t = e.target; if (!t || t === window || !t.localName || window.__liteLost > 60) return;
    const u = t.src || t.href; if (typeof u !== 'string' || !/^https?:/.test(u)) return; window.__liteLost++;
    try { webkit.messageHandlers.lite.postMessage(JSON.stringify({ t: 'lost', k: t.localName, u: u.slice(0, 300) })); } catch (_) {} }, true);
})();"#;
/// A pressed link or a sent form that opens a window which may know its opener: a window with a
/// name, or `rel=opener`. (`target=_blank` alone means no opener: the HTML standard.) WebKit's
/// question about the new window does not say which kind it is.
#[cfg(target_os = "linux")]
const OPENER_JS: &str = r#"(() => { const say = (el, over) => {
    const base = document.querySelector('base[target]');
    const t = (over || el.getAttribute('target') || (base && base.getAttribute('target')) || '').toLowerCase();
    const r = (el.getAttribute('rel') || '').toLowerCase().split(/\s+/);
    if (!t || t === '_self' || t === '_top' || t === '_parent' || r.includes('noopener') || r.includes('noreferrer')) return;
    if (t === '_blank' && !r.includes('opener')) return;
    try { webkit.messageHandlers.lite.postMessage(JSON.stringify({ t: 'opener' })); } catch (_) {} };
  addEventListener('click', (e) => { const a = e.composedPath().find((n) => n.localName === 'a' || n.localName === 'area'); if (a) say(a); }, true);
  addEventListener('submit', (e) => { if (e.target && e.target.getAttribute) say(e.target, e.submitter && e.submitter.getAttribute('formtarget')); }, true);
})();"#;
/// Page-world console recorder, injected only with --debug (see spawn_view).
const CONSOLE_SHIM: &str = r#"(() => { const h = window.webkit && webkit.messageHandlers && webkit.messageHandlers.liteconsole;
  if (!h) return;
  for (const k of ['log', 'info', 'warn', 'error', 'debug']) {
    const o = console[k];
    console[k] = function (...a) {
      try { h.postMessage(k + ': ' + a.map((x) => { try { return typeof x === 'string' ? x : JSON.stringify(x); } catch (_) { return String(x); } }).join(' ').slice(0, 300)); } catch (_) {}
      return o.apply(this, a);
    };
  }
})();"#;

pub(crate) fn env_u64(k: &str, d: u64) -> u64 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}

/// On/off setting from the environment: "off"/"0"/"no" turn it off, "on"/"1"/"yes" on,
/// anything else (or unset) gives the default. Read once per call site.
/// LITE_TRACKERS=on|off: tracker blocking for every tab, whatever the menu says. Not set:
/// on in agents' tabs, and in a person's own only when they ticked "Block trackers".
fn trackers_forced() -> Option<bool> {
    static F: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *F.get_or_init(|| (setting("LITE_TRACKERS", true) == setting("LITE_TRACKERS", false)).then(|| setting("LITE_TRACKERS", true)))
}

fn file_allowed() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("LITE_ALLOW_FILE").as_deref() == Ok("on"))
}

/// Loop 1 (red team 5, 6): a path an agent gives to `upload` or `shot` must not lie in a
/// hidden folder or be a hidden file (.ssh, .aws, .config, .env, .bashrc): those hold
/// keys and settings, and page text can ask an agent for them. Links are followed first.
pub fn private_path(p: &std::path::Path) -> bool {
    let real = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    [p, real.as_path()].iter().any(|q| q.components().any(|c| matches!(c, std::path::Component::Normal(n) if n.to_string_lossy().starts_with('.'))))
}

/// prod5 (fault 6): can this (already completed) address be loaded? http(s) needs a
/// host; only http, https, file and about are taken.
pub fn usable_url(u: &str) -> Result<(), String> {
    let p = glib::Uri::parse(u, glib::UriFlags::NONE).map_err(|e| e.message().to_string())?;
    let scheme = p.scheme().to_ascii_lowercase();
    match scheme.as_str() {
        "http" | "https" => {
            let h = p.host().map(|h| h.to_string()).unwrap_or_default();
            if h.is_empty() || h.chars().all(|c| c == ':' || c == '[' || c == ']') {
                return Err("it has no host name".into());
            }
            Ok(())
        }
        "about" => Ok(()),
        // Loop 1 (red team 4): the refusal of file: addresses was in litectl only, and
        // its switch was read from whoever called it, so an agent a page had talked
        // round could set it for one command. lite decides now, from the settings it
        // was started with.
        "file" if file_allowed() => Ok(()),
        "file" => Err("lite does not open file: addresses (start lite with LITE_ALLOW_FILE=on to allow them)".into()),
        other => Err(format!("lite does not open {other}: addresses")),
    }
}

/// prod5 (fault 3): two addresses are the same page (a trailing slash and the
/// fragment ignored).
pub fn same_addr(a: &str, b: &str) -> bool {
    let n = |x: &str| x.split('#').next().unwrap_or("").trim_end_matches('/').to_string();
    n(a) == n(b)
}

/// prod5 (fault 2): is the litectl run named by `client` ("PID-RANDOM") still running?
pub fn client_alive(client: &str) -> bool {
    client.split('-').next().and_then(|p| p.parse::<u32>().ok())
        .map(|p| crate::plat::alive(p as i64)).unwrap_or(false)
}

/// prod5 (fault 2): tab `t` is held by a running litectl other than `me`.
pub fn held_by_other(t: &Tab, me: Option<&str>) -> bool {
    match (&t.in_use_by, me) {
        (Some(o), Some(m)) if o == m => false,
        (Some(o), _) => client_alive(o),
        _ => false,
    }
}

/// prod5 (fault 2): tab `t` is in use by a running litectl (kept awake while hidden).
pub fn in_use(t: &Tab) -> bool {
    // prod6: a session's current tab is in use while that session is active.
    (t.session_keep) || (t.in_use_by.as_deref().map(client_alive).unwrap_or(false))
}

pub fn setting(k: &str, default: bool) -> bool {
    match crate::control::sw(k).as_deref() {
        Ok("off") | Ok("0") | Ok("no") => false,
        Ok("on") | Ok("1") | Ok("yes") => true,
        _ => default,
    }
}

/// prod4: every prod4 change (LITE_PROD4=off gives prod3 behaviour). Each change also
/// has its own switch, read with `prod4(NAME)`.
pub fn prod4_on() -> bool {
    setting("LITE_PROD4", true)
}

/// prod4: one prod4 change, on unless LITE_PROD4=off or its own setting is off.
/// prod8 (tester 5's findings): LITE_PROD8=off turns every prod8 change in lite off;
/// LITE_<NAME>=off one of them (see DEVELOPING.md, "prod8").
/// prod9 (tester 6): LITE_PROD9=off turns every prod9 change off; each has its own switch.
pub fn prod9(k: &str) -> bool {
    let off = |k: &str| matches!(crate::control::sw(k).as_deref(), Ok("off") | Ok("0") | Ok("no"));
    !off("LITE_PROD9") && !off(k)
}

pub fn prod4(k: &str) -> bool {
    prod4_on() && setting(k, true)
}

/// prod1 (problem 1): how long a tab switch waits for the page to draw before it is
/// answered anyway. LITE_FRAME_WAIT_MS=0 (or LITE_PROD1=off) waits for ever, as in fix10.
fn frame_wait_ms() -> u64 {
    
    std::env::var("LITE_FRAME_WAIT_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000)
}

/// The short note replies carry while no frames reach the window.
pub const NO_FRAMES_NOTE: &str = "screen is off (no frames reach the window); frames not checked";

/// Round-2 settings, read once at start. Each can be turned off to compare with round 1.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// 1: never kill a tab's process before WebKit has connected to it.
    pub safe_close: bool,
    /// 2: a page that answered a POST is never slept and never sent again unasked.
    pub post_guard: bool,
    /// 3: pages may open new tabs only for web addresses (file: only from file: pages).
    pub popup_guard: bool,
    /// 5: watch trusted edits in every frame (not just the top one, not faked events).
    pub frame_watch: bool,
    /// Round 3 (ledger #72, #75): the "edited" and "form-answer" marks only keep a tab
    /// awake if a person or an agent has acted on it, or it was not opened by a plain
    /// address. LITE_MARK_RULE=off honours every mark (round 2).
    pub mark_rule: bool,
    /// Round 3: sleeping a tab also kills every process left in its cgroup (round 2).
    pub kill_leftovers: bool,
    /// Round 4 (ledger #101, #103): before leftover processes are killed, check that no
    /// other awake tab is using one of them; a used one is moved to that tab's cgroup
    /// instead. LITE_LEFTOVER_CHECK=off kills them all at once (round 3).
    pub leftover_check: bool,
    /// Round 4 (#104): `tabs` answers in pages of whole records with a `more:` hint, the
    /// shown tab first on every page. LITE_TABS_PAGES=off sends one list (round 3).
    pub tabs_pages: bool,
    /// Round 4 (#100): the window and `mem` show lite's figure and the container's side
    /// by side, labelled. LITE_MEM_BOTH=off shows lite's figure alone (round 3).
    pub mem_both: bool,
    /// Round 4 (#100): the budget uses the higher of the two figures.
    /// LITE_MEM_BUDGET=lite uses lite's own figure only (round 3).
    pub budget_higher: bool,
    /// Round 3: opening a tab in front freezes the shown tab first.
    pub freeze_first: bool,
    /// 4: shown and budgeted memory includes shared graphics memory no process maps
    /// (default since round 3; LITE_MEM=pss leaves it out).
    pub mem_full: bool,
    /// Round 5 (#113): before freezing a tab, ask every other awake tab to answer a tiny
    /// script; freeze; ask again 150 ms later (LITE_FREEZE_PING_MS). A tab that answered before but not after
    /// is served by a process in the frozen group: thaw at once, mark the tab
    /// "do not freeze" and never kill its group. LITE_FREEZE_PING=off: round 4.
    pub freeze_ping: bool,
    /// Round 5 (#114): `tabs` gives one short record per tab (id, state, title cut to
    /// 32 characters, host) so a normal session fits one page; `tabs --long` gives the
    /// full records. An unknown `--from` is an error. LITE_TABS_SHORT=off: round 4.
    pub tabs_short: bool,
    /// Round 5 (#115, #116): one memory figure, shown and budgeted: the container's
    /// (cgroup memory.current plus swap times the zram ratio), which counts shared
    /// pages once. lite's own per-process figure stays in `mem` as detail
    /// (`pss_mb`). LITE_MEM_ONE=off: round 4 (both figures, budget on the higher).
    pub mem_one: bool,
    /// Round 5 (#130): a snapshot of a different document than the last one says
    /// `refs: renumbered ...`. LITE_REFS_NOTE=off: round 4.
    pub refs_note: bool,
    /// Round 6 (#132): a tab that missed a ping is blamed on the freeze (or on leftovers)
    /// only if it answers twice running once they are thawed; the do-not-freeze mark
    /// ends at the tab's next page load. LITE_FREEZE_RECHECK=off: round 5.
    pub freeze_recheck: bool,
    /// Round 7 (#155): refs belong to the tab they were last given for; click, fill and
    /// press refuse on another shown tab. LITE_REF_TAB=off: round 6.
    pub ref_tab: bool,
    /// Round 7 (#160): clearing leftovers ends only WebKit processes; anything else in
    /// the tab's cgroup (a process still being started) is moved to main/.
    /// LITE_LEFTOVER_WEB=off: round 6 (everything in the cgroup is ended).
    pub leftover_web: bool,
    /// Round 7 (#160): while another tab is starting, clearing a tab's leftovers keeps
    /// web processes that were not placed for that tab (moved to main/): WebKit can
    /// start the next tab's process inside the cgroup being cleared.
    /// LITE_START_GUARD=off: round 6.
    pub start_guard: bool,
}

impl Settings {
    pub fn from_env() -> Settings {
        Settings {
            safe_close: setting("LITE_SAFE_CLOSE", true),
            mark_rule: true,
            kill_leftovers: true,
            leftover_check: true,
            tabs_pages: true,
            mem_both: true,
            budget_higher: std::env::var("LITE_MEM_BUDGET").as_deref() != Ok("lite"),
            freeze_first: setting("LITE_FREEZE_FIRST", false),
            post_guard: setting("LITE_POST_GUARD", true),
            popup_guard: setting("LITE_POPUP_GUARD", true),
            frame_watch: setting("LITE_FRAME_WATCH", true),
            // Round 3: on by default (shared graphics memory counts); LITE_MEM=pss opts out.
            mem_full: std::env::var("LITE_MEM").as_deref() != Ok("pss"),
            freeze_ping: true,
            tabs_short: true,
            mem_one: true,
            refs_note: true,
            freeze_recheck: true,
            ref_tab: true,
            leftover_web: true,
            start_guard: true,
        }
    }
}

/// Round 5 (#113): how long after freezing a tab the other tabs are asked again.
/// LITE_FREEZE_PING_MS, default 150 (the task's first figure was 300; 300 left a
/// stopped tab close to 500 ms in one run).
fn freeze_ping_ms() -> u64 {
    env_u64("LITE_FREEZE_PING_MS", 150)
}

/// Round 5: on/off settings passed to agent.js as window.__liteOpts.
pub fn agent_opts() -> serde_json::Value {
    serde_json::json!({
        // Round 8: snapshot adds a `video:` line for the largest shown video.
        "video": true,
        // Round 9 (ledger 201): "not defined" errors list similar names from inline scripts.
        "similar": true,
        // Round 8: `click NAME` (one exact shown match).
        "nameclick": true,
        // r9u fix5: `click NAME` ignores case, spacing and symbols, then takes a name
        // that starts with the asked words, when no control has the exact name.
        "nameloose": true,
        // r9u fix5: `look` leaves hidden text out of whole-page answers (one line per run).
        "lookhidden": true,
        // r9u fix6: menu openers and data-* links count as controls, click retargets and
        // hidden-ref hints, re-ordered rows and changed frames count as changes, section
        // refs, block spans read apart, whole find items (one switch: LITE_FIX6=off).
        "fix6": true,
        // r9u fix7: read --from past the end gives the last part; console hint wording.
        "fix7": true,
        // r9u fix8: find without repeated entries, a compact whole article.
        "fix8": true,
        // r9u fix9: long checkbox/radio labels kept whole (160), closed menus list their
        // items, find snippets do not end at a decimal point (one switch: LITE_FIX9=off).
        "fix9": true,
        // r9u fix10: a null getElementById error names the page's field ids; cut pages
        // list left-out headings; form steps' hidden fields listed; whole-number --for;
        // a short match item gets its next sentence (one switch: LITE_FIX10=off).
        "fix10": true,
        // prod6: ambiguous select matches refused, heading qualifiers (LITE_PROD6=off).
        "prod6": true,
        // prod3: safer click-by-name rules, click replies that name the control, text
        // moved off screen counted as hidden (LITE_PROD3=off: as prod2).
        "prod3": true,
        // prod4: accent folding, shown-text names, renamed refs, ref/name clashes (agent.js).
        "prod4": prod4("LITE_PROD4_NAMES"),
        // prod5 (fault 7b): a control whose visible text is exactly the asked name, with
        // no other candidate, is clicked even if its hidden name differs (agent.js).
        "prod5_shown": true,
        // Idea 2: find, outline, read --section/--article and "You have read" lines.
        "read_jobs": true,
        // Round 6 (#148): read --article says what it left out.
        "article_warn": true,
        // Round 7 (#161): action replies say how far the page scrolled.
        "scroll_note": true,
        // Idea 1: event-name prefix shared with track.js, or false when it is off.
        "track": (serde_json::Value::from(track_prefix())),
    })
}

/// Random event-name prefix for track.js, new every start.
pub fn track_prefix() -> &'static str {
    static P: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        use std::io::Read;
        let mut b = [0u8; 8];
        let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
        let a = b"abcdefghijklmnopqrstuvwxyz";
        format!("__l{}", b.iter().map(|x| a[(*x as usize) % 26] as char).collect::<String>())
    })
}

const TRACK_JS: &str = include_str!("track.js");

/// Does this load send something: a form (its fields may be in the address), or a POST?
fn sends(d: &webkit6::NavigationPolicyDecision) -> bool {
    let Some(n) = d.navigation_action() else { return false };
    matches!(n.navigation_type(), webkit6::NavigationType::FormSubmitted | webkit6::NavigationType::FormResubmitted)
        || n.request().and_then(|r| r.http_method()).map(|m| !m.eq_ignore_ascii_case("GET") && !m.eq_ignore_ascii_case("HEAD")).unwrap_or(false)
}

/// Are a person's pop-ups real ones, tied to the page that opened them? (LITE_POPUP_OPENER.
/// Not on the Mac yet: there every new window is a plain tab.)
fn popup_opener() -> bool {
    cfg!(target_os = "linux") && setting("LITE_POPUP_OPENER", true)
}

/// May a page at `opener` open `target` in a new tab? Web pages may open only http,
/// https and about:blank; a file: page may also open file:. Everything else (data:,
/// javascript:, blob:, other file: tricks) is refused. Scheme case does not matter.
pub fn popup_allowed(opener: &str, target: &str) -> bool {
    let scheme = |u: &str| u.trim().split(':').next().unwrap_or("").to_ascii_lowercase();
    let t = scheme(target);
    // An empty address is window.open() with no URL: a blank page the opener fills in.
    if target.trim().is_empty() || target.trim().eq_ignore_ascii_case("about:blank") || t == "http" || t == "https" {
        return true;
    }
    t == "file" && scheme(opener) == "file"
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Awake,
    Frozen,
    Asleep,
    Crashed,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Awake => "awake",
            State::Frozen => "frozen",
            State::Asleep => "asleep",
            State::Crashed => "crashed",
        }
    }
}

/// What a freshly made web view should load once it has been placed.
enum Load {
    Uri(String),
    Restore(WebViewSessionState),
}

pub struct Tab {
    pub id: u32,
    pub state: State,
    pub view: Option<WebView>,
    /// Stack page: holds the web view (or the asleep label) plus the crash overlay.
    pub page: gtk4::Overlay,
    pub crash_box: gtk4::Box,
    pub button: gtk4::Box,
    pub label: gtk4::Label,
    pub session: Option<WebViewSessionState>,
    pub title: String,
    pub uri: String,
    pub edited: bool,
    /// prod3 (fault D2): an agent filled a field here (litectl fill). Unlike `edited`
    /// (the owner's typing) it does not stop `look` loading the next page in this tab,
    /// and the budget may sleep the tab once hidden (at most LITE_AGENT_AWAKE such tabs
    /// stay awake). Cleared on the next page like `edited`.
    pub agent_edit: bool,
    /// prod3 (fault A): put to sleep by the memory-pressure rule; `tabs` says so.
    pub slept_for_memory: bool,
    /// prod4 (fault 1a): this tab was woken from sleep by a switch and its page has not
    /// finished loading yet. Holds the session it slept with, so that a wake a later
    /// switch made unwanted can go back to sleep exactly as it was.
    pub waking: Option<Option<WebViewSessionState>>,
    /// prod4 (fault 1a): a later switch superseded this wake while WebKit was still
    /// starting its process; it is put back to sleep as soon as WebKit connects.
    pub unwanted: bool,
    /// prod4 (fault 1a): woken by a switch and not acted on since (no agent command,
    /// no person's input). Under memory pressure such hidden tabs sleep at once.
    pub switch_woken: bool,
    /// prod4 (fault 1e): the tab's web process ended on its own; the next action reply
    /// says so once (`note: tab N crashed ...`).
    pub crash_note: Option<String>,
    /// Build 15: tracker blocking is off in this tab while it is on this site.
    pub unblocked: Option<String>,
    /// Build 15: when this tab was last loaded again by itself after running out of
    /// memory, and at which address.
    pub mem_reload: Option<(Instant, String)>,
    /// Build 15: that reload is about to start.
    pub reloading: bool,
    /// Build 15: why the tab stays crashed, for `tabs`.
    pub crash_why: Option<String>,
    /// prod4 (fault 2): when lite last restarted this tab's stuck page (`stall_recover`).
    pub recovered_at: Option<Instant>,
    /// prod4 (fault 2): the watchdog's question to this view still unanswered, since when.
    pub ping_since: Option<(Instant, WebView)>,
    /// prod4 (fault 5J): an agent's `go` (look, steps open) asked for this address and
    /// no page has arrived (committed) since; reads must not give the old page.
    pub go_wait: Option<(Instant, String)>,
    /// prod4 (fault 5A): when a person's key, button press, touch or drop last reached
    /// this tab's web view (GTK events; agent actions are page events and never set it).
    pub person_input: Option<Instant>,
    /// prod4 (fault 5A): the log already says page-made input was ignored here.
    pub untyped_noted: bool,
    /// prod4 (session): reopened from the last session showing a form result: not
    /// loaded until the person asks (`reload N`).
    pub held_post: bool,
    /// prod4 (session): reopened asleep from the last session and not woken yet.
    pub from_session: bool,
    /// prod8 (tester 5 item 6): opened by a litectl command of the default session (no
    /// LITE_SESSION), not by a person; such tabs are capped (LITE_DEFAULT_TABS).
    pub by_ctl: bool,
    /// prod8 (tester 5 item 7, LITE_RELOAD_NOTE): the page's nav_gen when an action's
    /// reply was sent, and what it did; a later read that finds another page says so.
    pub act_gen: Option<(u64, String, Instant)>,
    /// prod4: the last failed main-frame load (when, error), for `mode`'s reply.
    pub last_fail: Option<(Instant, String)>,
    /// prod5 (fault 2): the litectl run ("PID-RANDOM") whose `look`/`steps`/`form` last
    /// loaded or pinned this tab. While that process lives, another client's `look`
    /// opens its own tab instead of loading over this one, and the tab stays awake.
    pub in_use_by: Option<String>,
    /// prod5 (faults 3, 6): the address an agent asked for failed to load: (address,
    /// reason). Reads reply with an error naming both until a new page is shown.
    pub go_fail: Option<(String, String)>,
    /// prod5: the next commit at go_fail's address is WebKit's error page, not a new page.
    pub err_page_next: bool,
    /// prod5: the address an agent's `go` last asked for in this tab (kept after commit).
    pub last_go: Option<String>,
    /// prod5 (fault 6): the address of the last document that really arrived (set when a
    /// load commits), so a stopped or failed load is never recorded in history under
    /// the old page's title.
    pub committed_uri: String,
    /// prod5 (fault 6): a crash was already noted for this page; a second "process
    /// ended" event for the same page (lite's leftover clean-up, WebKit's own report)
    /// does not note it again. Cleared when a new page arrives.
    pub crash_said: bool,
    /// Focus Home's main `#q` search box once when this new tab finishes loading.
    pub focus_home_search: bool,
    pub playing: bool,
    /// prod6 (sessions): the agent session that opened this tab (LITE_SESSION). Only
    /// that session may act on it (others are refused unless `--any-session`). None: a
    /// person's tab or the default session's.
    pub owner: Option<String>,
    /// Agent mode (lean.rs): how this tab loads its pages.
    pub way: crate::lean::Way,
    /// signed.rs: this tab's view is on the signed-in store; and it is a person's sign-in
    /// window (no command may read or use it).
    pub signed: bool,
    /// A load or a form stopped because it went to a block-listed address: said in the next
    /// reply, and why the page asked for did not come.
    pub listed_said: Option<String>,
    pub listed_hold: Option<String>,
    /// The site it is for.
    pub signin: Option<String>,
    /// prod6: this tab is a session's current tab and that session is active: kept awake
    /// while hidden (like a pinned run's tab), not frozen, slept only at the hard figure.
    pub session_keep: bool,
    /// The tab whose page opened this one (a pop-up or a link to a new tab).
    pub opener: Option<u32>,
    /// A real pop-up (LITE_POPUP_OPENER): its page and its opener's know each other.
    pub popup: bool,
    /// A pop-up opened from the split pane: WebKit made its view in the split pane's own
    /// web process (related-view), so that process must never be ended for this tab.
    pub shares_split_process: bool,
    /// The tabs tied together by real pop-ups (the first opener's number). They share one web
    /// process, so none of them sleeps, freezes or has its process ended while another lives.
    pub group: Option<u32>,
    /// The page just asked, by a link or form, for a window that knows its opener.
    pub opener_asked: Option<Instant>,
    /// prod6: who besides its owner navigated this tab since the owner's last command
    /// ("a person", "session X"); said once in the owner's next reply.
    pub foreign_nav: Option<String>,
    /// prod6: when the owner session last sent a command for this tab (idle closing and
    /// the per-session cap pick the oldest first).
    pub owner_used: Instant,
    /// prod6 (priority 1): a wake asked for and still waiting for the switch to settle
    /// (LITE_WAKE_SETTLE_MS); no web process exists for it yet.
    pub wake_due: Option<Instant>,
    /// prod6: a sleep was refused by the end gate and is asked again shortly.
    pub sleep_deferred: bool,
    /// prod6: the deferral was logged (once until the tab sleeps).
    pub defer_noted: bool,
    /// prod9 (LITE_SLEEP_REPICK_S): when the pressure rule last picked this tab. A tab it
    /// picked that did not go to sleep (its sleep waits, or was dropped because a command
    /// used it) is not picked again for that long.
    pub pressure_picked: Option<Instant>,
    /// prod6: page scripts were on when the shown document committed.
    pub scripts_at_commit: bool,
    /// PART B: set while an agent is attached (litectl tab/snapshot). Keeps it awake.
    pub agent: bool,
    /// Web process confirmed born in this tab's cgroup and still serving it.
    pub confirmed: bool,
    pub web_pids: Vec<i32>,
    /// Round 5 (#113): freezing this tab stopped another tab once. Never frozen again,
    /// and its cgroup is never killed (it holds another tab's process).
    pub no_freeze: bool,
    /// Round 5: a checked freeze is waiting for the other tabs to answer.
    pub freeze_pending: bool,
    /// Round 6 (idea 2): the page dialog waiting for an answer (see dialog.rs).
    pub dialog: Option<crate::dialog::Open>,
    /// Round 5, idea 1: document id on which the last action's smart wait ended
    /// settled; a snapshot or read on that same document then needs 50 ms of quiet.
    pub smart_doc: Option<String>,
    /// Round 5: requests started and finished (resource-load-started), for `tabs --long`.
    pub res: [u64; 2],
    /// Site at placement time; a commit to another site means WebKit swapped the
    /// process (A1 spike: the new one is a prewarmed process in main/), so no freeze.
    pub place_site: String,
    /// Dead-page sweep: a main-frame load has started and not yet arrived.
    pub nav_open: bool,
    /// Dead-page sweep: when this tab last asked to navigate (any frame).
    pub nav_at: Option<Instant>,
    /// When this tab was last frozen.
    pub frozen_at: Option<Instant>,
    /// The site has a background worker that may run in this tab's process (being asked).
    pub worker_asked: bool,
    /// WebKit started no process for this page once already; not tried a third time.
    pub start_retry: bool,
    pub hidden_since: Option<Instant>,
    pub last_visible: Instant,
    /// Set while we kill the process on purpose, so it does not count as a crash.
    pub killing: bool,
    pub freeze_gen: u64,
    pub last_switch: Option<(String, u64)>,
    pub counts: [u32; 3], // times frozen, slept, crashed
    /// Part B: agent.js document id of the agent's last snapshot (refs belong to it).
    pub snap_doc: Option<String>,
    /// Part B: page errors (and console.* with --debug), newest last, at most 100.
    pub console: VecDeque<String>,
    /// Round 7 (tests): hosts this tab requested since its last page start (at most 500).
    pub hosts: std::collections::BTreeSet<String>,
    /// Part B: HTTP status and URL of the last main-frame document response.
    pub doc_status: String,
    pending: Option<Load>,
    /// 1: WebKit has connected to this view's web process (a load event or a script
    /// answer came back). Killing the process before that aborts the whole browser.
    pub connected: bool,
    /// prod4 (fault 1a): when WebKit connected to this view's process. A process only
    /// just connected is still opening its other links to WebKit; ending it then once
    /// aborted the whole browser ("failed to receive credentials"), so unused wakes are
    /// put back to sleep only after a short grace (LITE_WAKE_GRACE_MS, default 600).
    pub connected_at: Option<Instant>,
    /// 2: the page now shown answered a POST (a sent form). Never slept, never re-sent.
    pub post: bool,
    /// 2: HTTP method of the last main-frame response's request, until the next commit.
    resp_method: String,
    /// 2: the next re-send of a form is allowed (litectl reload --confirm, "Send again").
    pub confirm_post: bool,
    /// 2: address of the form answer we refused to send again (for "Send again").
    pub post_blocked: Option<String>,
    /// 2: overlay that says a form was not sent again.
    pub note_box: gtk4::Box,
    /// 4/7: counts main-frame commits; a wait in progress knows the page changed.
    pub nav_gen: u64,
    /// Round 3: opened by a plain address (open, address bar, new tab), not by a page.
    pub plain_open: bool,
    /// Round 3: a key, pointer, touch, paste, drop or input-method event reached the
    /// page, or an agent clicked, filled, pressed or ran eval in it, since it opened.
    pub touched: bool,
    /// Round 3: script mode applied to this tab's view now, and the Light filter
    /// version in it (None when no filter is in).
    pub mode: Mode,
    filter_id: Option<String>,
    /// Round 3: nav_gen of the last reload made because the mode did not match.
    mode_fix_gen: u64,
    /// prod6 (LITE_MODE_RACE): the scripts setting was changed after this navigation
    /// had started (at its Started event or its response). WebKit may already have made
    /// the next page's process with the old setting, so the page can be parsed without
    /// its scripts (no <script>, no onclick) although the setting now says on. Checked
    /// and cleared at commit.
    late_flip: bool,
    /// prod6: (site, mode) an agent session's tab took when it came to the site (sessions.rs mode_for).
    pub mode_snap: Option<(String, Mode)>,
}

impl Tab {
    /// Round 3: do this tab's "edited" / "form-answer" marks count? Not when the tab was
    /// opened by plain address and nobody has acted on it (a page that sends a form or
    /// types into itself on its own, e.g. a bot check). When unsure, they count.
    pub fn marks_count(&self, rule: bool) -> bool {
        !rule || !self.plain_open || self.touched
    }
}

/// One placement in progress: UI process sits in `dir` until a new web process shows up.
struct Placing {
    id: u32,
    dir: PathBuf,
    before: Vec<i32>,
    started: Instant,
}

/// A tab switch being timed (T2), answered when the page draws its next frame.
struct Switch {
    id: u32,
    from: State,
    start: Instant,
    reply: Option<Sender<serde_json::Value>>,
}

pub struct App {
    pub me: Weak<App>,
    pub win: gtk4::Window,
    pub stack: gtk4::Stack,
    pub strip: gtk4::Box,
    pub addr: gtk4::Entry,
    pub mem_label: gtk4::Label,
    pub back: gtk4::Button,
    pub fwd: gtk4::Button,
    pub ctx: WebContext,
    pub ses: NetworkSession,
    pub settings: webkit6::Settings,
    pub cg: Option<Cg>,
    pub debug: bool,
    pub tabs: RefCell<Vec<Tab>>,
    pub current: Cell<Option<u32>>,
    /// Round 7 (#155): the tab whose refs the agent was last given.
    pub refs_tab: Cell<Option<u32>>,
    /// prod6: the tab each session (None: the default session) last got refs from.
    pub refs_by: RefCell<HashMap<Option<String>, u32>>,
    /// prod6: the default session's (no LITE_SESSION) last own tab (sessions.rs).
    pub default_last: Cell<Option<u32>>,
    /// prod6 finishing: when the last tab switch (`show`) happened, so a lone switch wakes
    /// its tab at once and only quick runs of switches wait for the settle time.
    pub last_show: Cell<Option<Instant>>,
    /// prod7: does the compositor send the window frames? (answer, when found out).
    pub frames: Cell<Option<(bool, Instant)>>,
    /// prod7: callers waiting for the running frames probe.
    frames_waiters: RefCell<Vec<Box<dyn FnOnce(&App, bool)>>>,
    /// prod7: a re-probe is scheduled (while frames are off, every 2 s).
    frames_reprobe: Cell<bool>,
    /// prod6 finishing: the tab the default session's (no LITE_SESSION) last command
    /// acted on or opened. Its `mode` acts there, not on whatever the window shows now.
    pub default_cmd_tab: Cell<Option<u32>>,
    /// Round 7: web pids placed for a tab being closed (it is already out of the list).
    closing_own: RefCell<Option<Vec<i32>>>,
    next_id: Cell<u32>,
    placing: RefCell<Option<Placing>>,
    queue: RefCell<VecDeque<u32>>,
    switch: RefCell<Option<Switch>>,
    pub latest_mem: RefCell<serde_json::Value>,
    /// Round 8: when lite last handled a command (idle reclaim waits for quiet).
    pub last_cmd: Cell<Instant>,
    /// Round 8: main/ was reclaimed since the last command or load.
    pub idle_done: Cell<bool>,
    pub total_mb: Cell<u64>,
    pub inbox: RefCell<Option<Inbox>>,
    /// prod3 (fault B2): tabs reopened asleep from the last session, and the note `tabs` gives.
    pub restored: RefCell<Option<(usize, String)>>,
    /// prod4 (fault 1b): when the fast pressure check last ran the budget.
    pub last_pressure: Cell<Instant>,
    /// prod4 (fault 1e): how many of the unit's oom_kill count (memory.events) are accounted
    /// for: one for each tab the kernel ended, and those that were no tab's page.
    pub oom_seen: Cell<u64>,
    pub freeze_mb: u64,
    pub grace: Duration,
    pub log: RefCell<Vec<String>>,
    pub set: Settings,
    /// 1: tabs closed while their process was still starting; killed once connected.
    closing: RefCell<Vec<Tab>>,
    /// 1: quit asked for; waiting for starting processes to connect first.
    quitting: Cell<bool>,
    /// 3: tabs opened by pages: (opener tab, new tab). Action replies report new ones.
    pub opened: RefCell<Vec<(u32, u32)>>,
    /// 7: things to run when a tab's main frame commits or finishes loading.
    pub load_hooks: RefCell<Vec<(u32, Box<dyn FnOnce(&App)>)>>,
    /// Round 3: script mode per site, the compiled Light filter (version, filter) and
    /// WebKit's store for it.
    pub modes: RefCell<Modes>,
    /// Agent mode: the owner and the `--pictures` wish of the tab about to be made (known
    /// before its view is, so its first load is right).
    pub next_owner: RefCell<Option<String>>,
    pub next_pictures: Cell<bool>,
    pub next_signin: RefCell<Option<String>>,
    /// signed.rs: the sites of the signed-in store as this lite last saw them.
    pub signed_known: RefCell<Vec<String>>,
    /// The fast path's own connection (fetch.rs): no cookies, no cache.
    #[cfg(target_os = "linux")]
    pub soup: RefCell<Option<webkit6::soup::Session>>,
    #[cfg(target_os = "linux")]
    pub fetched: RefCell<Vec<String>>,
    pub signed_ses: RefCell<Option<NetworkSession>>,
    pub site_notes: RefCell<crate::lean::Notes>,
    /// The filter for lean tabs (fonts, video, sound).
    lean_filter: RefCell<Option<(String, UserContentFilter)>>,
    /// The block list as filters (signed.rs): the list's key, for signed-in tabs, for others.
    pub listed: RefCell<Option<(String, UserContentFilter, UserContentFilter)>>,
    pub listed_key: RefCell<String>,
    pub listed_bad: Cell<bool>,
    /// Agents' commands held until those are built.
    pub listed_wait: RefCell<Vec<Request>>,
    light: RefCell<Option<(String, UserContentFilter)>>,
    light_building: Cell<bool>,
    light_again: Cell<bool>,
    /// Tabs switched to Light before the filter was built: reloaded once it is.
    light_waiters: RefCell<Vec<u32>>,
    filter_store: UserContentFilterStore,
    /// Round 7 (LITE_TRACKERS=on): the tracker filter for every mode, once built.
    trackers: RefCell<Option<(String, UserContentFilter)>>,
    /// The same list for frames only (`Block::Frames`).
    tracker_frames: RefCell<Option<(String, UserContentFilter)>>,
    trackers_building: Cell<bool>,
    trackers_failed: Cell<bool>,
    /// Page JavaScript allowed at all (LITE_JS=off turns it off everywhere, tests).
    js_on: bool,
    /// The window's mode switch, and a flag set while lite itself moves it.
    pub mode_switch: gtk4::DropDown,
    pub mode_sync: Cell<bool>,
    /// Round 4: number for the next leftover-check cgroup.
    probe_seq: Cell<u32>,
    /// Round 9: the quiet leftover recheck ran since the last command.
    quiet_done: Cell<bool>,
    /// Dead-page sweep: one is waiting or running.
    sweep_on: Cell<bool>,
    sweep_fresh: Cell<bool>,
    /// Dead-page sweep: process -> (tab, its nav_gen) found to be using it.
    sweep_used: RefCell<std::collections::HashMap<i32, (u32, u64)>>,
    /// prod6 (sessions): each agent session's state (current tab, last command, modes).
    pub sessions: RefCell<std::collections::HashMap<String, crate::sessions::Sess>>,
}

/// Rough "site" of a URL: host without "www.", last two labels (three for
/// co.uk-style names). Used only to notice cross-site navigation.
pub fn site(uri: &str) -> String {
    // prod4 (fault 4, LITE_PROD4_SITE): an IP address (v4 or v6) or localhost is a site of
    // its own, the whole address: before, 127.0.0.1 and 127.1.0.1 (and 192.168.0.1 and
    // 10.0.0.1) were all "0.1" and shared a site mode. The port is not part of the site
    // (as for cookies), so a page's own script hosts (which come without a port) still
    // count as its own. Old entries saved under the wrong key are left as they are and
    // no longer match anything.
    if prod4("LITE_PROD4_SITE") {
        if let Some(h) = ip_or_local_host(uri) {
            return h;
        }
    }
    let rest = uri.split("://").nth(1).unwrap_or("");
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or("").to_lowercase();
    let parts: Vec<&str> = host.split('.').collect();
    let n = parts.len();
    if n <= 2 {
        return host;
    }
    let two = parts[n - 2];
    let keep = if two.len() <= 3 && ["co", "org", "ac", "gov", "com", "net", "ltd", "me", "nhs"].contains(&two) { 3 } else { 2 };
    parts[n.saturating_sub(keep)..].join(".")
}

/// prod4 (fault 5Q): an agent's `open`/`go` of words (lite searches the web for them) or
/// of a search engine's results address is recorded as a search, like one typed in the
/// address bar.
fn record_agent_search(typed: &str) {
    if !prod4("LITE_PROD4_SEARCHES") || typed.trim().is_empty() {
        return;
    }
    let w = crate::ui::search_words(typed).or_else(|| crate::history::search_words_of(&crate::ui::to_url(typed)));
    if let Some(w) = w {
        crate::history::search(&w);
    }
}

/// prod4 (fault 5A): scheme://host[:port] of an address, as a page's location.origin.
pub fn origin_of(uri: &str) -> String {
    glib::Uri::parse(uri, glib::UriFlags::NONE)
        .ok()
        .and_then(|u| {
            let host = u.host()?.to_string();
            let host = if host.contains(':') { format!("[{host}]") } else { host };
            Some(match u.port() {
                p if p > 0 => format!("{}://{host}:{p}", u.scheme()),
                _ => format!("{}://{host}", u.scheme()),
            })
        })
        .unwrap_or_default()
}

/// prod4 (fault 4): the host of `uri` if it is an IPv4 or IPv6 address or localhost
/// (`localhost`, `*.localhost`), lower case, IPv6 without brackets; else None.
pub fn ip_or_local_host(uri: &str) -> Option<String> {
    let rest = uri.split("://").nth(1).unwrap_or(uri);
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let auth = auth.rsplit('@').next().unwrap_or(auth);
    let host = if let Some(b) = auth.strip_prefix('[') {
        b.split(']').next().unwrap_or("").to_string()
    } else if auth.matches(':').count() > 1 {
        auth.to_string() // a bare IPv6 address (hosts from requests come without brackets)
    } else {
        auth.split(':').next().unwrap_or("").to_string()
    };
    let host = host.to_lowercase().trim_end_matches('.').to_string();
    if host.parse::<std::net::Ipv4Addr>().is_ok() || host.parse::<std::net::Ipv6Addr>().is_ok() || host == "localhost" || host.ends_with(".localhost") {
        Some(host)
    } else {
        None
    }
}

impl App {
    pub fn new(ui: crate::ui::Ui, ctx: WebContext, ses: NetworkSession, settings: webkit6::Settings, cg: Option<Cg>, debug: bool, profile: Option<PathBuf>) -> Rc<App> {
        // prod1 (history): read history.json from the profile (nothing when off).
        crate::history::init(profile.as_deref());
        // Compiled filters live in the profile (or the runtime folder for --ephemeral).
        let store_dir = profile.clone().unwrap_or_else(crate::control::socket_dir).join("filters");
        let _ = std::fs::create_dir_all(&store_dir);
        let js_on = settings.enables_javascript_markup();
        Rc::new_cyclic(|me| App {
            me: me.clone(),
            win: ui.win,
            stack: ui.stack,
            strip: ui.strip,
            addr: ui.addr,
            mem_label: ui.mem_label,
            back: ui.back,
            fwd: ui.fwd,
            ctx,
            ses,
            settings,
            cg,
            debug,
            tabs: RefCell::new(vec![]),
            current: Cell::new(None),
            refs_tab: Cell::new(None),
            refs_by: RefCell::new(HashMap::new()),
            default_last: Cell::new(None),
            last_show: Cell::new(None),
            frames: Cell::new(None),
            frames_waiters: RefCell::new(Vec::new()),
            frames_reprobe: Cell::new(false),
            default_cmd_tab: Cell::new(None),
            closing_own: RefCell::new(None),
            next_id: Cell::new(1),
            placing: RefCell::new(None),
            queue: RefCell::new(VecDeque::new()),
            switch: RefCell::new(None),
            latest_mem: RefCell::new(serde_json::json!({})),
            last_cmd: Cell::new(Instant::now()),
            idle_done: Cell::new(false),
            total_mb: Cell::new(0),
            inbox: RefCell::new(None),
            restored: RefCell::new(None),
            last_pressure: Cell::new(Instant::now()),
            oom_seen: Cell::new(0),
            // Round 3: the default figure now adds unmapped shared memory, so the freeze
            // ceiling is set higher for it; with LITE_MEM=pss it stays at 450.
            freeze_mb: env_u64("LITE_FREEZE_MB", if std::env::var("LITE_MEM").as_deref() == Ok("pss") { 450 } else { 650 }),
            grace: Duration::from_millis(env_u64("LITE_GRACE_MS", 1500)),
            log: RefCell::new(vec![]),
            set: Settings::from_env(),
            closing: RefCell::new(vec![]),
            quitting: Cell::new(false),
            opened: RefCell::new(vec![]),
            load_hooks: RefCell::new(vec![]),
            modes: RefCell::new(Modes::load(profile.as_deref())),
            next_owner: RefCell::new(None),
            next_pictures: Cell::new(false),
            next_signin: RefCell::new(None),
            signed_known: RefCell::new(vec![]),
            #[cfg(target_os = "linux")]
            soup: RefCell::new(None),
            #[cfg(target_os = "linux")]
            fetched: RefCell::new(vec![]),
            signed_ses: RefCell::new(None),
            site_notes: RefCell::new(crate::lean::Notes::load(profile.as_deref())),
            lean_filter: RefCell::new(None),
            listed: RefCell::new(None),
            listed_key: RefCell::new(String::new()),
            listed_bad: Cell::new(false),
            listed_wait: RefCell::new(vec![]),
            light: RefCell::new(None),
            light_building: Cell::new(false),
            light_again: Cell::new(false),
            light_waiters: RefCell::new(vec![]),
            filter_store: UserContentFilterStore::new(&store_dir.to_string_lossy()),
            trackers: RefCell::new(None),
            tracker_frames: RefCell::new(None),
            trackers_building: Cell::new(false),
            trackers_failed: Cell::new(false),
            js_on,
            mode_switch: ui.mode,
            mode_sync: Cell::new(false),
            probe_seq: Cell::new(0),
            quiet_done: Cell::new(false),
            sweep_on: Cell::new(false),
            sweep_fresh: Cell::new(false),
            sweep_used: Default::default(),
            sessions: Default::default(),
        })
    }

    pub(crate) fn note(&self, s: String) {
        // LITE_LOG_TIME=on (tests): seconds since the first note, to order events.
        // prod5 (fault 1): written with `writeln!` and the error ignored. `eprintln!`
        // panics when standard error is a pipe nobody reads any more (run.sh started
        // under `timeout`, or from a shell whose output was closed): "failed printing to
        // stderr: Broken pipe", which aborted the whole browser (core 759422).
        // LITE_SAFE_STDERR=off keeps eprintln! (to reproduce that crash).
        use std::io::Write as _;
        let safe = true;
        if setting("LITE_LOG_TIME", false) {
            static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            let t = T0.get_or_init(Instant::now).elapsed().as_secs_f64();
            if safe { let _ = writeln!(std::io::stderr(), "lite: {s} @{t:.3}"); } else { eprintln!("lite: {s} @{t:.3}"); }
        } else if safe {
            let _ = writeln!(std::io::stderr(), "lite: {s}");
        } else {
            eprintln!("lite: {s}");
        }
        let mut l = self.log.borrow_mut();
        l.push(s);
        if l.len() > 200 {
            l.remove(0);
        }
    }

    pub(crate) fn with<R>(&self, id: u32, f: impl FnOnce(&mut Tab) -> R) -> Option<R> {
        self.tabs.borrow_mut().iter_mut().find(|t| t.id == id).map(f)
    }

    /// prod8 (tester 5 item 6, LITE_DEFAULT_TABS, default 20; 0 = no cap): tabs that
    /// litectl opened for the default session (no LITE_SESSION) piled up to 82. Before such
    /// a tab is opened at the cap, the least recently used one is closed: never the shown
    /// tab, a tab a person opened, a tab with typed text or a sent form's answer, or one a
    /// running litectl command uses. Returns the note for the reply.
    fn default_room(&self) -> Option<String> {
        let cap = env_u64("LITE_DEFAULT_TABS", 20) as usize;
        if cap == 0 {
            return None;
        }
        let cur = self.current.get();
        let mut mine: Vec<(Instant, u32, bool)> = self.tabs.borrow().iter()
            .filter(|t| t.by_ctl && t.owner.is_none())
            // prod9 (tester 6 item 7, LITE_CAP_AGENT_TEXT): text typed by litectl (`fill`)
            // counts as typed text too. Only a person's typing (`edited`) was kept: the
            // tester's `open /typed; fill Draft ...` tab was closed by the 21st open.
            .map(|t| (t.owner_used, t.id, Some(t.id) != cur && !t.edited && !(prod9("LITE_CAP_AGENT_TEXT") && t.agent_edit) && !t.post && !t.held_post && !in_use(t)))
            .collect();
        if mine.len() < cap {
            return None;
        }
        mine.sort();
        let Some(&(_, id, _)) = mine.iter().find(|x| x.2) else {
            return Some(format!("{} tabs opened by litectl without LITE_SESSION are open (limit {cap}, LITE_DEFAULT_TABS) and none could be closed; litectl close N", mine.len()));
        };
        self.close(id);
        self.note(format!("default session: at its limit of {cap} litectl tabs; closed its least recently used tab {id}"));
        Some(format!("closed tab {id}, the least recently used tab litectl opened (at most {cap} without LITE_SESSION: LITE_DEFAULT_TABS)"))
    }

    /// prod8 (tester 5 item 7): the error for a command whose tab lost its page while
    /// it ran, with the cause (was "tab went away").
    pub fn gone(&self, id: u32) -> serde_json::Value {
        // Build 15: it ran out of memory under this command: this reply says what lite did.
        if let Some(n) = self.with(id, |t| if t.mem_reload.is_some() { t.crash_note.take() } else { None }).flatten() {
            let on = self.with(id, |t| t.reloading || t.state == State::Awake).unwrap_or(false);
            let next = if on { "litectl read # the page as loaded again".to_string() } else { format!("litectl reload {id}") };
            return serde_json::json!({"ok":false,"error":format!("this command was cut short: {n}"),"tab":id,"next":next});
        }
        let (e, next) = match self.with(id, |t| t.state) {
            None => (format!("tab {id} was closed while this command ran (by another command, a tab limit or a person); nothing more was done"), "litectl tabs".to_string()),
            Some(State::Crashed) => (format!("tab {id} crashed while this command ran; nothing more was done"), format!("litectl reload {id}")),
            Some(State::Asleep) => (format!("tab {id} was put to sleep while this command ran (memory was short, or another tab was shown); nothing more was done"), format!("litectl tab {id} # then the command again")),
            Some(_) => (format!("tab {id} lost its page while this command ran; nothing more was done"), format!("litectl tab {id}")),
        };
        serde_json::json!({"ok":false,"error":e,"tab":id,"next":next})
    }

    pub(crate) fn view_of(&self, id: u32) -> Option<WebView> {
        self.with(id, |t| t.view.clone()).flatten()
    }

    /// prod8 (tester 5 item 1, LITE_GO_QUEUED, default on): load `u` in tab `id`'s view.
    /// A tab that was just opened may still wait in the placement queue (one tab's web
    /// process is placed at a time; up to 3 s each). Its queued load then ran after this
    /// one and replaced it: `form URL` right after `open` of a loading page never loaded
    /// URL and filled the opened page instead. Such a tab's queued load is replaced by
    /// `u`, so the queue loads `u` and nothing loads over it later.
    pub(crate) fn load_in(&self, id: u32, v: &WebView, u: &str) {
        // Navigating from a crashed tab replaces the dead view and clears the crash overlay.
        if self.with(id, |t| t.state == State::Crashed).unwrap_or(false) {
            self.with(id, |t| {
                t.crash_note = None;
                t.crash_why = None;
                t.held_post = false;
                t.session = None;
                t.reloading = false;
                t.committed_uri.clear();
                t.uri = u.to_string();
                t.state = State::Asleep;
                t.crash_box.set_visible(false);
            });
            self.spawn_view(id, Load::Uri(u.to_string()));
            self.refresh_chrome();
            return;
        }
        {
            let queued = self.with(id, |t| {
                if t.pending.is_some() {
                    t.pending = Some(Load::Uri(u.to_string()));
                    t.uri = u.to_string();
                    true
                } else {
                    false
                }
            }).unwrap_or(false);
            if queued {
                self.note(format!("tab {id}: still waiting to start; its queued load is now {}", u.chars().take(80).collect::<String>()));
                return;
            }
        }
        v.load_uri(u);
    }

    pub fn current_view(&self) -> Option<WebView> {
        self.current.get().and_then(|id| self.view_of(id))
    }

    // ------------------------------------------------------------------ open / show

    /// New tab, shown at once. Returns its id.
    pub fn open(&self, url: &str) -> u32 {
        self.open_tab(url, true)
    }

    /// New tab; `show` false opens it behind the current one (pop-ups during agent work).
    pub fn open_tab(&self, url: &str, show: bool) -> u32 {
        let id = self.tab_record(url);
        if show && self.set.freeze_first {
            if let Some(prev) = self.current.get() {
                self.freeze_before_load(prev);
            }
        }
        self.spawn_view(id, Load::Uri(url.to_string()));
        if show {
            self.show(id, None);
        } else {
            self.with(id, |t| t.hidden_since = Some(Instant::now()));
            self.refresh_label(id);
        }
        id
    }

    /// prod3 (fault B2): a tab from the last session, reopened asleep: nothing loads
    /// until it is chosen (then its address loads, as for any tab woken from sleep).
    pub fn open_asleep(&self, url: &str, title: &str) -> u32 {
        let id = self.tab_record(url);
        let lbl = gtk4::Label::new(Some("Reopened from the last session - choose this tab to load it"));
        self.with(id, |t| {
            t.title = title.chars().take(200).collect();
            t.hidden_since = Some(Instant::now());
            t.page.set_child(Some(&lbl));
            t.from_session = true;
        });
        self.refresh_label(id);
        id
    }

    /// prod3: the record of a new tab (asleep, no web view yet); open_tab and open_asleep.
    fn tab_record(&self, url: &str) -> u32 {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let (page, crash_box, button, label, note_box) = crate::ui::tab_widgets(self, id);
        // The strip that marks a sign-in window goes by the page's name (ui.rs `mark_signin`).
        let signin = self.next_signin.take();
        if let Some(site) = &signin {
            page.set_widget_name(&format!("{}{site}", crate::ui::SIGNIN_PAGE));
        }
        self.stack.add_named(&page, Some(&format!("t{id}")));
        self.tabs.borrow_mut().push(Tab {
            id,
            state: State::Asleep,
            view: None,
            page,
            crash_box,
            button,
            label,
            session: None,
            title: String::new(),
            uri: url.to_string(),
            edited: false,
            playing: false,
            owner: self.next_owner.borrow_mut().take(),
            signed: false,
            listed_said: None,
            listed_hold: None,
            signin,
            way: crate::lean::Way { asked: self.next_pictures.take(), ..Default::default() },
            session_keep: false,
            opener: None,
            popup: false,
            shares_split_process: false,
            group: None,
            opener_asked: None,
            foreign_nav: None,
            owner_used: Instant::now(),
            wake_due: None,
            sleep_deferred: false,
            defer_noted: false,
            pressure_picked: None,
            scripts_at_commit: true,
            agent: false,
            agent_edit: false,
            slept_for_memory: false,
            waking: None,
            unwanted: false,
            switch_woken: false,
            crash_note: None,
            unblocked: None,
            mem_reload: None,
            reloading: false,
            crash_why: None,
            recovered_at: None,
            ping_since: None,
            go_wait: None,
            in_use_by: None,
            go_fail: None,
            err_page_next: false,
            last_go: None,
            committed_uri: String::new(),
            crash_said: false,
            focus_home_search: false,
            person_input: None,
            untyped_noted: false,
            held_post: false,
            from_session: false,
            by_ctl: false,
            act_gen: None,
            last_fail: None,
            confirmed: false,
            web_pids: vec![],
            no_freeze: false,
            freeze_pending: false,
            dialog: None,
            smart_doc: None,
            res: [0, 0],
            place_site: String::new(),
            nav_open: false,
            nav_at: None,
            frozen_at: None,
            worker_asked: false,
            start_retry: false,
            hidden_since: None,
            last_visible: Instant::now(),
            killing: false,
            freeze_gen: 0,
            last_switch: None,
            counts: [0; 3],
            snap_doc: None,
            console: VecDeque::new(),
            hosts: Default::default(),
            doc_status: String::new(),
            pending: None,
            connected: false,
            connected_at: None,
            post: false,
            resp_method: String::new(),
            confirm_post: false,
            post_blocked: None,
            note_box,
            nav_gen: 0,
            plain_open: true,
            touched: false,
            mode: Mode::Full,
            filter_id: None,
            mode_fix_gen: u64::MAX,
            late_flip: false,
            mode_snap: None,
        });
        id
    }

    /// Round 3 (LITE_FREEZE_FIRST): a new tab is about to load in front. Freeze the tab
    /// that was shown first, so it is stopped (and its memory pushed out) before the new
    /// page starts, instead of after the hidden-tab grace time. Never a tab that is
    /// playing, agent-attached, edited, still starting, or not yet confirmed in its cgroup.
    fn freeze_before_load(&self, prev: u32) {
        let rule = self.set.mark_rule;
        let ok = self
            .with(prev, |t| {
                t.state == State::Awake && !t.playing && !t.agent && !in_use(t) && !(t.edited && t.marks_count(rule)) && t.connected && t.confirmed
            })
            .unwrap_or(false);
        if ok && self.cg.is_some() {
            self.note(format!("tab {prev}: frozen before the new tab loads"));
            self.freeze(prev);
        }
    }

    /// Round 3: someone acted on tab `id` (`how`: "input" or the agent command). From
    /// now on its "edited" and "form-answer" marks count.
    pub fn touch(&self, id: u32, how: &str) {
        let first = self.with(id, |t| {
            // prod4 (fault 1a): a person acted on it, so it is no longer an unused wake.
            t.switch_woken = false;
            !std::mem::replace(&mut t.touched, true)
        }).unwrap_or(false);
        if first {
            self.note(format!("tab {id}: touched ({how})"));
        }
    }

    /// 1: tab `id`'s view `v` has proved WebKit is connected to its process. If the tab
    /// was closed while starting, finish the close now.
    pub fn mark_connected(&self, id: u32, v: &WebView) {
        let mine = |t: &Tab| t.view.as_ref() == Some(v);
        if let Some(unwanted) = self.with(id, |t| if mine(t) { if !t.connected { t.connected_at = Some(Instant::now()); } t.connected = true; t.unwanted } else { false }) {
            // prod4 (fault 1a): a wake superseded while its process started.
            if unwanted && self.current.get() != Some(id) {
                let me = self.me.clone();
                glib::idle_add_local_once(crate::control::g0("tabs.rs:1157", move || {
                    if let Some(a) = me.upgrade() {
                        a.unwake(id);
                    }
                }));
            }
            return;
        }
        let pos = self.closing.borrow().iter().position(|t| t.id == id && mine(t));
        // prod6: a close waiting for the end gate is finished by close_when_ready; this
        // event is its evidence.
        if let (Some(p), true) = (pos, true) {
            self.closing.borrow_mut()[p].connected = true;
            return;
        }
        if let Some(pos) = pos {
            let t = self.closing.borrow_mut().remove(pos);
            self.note(format!("tab {id}: connected after close; stopping its process now"));
            self.kill_tab(t);
        }
    }

    /// prod4 (fault 1a): every tab other than `keep` still loading after a switch woke it
    /// goes back to sleep (see `unwake`). So a burst of `tab N` leaves one wake running,
    /// the last one, plus wakes being undone (at most one starting process at a time:
    /// placement is one tab at a time).
    fn supersede_wakes(&self, keep: u32) {
        let ids: Vec<u32> = self
            .tabs
            .borrow()
            .iter()
            .filter(|t| t.id != keep && t.waking.is_some() && t.state == State::Awake)
            .filter(|t| !(t.edited && t.marks_count(self.set.mark_rule)) && !t.playing)
            .map(|t| t.id)
            .collect();
        for id in ids {
            self.unwake(id);
        }
    }

    /// prod4 (fault 1a): undo a wake nobody wants any more. Not placed yet: the view is
    /// dropped before WebKit starts any process. Started and connected: slept at once.
    /// Started, not connected yet: marked, slept when WebKit connects (killing a process
    /// WebKit has not connected to can end the whole browser). The tab keeps the session
    /// it slept with (its back/forward list), not the half-loaded one.
    fn unwake(&self, id: u32) {
        if self.current.get() == Some(id) {
            return;
        }
        let Some((queued, connected, has_view)) = self.with(id, |t| (t.pending.is_some(), t.connected, t.view.is_some())) else { return };
        if !has_view || self.with(id, |t| t.waking.is_none() && !t.unwanted).unwrap_or(true) {
            return;
        }
        let placing_me = self.placing.borrow().as_ref().map(|p| p.id == id).unwrap_or(false);
        if placing_me {
            // Its process is being placed in its cgroup right now: try again shortly.
            self.with(id, |t| t.unwanted = true);
            let me = self.me.clone();
            glib::timeout_add_local_once(Duration::from_millis(300), crate::control::g0("tabs.rs:1215", move || {
                if let Some(a) = me.upgrade() {
                    a.unwake(id);
                }
            }));
            return;
        }
        if queued {
            self.queue.borrow_mut().retain(|q| *q != id);
            let lbl = gtk4::Label::new(Some("Asleep - choose this tab to wake it"));
            self.with(id, |t| {
                t.view = None;
                t.pending = None;
                t.state = State::Asleep;
                t.session = t.waking.take().flatten();
                t.unwanted = false;
                t.switch_woken = false;
                t.page.set_child(Some(&lbl));
            });
            self.note(format!("tab {id}: wake superseded by a later switch before its process started; asleep again"));
            self.refresh_label(id);
            return;
        }
        if !connected && self.set.safe_close {
            self.with(id, |t| t.unwanted = true);
            self.note(format!("tab {id}: wake superseded by a later switch; sleeps once its process connects"));
            return;
        }
        // prod4: connected only just now - wait out the grace, then try again.
        let left = self.with(id, |t| wake_grace_left(t)).flatten();
        if let Some(left) = left {
            // Stop its page loading now so it does not grow while it waits.
            if let Some(v) = self.view_of(id) {
                v.stop_loading();
            }
            self.with(id, |t| t.unwanted = true);
            let me = self.me.clone();
            glib::timeout_add_local_once(left, crate::control::g0("tabs.rs:1252", move || {
                if let Some(a) = me.upgrade() {
                    a.unwake(id);
                }
            }));
            return;
        }
        // prod6 (priority 1): only a fully started process is ended; else ask again.
        if let Some(why) = self.end_blocked(id) {
            if self.with(id, |t| !std::mem::replace(&mut t.unwanted, true)).unwrap_or(false) {
                self.note(format!("tab {id}: wake superseded; sleeps once its process is fully started ({why})"));
            }
            if let Some(v) = self.view_of(id) {
                v.stop_loading();
            }
            let me = self.me.clone();
            glib::timeout_add_local_once(Duration::from_millis(500), crate::control::g0("tabs.rs:1268", move || {
                if let Some(a) = me.upgrade() {
                    a.unwake(id);
                }
            }));
            return;
        }
        let old = self.with(id, |t| t.waking.take()).flatten();
        self.sleep(id);
        self.with(id, |t| {
            if let Some(Some(s)) = old {
                t.session = Some(s);
            }
            t.unwanted = false;
            t.switch_woken = false;
        });
        self.note(format!("tab {id}: wake superseded by a later switch; asleep again"));
    }

    /// prod6 (priority 1): why tab `t`'s process must not be ended yet (None: it may be).
    /// Positive evidence is needed: the view has committed a page or answered a script
    /// (`connected`), and every web process placed in the tab's cgroup is fully started.
    pub(crate) fn end_blocked_tab(&self, t: &Tab) -> Option<String> {
        if t.view.is_none() {
            return None;
        }
        if !t.connected {
            return Some("its page has not committed or answered yet".into());
        }
        let mut pids = t.web_pids.clone();
        if let Some(cg) = &self.cg {
            let d = cg.tab_dir(t.id);
            if d.exists() {
                pids.extend(cg.procs(&d).into_iter().filter(|p| is_web(*p)));
            }
        }
        pids.into_iter().find_map(pid_unsettled)
    }

    pub(crate) fn end_blocked(&self, id: u32) -> Option<String> {
        let t = self.tabs.borrow();
        t.iter().find(|t| t.id == id).and_then(|t| self.end_blocked_tab(t))
    }

    /// prod6: a sleep refused by the end gate is asked again in 500 ms, as long as the
    /// tab is still hidden and nothing is using it (otherwise it simply stays awake).
    fn defer_sleep(&self, id: u32, why: &str) {
        // One chain of retries at a time; the log says it once per tab until it sleeps.
        let Some((running, noted)) = self.with(id, |t| (std::mem::replace(&mut t.sleep_deferred, true), std::mem::replace(&mut t.defer_noted, true))) else { return };
        if !noted {
            self.note(format!("tab {id}: sleep deferred: {why}"));
        }
        if running {
            return;
        }
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_millis(500), crate::control::g0("tabs.rs:1324", move || {
            let Some(a) = me.upgrade() else { return };
            let still = a.with(id, |t| t.state != State::Asleep && !in_use(t) && t.sleep_deferred).unwrap_or(false);
            if still && a.current.get() != Some(id) {
                a.with(id, |t| t.sleep_deferred = false);
                a.sleep(id);
            } else {
                a.with(id, |t| t.sleep_deferred = false);
            }
        }));
    }

    /// prod6: finish the close of tab `id` (kept in `closing`) once its process may be
    /// ended. Evidence is gathered while it waits: a script round trip proves the view's
    /// process is connected. Asked every 500 ms; never ended on a timer.
    fn close_when_ready(&self, id: u32) {
        let me = self.me.clone();
        let t0 = Instant::now();
        let asked = std::rc::Rc::new(Cell::new(false));
        glib::timeout_add_local(Duration::from_millis(500), crate::control::gm("tabs.rs:1343", move || {
            let Some(a) = me.upgrade() else { return glib::ControlFlow::Break };
            let pos = a.closing.borrow().iter().position(|t| t.id == id);
            let Some(pos) = pos else { return glib::ControlFlow::Break };
            let (why, view, connected) = {
                let c = a.closing.borrow();
                (a.end_blocked_tab(&c[pos]), c[pos].view.clone(), c[pos].connected)
            };
            if why.is_none() {
                let t = a.closing.borrow_mut().remove(pos);
                a.note(format!("tab {id}: closed tab's process now fully started; stopping it ({} ms after the close)", t0.elapsed().as_millis()));
                a.kill_tab(t);
                return glib::ControlFlow::Break;
            }
            if !connected && !asked.replace(true) {
                if let Some(v) = view {
                    let me2 = a.me.clone();
                    let asked2 = asked.clone();
                    v.evaluate_javascript("1", Some(WORLD), None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:1361", move |r| {
                        asked2.set(false);
                        let Some(a) = me2.upgrade() else { return };
                        if r.is_ok() {
                            if let Some(t) = a.closing.borrow_mut().iter_mut().find(|t| t.id == id) {
                                t.connected = true;
                            }
                        }
                    }));
                }
            }
            if t0.elapsed() > Duration::from_secs(30) && t0.elapsed() < Duration::from_millis(30_500) {
                a.note(format!("tab {id}: closed 30 s ago; its process is still not fully started ({}); kept", why.unwrap_or_default()));
            }
            glib::ControlFlow::Continue
        }))
        ;
    }

    /// Round 7: is a tab other than `id` placing or waiting for its first connection?
    fn tab_starting(&self, id: u32) -> bool {
        self.placing.borrow().is_some()
            || !self.queue.borrow().is_empty()
            || self.tabs.borrow().iter().any(|t| t.id != id && t.state == State::Awake && t.view.is_some() && !t.connected)
    }

    /// Stop a removed tab's process and remove its cgroup.
    fn kill_tab(&self, t: Tab) {
        // Its process is also that of a pop-up or an opener still open: only this page goes
        // (WebKit closes it with its view). The process stays, outside the tab's group.
        if self.tied(&t) {
            self.note(format!("tab {}: closed; its web process stays for the tabs tied to it by a pop-up", t.id));
            if let Some(cg) = &self.cg {
                let d = cg.tab_dir(t.id);
                if d.exists() {
                    let me_pid = std::process::id() as i32;
                    for p in cg.procs(&d).into_iter().filter(|p| *p != me_pid) {
                        let _ = cg.move_pid(p, &cg.main());
                    }
                    let _ = cg.remove(&d);
                }
            }
            let v = t.view.clone();
            t.page.set_child(None::<&gtk4::Widget>);
            drop(t);
            // The page must go now: its process lives on, and would keep it (about 35 MB each).
            // Dropping the view is not enough: WebKit's `create` signal keeps a reference to the
            // view it was given, so it is told to let go of its page.
            if let Some(v) = v.filter(|v| v.parent().is_none()) {
                // SAFETY: GObject's own call, on the main thread, outside any call by WebKit; the
                // tab is gone, and what may still hold the view only gets errors from it.
                unsafe { v.run_dispose() };
            }
            self.sweep_soon(3000, 0);
            return;
        }
        if let Some(v) = &t.view {
            #[cfg(target_os = "macos")]
            self.check_ended(t.id, v.page_pid());
            v.terminate_web_process();
        }
        if let Some(cg) = &self.cg {
            let d = cg.tab_dir(t.id);
            if d.exists() {
                // Round 4: a closed tab's leftovers get the same check as on sleep (the
                // tab is already out of the list, so it is not asked itself).
                if self.set.leftover_check && !self.quitting.get() {
                    *self.closing_own.borrow_mut() = Some(t.web_pids.clone());
                    self.clear_leftovers(t.id, "close");
                    self.closing_own.borrow_mut().take();
                } else {
                    cg.kill(&d);
                }
                let _ = cg.remove(&d);
            }
        }
        drop(t);
        if self.quitting.get() && self.closing.borrow().is_empty() {
            self.shutdown();
        }
    }

    /// Re-arm quiet leftover sweep and idle file-cache reclaim on human browsing events.
    /// Previously only litectl socket commands reset these latches, so human sessions
    /// stopped reaping orphaned WebKitWebProcesses in main/ after the first 10 s.
    pub fn mark_human_activity(&self) {
        self.last_cmd.set(Instant::now());
        self.idle_done.set(false);
        self.quiet_done.set(false);
    }

    /// Bring tab `id` to the front, waking it if needed. `reply` (from litectl) gets
    /// the switch time once the page has drawn a frame.
    pub fn show(&self, id: u32, reply: Option<Sender<serde_json::Value>>) {
        self.mark_human_activity();
        let Some(state) = self.with(id, |t| t.state) else {
            if let Some(r) = reply {
                let _ = r.send(serde_json::json!({"ok":false,"error":format!("no tab {id}"),"next":"litectl tabs"}));
            }
            return;
        };
        let start = Instant::now();
        // prod6 finishing (LITE_WAKE_SETTLE_LEAD): a switch with no other switch in the
        // settle time before it is a lone switch (a person's click, an agent's single
        // `tab N`); it wakes at once. Only a run of quick switches waits (the burst case).
        let lone = self.last_show.replace(Some(start))
            .map(|p| start.duration_since(p) >= Duration::from_millis(crate::sessions::settle_ms()))
            .unwrap_or(true);
        if let Some(prev) = self.current.get().filter(|p| *p != id) {
            self.with(prev, |t| t.hidden_since = Some(Instant::now()));
        }
        self.current.set(Some(id));
        self.with(id, |t| {
            t.hidden_since = None;
            t.last_visible = Instant::now();
            // prod4 (fault 1a): chosen again, so it is wanted.
            t.unwanted = false;
        });
        // Any earlier timed switch that has not finished is answered as superseded.
        if let Some(old) = self.switch.borrow_mut().take() {
            if let Some(r) = old.reply {
                let _ = r.send(serde_json::json!({"ok":false,"error":"another tab was chosen first"}));
            }
        }
        *self.switch.borrow_mut() = Some(Switch { id, from: state, start, reply });
        // prod4 (fault 1a): a burst of switches used to wake every tab it passed (5-7 heavy
        // pages loading at once, the unit at its cap, then a kernel kill or a GPU
        // out-of-memory crash). Wakes a later switch made unwanted go back to sleep now.
        if prod4("LITE_WAKE_THROTTLE") {
            self.supersede_wakes(id);
        }
        match state {
            State::Awake => {}
            State::Frozen => self.thaw(id),
            State::Asleep if self.with(id, |t| t.held_post && t.session.is_none()).unwrap_or(false) => {
                // prod4 (session): a form result from the last session. Loading its
                // address again would send a GET the site never asked for.
                self.with(id, |t| {
                    t.from_session = false;
                    t.page.set_child(Some(&gtk4::Label::new(Some("Not reloaded: this tab showed the answer to a sent form. Press Reload to load its address again."))));
                });
                if let Some(page) = self.with(id, |t| t.page.clone()) {
                    self.stack.set_visible_child(&page);
                }
                self.refresh_chrome();
                let u = self.with(id, |t| t.uri.clone()).unwrap_or_default();
                if let Some(r) = self.switch.borrow_mut().take().and_then(|s| s.reply) {
                    let _ = r.send(serde_json::json!({"ok":true,"tab":id,"state":"asleep","untrusted":true,"url":u,
                        "note":format!("not reloaded: was a form result (loading it again would not resend the form); litectl reload {id} loads its address")}));
                }
                return;
            }
            State::Asleep if crate::sessions::settle_ms() > 0 && !lone => {
                // prod6 (priority 1, LITE_WAKE_SETTLE_MS): wait a moment before waking, and
                // wake only if this tab is still the one shown. A burst of `tab N` then
                // starts one web process (the last tab's), not one per tab passed, so no
                // process is started only to be ended moments later.
                let due = Instant::now();
                self.with(id, |t| {
                    t.wake_due = Some(due);
                    t.page.set_child(Some(&gtk4::Label::new(Some("Waking..."))));
                });
                let me = self.me.clone();
                glib::timeout_add_local_once(Duration::from_millis(crate::sessions::settle_ms()), crate::control::g0("tabs.rs:1485", move || {
                    let Some(a) = me.upgrade() else { return };
                    let still = a.current.get() == Some(id)
                        && a.with(id, |t| t.wake_due == Some(due) && t.state == State::Asleep && t.view.is_none()).unwrap_or(false);
                    a.with(id, |t| if t.wake_due == Some(due) { t.wake_due = None; });
                    if still {
                        a.wake_shown(id);
                    } else {
                        a.note(format!("tab {id}: wake skipped: another tab was chosen within the settle time"));
                        a.with(id, |t| if t.state == State::Asleep && t.view.is_none() {
                            t.page.set_child(Some(&gtk4::Label::new(Some("Asleep - choose this tab to wake it"))));
                        });
                    }
                }));
            }
            State::Asleep => self.wake_shown(id),
            State::Crashed => {}
        }
        if let Some(page) = self.with(id, |t| t.page.clone()) {
            self.stack.set_visible_child(&page);
        }
        self.show_tail(id, state, start);
    }

    /// The window's first tab when an agent's session started lite (LITE_BLANK_START=asleep,
    /// set by litectl): shown, but with no page process until somebody uses it. The agent
    /// works in its own tab, and the empty one cost about 85 MB for the whole run.
    pub fn show_unloaded(&self, id: u32) {
        self.with(id, |t| {
            t.from_session = false;
            t.hidden_since = None;
            t.page.set_child(Some(&gtk4::Label::new(Some("New tab - type an address above"))));
        });
        self.current.set(Some(id));
        if let Some(page) = self.with(id, |t| t.page.clone()) {
            self.stack.set_visible_child(&page);
        }
        self.refresh_chrome();
        self.refresh_label(id);
    }

    /// Load `u` in the shown tab `id` if it is still the empty one of `show_unloaded`.
    pub fn load_unloaded(&self, id: u32, u: &str) -> bool {
        let crashed = self.with(id, |t| t.state == State::Crashed && t.view.is_none()).unwrap_or(false);
        if crashed {
            self.with(id, |t| {
                t.crash_note = None;
                t.crash_why = None;
                t.held_post = false;
                t.session = None;
                t.reloading = false;
                t.committed_uri.clear();
                t.uri = u.to_string();
                t.state = State::Asleep;
                t.crash_box.set_visible(false);
            });
            self.spawn_view(id, Load::Uri(u.to_string()));
            self.refresh_chrome();
            return true;
        }
        let empty = self.with(id, |t| t.state == State::Asleep && t.view.is_none() && t.session.is_none() && t.uri == "about:blank").unwrap_or(false);
        if empty {
            self.with(id, |t| t.uri = u.to_string());
            self.wake_shown(id);
            self.refresh_chrome();
        }
        empty
    }

    /// Wake asleep tab `id`, the shown one (the old body of `show`'s Asleep case).
    fn wake_shown(&self, id: u32) {
        {
            {
                self.with(id, |t| t.from_session = false);
                let s = self.with(id, |t| t.session.take()).flatten();
                if prod4("LITE_WAKE_THROTTLE") {
                    self.with(id, |t| {
                        t.waking = Some(s.clone());
                        t.unwanted = false;
                        t.switch_woken = true;
                    });
                }
                match s {
                    Some(s) => self.spawn_view(id, Load::Restore(s)),
                    None => {
                        let u = self.with(id, |t| t.uri.clone()).unwrap_or_default();
                        self.spawn_view(id, Load::Uri(u))
                    }
                }
            }
        }
        if let Some(page) = self.with(id, |t| t.page.clone()) {
            if self.current.get() == Some(id) {
                self.stack.set_visible_child(&page);
            }
        }
    }

    /// The rest of `show` after the wake decision: chrome and the switch reply.
    fn show_tail(&self, id: u32, state: State, start: Instant) {
        self.refresh_chrome();
        match state {
            // Asleep: answered from load-changed Finished. prod1: if the page has still not
            // finished loading 15 s later, answer anyway (drawn: false) rather than leave
            // litectl waiting until its own 60 s limit.
            State::Asleep => {
                if frame_wait_ms() > 0 {
                    let me = self.me.clone();
                    glib::timeout_add_local_once(Duration::from_secs(15), crate::control::g0("tabs.rs:1548", move || {
                        let Some(a) = me.upgrade() else { return };
                        let same = a.switch.borrow().as_ref().map(|s| s.id == id && s.start == start).unwrap_or(false);
                        if same {
                            a.note(format!("tab {id}: woken page still not drawn after 15 s; answering anyway"));
                            a.switch_done_ex(id, None, false);
                        }
                    }));
                }
            }
            State::Crashed => self.switch_done(id, Some(&format!("page had crashed; litectl reload {id}"))),
            // Round 7 (#157): a held page dialog blocks the page's frames; reply now.
            _ if self.dialog_text(id).is_some() => {
                self.dialog_rearm(id);
                self.switch_done(id, None)
            }
            _ => self.await_frame(id),
        }
        self.later_budget();
    }

    /// prod6: thaw for sessions.rs (thaw is private to this module).
    pub(crate) fn thaw_pub(&self, id: u32) {
        self.thaw(id);
    }

    /// prod6: give asleep tab `id` a new web view, loading `url`, else the page it slept
    /// with (its back/forward list), else its address. The window is not changed.
    pub(crate) fn spawn_load(&self, id: u32, url: Option<String>) {
        let s = self.with(id, |t| t.session.take()).flatten();
        match (url, s) {
            (Some(u), _) => {
                self.with(id, |t| t.uri = u.clone());
                self.spawn_view(id, Load::Uri(u))
            }
            (None, Some(s)) => self.spawn_view(id, Load::Restore(s)),
            (None, None) => {
                let u = self.with(id, |t| t.uri.clone()).unwrap_or_default();
                self.spawn_view(id, Load::Uri(u))
            }
        }
    }

    /// prod7: true when the last frames probe found that no frames reach the window.
    pub fn frames_known_off(&self) -> bool {
        matches!(self.frames.get(), Some((false, _)))
    }

    /// prod7 (LITE_FRAMES_PROBE): find out whether the compositor sends the window
    /// frames at all. With the laptop screen off (Hyprland dpms off) or the window on a
    /// workspace not shown, Wayland sends no frame callbacks: GTK's frame clock stops,
    /// no page can draw, and every frame wait used to run to its limit and blame the
    /// page (`drawn: false`, "stopped drawing", restarts). The probe asks the window's
    /// own frame clock for frames (a tick callback) for up to 700 ms: 3 ticks mean frames
    /// flow. (One tick can come without the compositor, so one is not enough.) The
    /// answer is kept 2 s (frames on) or 1.5 s (off); while off it is asked again every
    /// 2 s, so normal checks resume by themselves when the screen comes back.
    pub fn frames_check(&self, done: impl FnOnce(&App, bool) + 'static) {
        
        if let Some((ok, at)) = self.frames.get() {
            if at.elapsed() < Duration::from_millis(if ok { 2000 } else { 1500 }) {
                return done(self, ok);
            }
        }
        self.frames_waiters.borrow_mut().push(Box::new(done));
        if self.frames_waiters.borrow().len() > 1 {
            return; // a probe is already running; it answers everyone
        }
        let fin = Rc::new(Cell::new(false));
        let ticks = Rc::new(Cell::new(0u32));
        let me = self.me.clone();
        let (f2, t2, me2) = (fin.clone(), ticks.clone(), me.clone());
        let cb = self.win.add_tick_callback(move |_, _| {
            if f2.get() {
                return glib::ControlFlow::Break;
            }
            t2.set(t2.get() + 1);
            if t2.get() >= 3 {
                f2.set(true);
                if let Some(a) = me2.upgrade() {
                    a.frames_set(true);
                }
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
        let cb = RefCell::new(Some(cb));
        glib::timeout_add_local_once(Duration::from_millis(700), crate::control::g0("tabs.rs:1637", move || {
            if fin.replace(true) {
                return; // answered by the tick callback (which has removed itself)
            }
            if let Some(c) = cb.take() {
                c.remove();
            }
            if let Some(a) = me.upgrade() {
                a.frames_set(false);
            }
        }));
    }

    /// prod7: record the probe's answer, say so in the log when it changes, answer the
    /// waiters, and while frames are off keep asking every 2 s.
    fn frames_set(&self, ok: bool) {
        let before = self.frames.replace(Some((ok, Instant::now()))).map(|x| x.0);
        if before != Some(ok) && (before.is_some() || !ok) {
            self.note(if ok {
                "frames: the window gets frames again; frame checks resume".to_string()
            } else {
                "frames: the window gets no frames (screen off, or window not shown); frame waits, drawn: false and redraw restarts are paused".to_string()
            });
        }
        let ws: Vec<_> = self.frames_waiters.borrow_mut().drain(..).collect();
        for w in ws {
            w(self, ok);
        }
        if !ok && !self.frames_reprobe.replace(true) {
            let me = self.me.clone();
            glib::timeout_add_local(Duration::from_millis(2000), crate::control::gm("tabs.rs:1667", move || {
                let Some(a) = me.upgrade() else { return glib::ControlFlow::Break };
                if !a.frames_known_off() {
                    a.frames_reprobe.set(false);
                    return glib::ControlFlow::Break;
                }
                a.frames_check(|_, _| {});
                glib::ControlFlow::Continue
            }));
        }
    }

    /// prod7: answer the timed switch of tab `id` when no frames reach the window: once
    /// its page answers a script (it is alive), else after 2 s (then the stall check,
    /// which asks the page a script question and restarts only if it gets no answer).
    fn answer_no_frames(&self, id: u32) {
        let Some(v) = self.view_of(id) else { return self.switch_done(id, Some("no view")) };
        let Some(started) = self.switch.borrow().as_ref().filter(|s| s.id == id).map(|s| s.start) else { return };
        let same = move |a: &App| a.switch.borrow().as_ref().map(|s| s.id == id && s.start == started).unwrap_or(false);
        let me = self.me.clone();
        v.evaluate_javascript("1", Some(WORLD), None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:1687", move |_| {
            if let Some(a) = me.upgrade() {
                if same(&a) {
                    a.switch_done(id, None);
                }
            }
        }));
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_millis(2000), crate::control::g0("tabs.rs:1695", move || {
            let Some(a) = me.upgrade() else { return };
            if same(&a) {
                a.note(format!("tab {id}: page did not answer a script within 2 s of the switch (no frames reach the window)"));
                a.switch_done(id, None);
                a.stall_recover(id);
            }
        }));
    }

    /// Answer the timed switch once the page has produced a frame.
    fn await_frame(&self, id: u32) {
        // prod7: no frames reach the window (screen off): do not wait for one.
        if self.frames_known_off() {
            return self.answer_no_frames(id);
        }
        if frame_wait_ms() > 0 {
            self.frames_check(move |a, ok| if !ok { a.answer_no_frames(id) });
        }
        let Some(v) = self.view_of(id) else { return self.switch_done(id, Some("no view")) };
        let me = self.me.clone();
        v.call_async_javascript_function(
            "await new Promise(r => requestAnimationFrame(() => r())); return 1;",
            None,
            Some(WORLD),
            None,
            None::<&gio::Cancellable>,
            crate::control::gjs("tabs.rs:1716", move |_| {
                if let Some(a) = me.upgrade() {
                    // A frame was drawn: the page is not frozen, so hide any warning.
                    a.show_stall(id, false);
                    a.switch_done(id, None)
                }
            }),
        );
        // prod1 (problem 1): a page can stop drawing for good (a WebKit fault, see
        // DEVELOPING.md "Pages that stop drawing"). Then the frame above never comes and,
        // in fix10, `litectl tab N` never got an answer. Now the switch is answered
        // anyway after LITE_FRAME_WAIT_MS (default 3000 ms), saying no frame was drawn,
        // and the person sees a warning on the page.
        let wait = frame_wait_ms();
        if wait > 0 {
            // Remember which switch this is, so a later switch is not answered by mistake.
            let Some(started) = self.switch.borrow().as_ref().filter(|s| s.id == id).map(|s| s.start) else { return };
            let me = self.me.clone();
            glib::timeout_add_local_once(Duration::from_millis(wait), crate::control::g0("tabs.rs:1740", move || {
                let Some(a) = me.upgrade() else { return };
                let same = a.switch.borrow().as_ref().map(|s| s.id == id && s.start == started).unwrap_or(false);
                if same && a.frames_known_off() {
                    return a.answer_no_frames(id);
                }
                if same {
                    a.note(format!("tab {id}: no frame drawn {wait} ms after the switch; answering anyway (page may be frozen)"));
                    a.show_stall(id, true);
                    a.switch_done_ex(id, None, false);
                    a.stall_recover(id);
                }
            }));
        }
    }

    /// prod4 (fault 2): in the 400-round run a woken shop-search tab drew nothing and
    /// answered no script for 3.5 minutes (every `look` in it hung 40 s) until it happened
    /// to be slept and woken again, which cured it. So: when a shown tab has drawn
    /// nothing after a switch, ask its page one tiny script question; no answer in 2 s
    /// means its web process is stuck, and the tab is restarted in a new process (sleep,
    /// then wake) at most once a minute per tab, never when that could lose something
    /// (typing, a form result, sound). The next reply says so. LITE_STALL_RECOVER=off.
    fn stall_recover(&self, id: u32) {
        if !prod4("LITE_STALL_RECOVER") || self.current.get() != Some(id) {
            return;
        }
        // prod5 (fault 4a, LITE_POST_RECOVER): a form answer (POST result) that drew
        // nothing was never helped (restarting it could send the form again). Now: ask
        // it a script question. If it answers, only drawing stopped: the view is unmapped
        // and mapped again (a fresh drawing surface) and the reply says the text can still
        // be read. If it does not answer in 2 s, the tab is restarted the safe way: its
        // new process does not send the form again (the post guard shows "lite did not
        // send the form again" with a Send again button), and the reply says so.
        let rule = self.set.mark_rule;
        let post_case = self.with(id, |t| {
            t.post && t.state == State::Awake && t.connected && !t.playing && !(t.edited && t.marks_count(rule)) && !t.agent_edit
                && t.recovered_at.map(|w| w.elapsed() > Duration::from_secs(60)).unwrap_or(true)
        }).unwrap_or(false);
        if post_case {
            let Some(v) = self.view_of(id) else { return };
            let answered = std::rc::Rc::new(std::cell::Cell::new(false));
            let got = answered.clone();
            v.evaluate_javascript("1", Some(WORLD), None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:1783", move |_| got.set(true)));
            let me = self.me.clone();
            glib::timeout_add_local_once(Duration::from_millis(2000), crate::control::g0("tabs.rs:1785", move || {
                let Some(a) = me.upgrade() else { return };
                if a.current.get() != Some(id) || a.view_of(id).as_ref() != Some(&v) {
                    return;
                }
                if answered.get() {
                    a.note(format!("tab {id}: form answer drew nothing but answers scripts; mapping its view again"));
                    v.set_visible(false);
                    v.set_visible(true);
                    v.queue_draw();
                    a.with(id, |t| {
                        t.recovered_at = Some(Instant::now());
                        t.crash_note = Some(format!("tab {id} shows the answer to a sent form; it had stopped drawing but still answers, so its text can be read; lite redrew it without sending the form again"));
                    });
                } else {
                    a.restart_stuck(id, "form answer drew nothing and did not answer a script in 2 s");
                    a.with(id, |t| t.crash_note = Some(format!("tab {id} showed the answer to a sent form and had stopped drawing and answering; lite restarted the tab without sending the form again, so the answer's text is gone (litectl reload {id} --confirm sends the form again)")));
                }
            }));
            return;
        }
        let ok = self.may_restart(id);
        let Some(v) = self.view_of(id).filter(|_| ok) else { return };
        let answered = std::rc::Rc::new(std::cell::Cell::new(false));
        let got = answered.clone();
        v.evaluate_javascript("1", Some(WORLD), None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:1810", move |_| got.set(true)));
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_millis(2000), crate::control::g0("tabs.rs:1812", move || {
            let Some(a) = me.upgrade() else { return };
            if answered.get() || a.current.get() != Some(id) || a.view_of(id).as_ref() != Some(&v) {
                return;
            }
            a.restart_stuck(id, "page drew nothing and did not answer a script in 2 s");
        }));
    }

    /// prod4 (fault 2): may tab `id`'s page be restarted without losing anything?
    fn may_restart(&self, id: u32) -> bool {
        if self.tied_id(id) {
            return false;
        }
        let rule = self.set.mark_rule;
        self.with(id, |t| {
            t.state == State::Awake && t.connected && !t.playing && !t.post
                && !(t.edited && t.marks_count(rule)) && !t.agent_edit
                && t.recovered_at.map(|w| w.elapsed() > Duration::from_secs(60)).unwrap_or(true)
        }).unwrap_or(false)
    }

    /// prod4 (fault 2): restart the shown tab's stuck page in a new process (sleep, then
    /// wake: the same as a person choosing a slept tab). Commands waiting on the old
    /// process get an error at once instead of waiting for ever.
    fn restart_stuck(&self, id: u32, why: &str) {
        self.note(format!("tab {id}: {why}; restarting it in a new process"));
        self.with(id, |t| {
            t.recovered_at = Some(Instant::now());
            t.ping_since = None;
            t.crash_note = Some(format!("tab {id} had stopped drawing and answering; lite restarted its page (reloaded)"));
        });
        self.sleep(id);
        if self.with(id, |t| t.state == State::Asleep).unwrap_or(false) {
            self.show(id, None);
        }
    }

    /// prod4 (fault 2): every 5 s ask the shown tab's page a tiny script question. A page
    /// that has not answered for LITE_STALL_SECS (default 15) while it is not loading is
    /// stuck (seen: an Argos search page, every `look` in it hanging) and is restarted,
    /// once a minute at most, never when that could lose typing, a form result or sound.
    /// prod8 (tester 5 item 3, LITE_OOM_LOG): the kernel ended a web process for memory
    /// (the unit's oom_kill count rose) and, 5 s later, no tab's page process had ended
    /// (each such tab adds its one kill to oom_seen in its crash handler). The process was no tab's page
    /// (a leftover awaiting the end gate, WebKit's spare, or a cached process): it is
    /// written to lite's log and no reply mentions it. Run from the 5 s watchdog timer.
    fn oom_watch(&self) {
        thread_local! { static SEEN_LAST: Cell<u64> = const { Cell::new(0) }; }
        // prod9: every 5 s, web processes started since get the higher OOM score too.
        if let Some(cg) = self.cg.as_ref() {
            raise_web_oom(cg);
        }
        
        let Some(cg) = self.cg.as_ref() else { return };
        let oom = crate::cgroup::read(&cg.root.join("memory.events")).lines()
            .find_map(|l| l.strip_prefix("oom_kill ").and_then(|v| v.trim().parse::<u64>().ok())).unwrap_or(0);
        let last = SEEN_LAST.with(|c| c.replace(oom));
        // A rise seen on the previous tick that no tab's crash handler has accounted for.
        if last > self.oom_seen.get() && oom >= last {
            self.note(format!("kernel ended {} web process(es) for memory that were no tab's page (leftover, spare or cached); no tab affected, no reply note",
                last - self.oom_seen.get()));
            self.oom_seen.set(last);
        }
    }

    fn stall_watchdog(&self) {
        self.oom_watch();
        let Some(id) = self.current.get() else { return };
        let Some(v) = self.view_of(id) else { return };
        if !self.with(id, |t| t.state == State::Awake && t.connected).unwrap_or(false) {
            return;
        }
        let limit = Duration::from_secs(env_u64("LITE_STALL_SECS", 15).max(5));
        match self.with(id, |t| t.ping_since.clone()).flatten() {
            Some((since, pv)) if pv == v => {
                if since.elapsed() >= limit && !v.is_loading() && self.may_restart(id) {
                    let secs = since.elapsed().as_secs();
                    self.restart_stuck(id, &format!("page has not answered a script for {secs} s"));
                }
                return;
            }
            _ => {}
        }
        self.with(id, |t| t.ping_since = Some((Instant::now(), v.clone())));
        let me = self.me.clone();
        let v2 = v.clone();
        v.evaluate_javascript("1", Some(WORLD), None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:1894", move |_| {
            if let Some(a) = me.upgrade() {
                a.with(id, |t| {
                    if t.ping_since.as_ref().map(|p| p.1 == v2).unwrap_or(false) {
                        t.ping_since = None;
                    }
                });
            }
        }));
    }

    /// prod1 (problem 1): after a page finishes loading in the shown tab, check that it
    /// still draws. If no animation frame comes within the wait, show the warning on the
    /// page and note it in the log. LITE_STALL_WATCH=off (or LITE_PROD1=off) skips this.
    fn check_drawing(&self, id: u32) {
        if self.current.get() != Some(id) {
            return;
        }
        // prod7: no frames reach the window: no page can draw, so do not check (or blame).
        if !matches!(self.frames.get(), Some((true, at)) if at.elapsed() < Duration::from_secs(2)) {
            return self.frames_check(move |a, ok| if ok && !a.frames_known_off() { a.check_drawing_now(id) });
        }
        self.check_drawing_now(id)
    }

    /// prod1's drawing check itself (see `check_drawing`).
    fn check_drawing_now(&self, id: u32) {
        if self.current.get() != Some(id) {
            return;
        }
        let Some(v) = self.view_of(id) else { return };
        let wait = frame_wait_ms().max(1000);
        // Race one animation frame against a timer inside the page (timers keep running
        // in a frozen page; only drawing stops).
        let js = format!(
            "return await Promise.race([new Promise(r => requestAnimationFrame(() => r('drawn'))), new Promise(r => setTimeout(() => r('none'), {wait}))]);"
        );
        let me = self.me.clone();
        v.call_async_javascript_function(&js, None, Some(WORLD), None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:1932", move |r| {
            let Some(a) = me.upgrade() else { return };
            let drawn = match r {
                Ok(val) => val.to_str() != "none",
                // The page went away (new load, tab closed): nothing to say.
                Err(_) => return,
            };
            // prod7: the screen went off meanwhile: the page is not to blame.
            if !drawn && a.frames_known_off() {
                return;
            }
            if !drawn && a.current.get() == Some(id) {
                a.note(format!("tab {id}: page stopped drawing after loading (no frame in {wait} ms)"));
            }
            a.show_stall(id, !drawn && a.current.get() == Some(id));
        }));
    }

    /// prod1: show or hide the "this page has stopped drawing" bar on tab `id`.
    fn show_stall(&self, id: u32, on: bool) {
        if on && false {
            return;
        }
        if let Some(page) = self.with(id, |t| t.page.clone()) {
            // The bar is made in ui::tab_widgets and found by its widget name.
            let mut c = page.first_child();
            while let Some(w) = c {
                if w.widget_name() == "lite-stall" {
                    w.set_visible(on);
                }
                c = w.next_sibling();
            }
        }
    }

    fn switch_done(&self, id: u32, err: Option<&str>) {
        self.switch_done_ex(id, err, true)
    }

    /// Answer the timed switch. `drawn` is false when it is answered without the page
    /// having drawn a frame (prod1, see `await_frame`).
    fn switch_done_ex(&self, id: u32, err: Option<&str>, drawn: bool) {
        let sw = {
            let mut s = self.switch.borrow_mut();
            if s.as_ref().map(|s| s.id) != Some(id) {
                return;
            }
            s.take().unwrap()
        };
        let ms = sw.start.elapsed().as_millis() as u64;
        self.with(id, |t| t.last_switch = Some((sw.from.name().into(), ms)));
        if let Some(r) = sw.reply {
            let mut v = serde_json::json!({"ok":err.is_none(),"tab":id,"from":sw.from.name(),"ms":ms});
            if let Some(d) = self.dialog_text(id).filter(|_| true) {
                v["untrusted"] = true.into();
                v["dialog"] = d.into();
                v["next"] = "litectl dialog dismiss # says no; to say yes: litectl dialog accept (and the words a prompt asks for)".into();
            }
            if let Some(e) = err {
                v["error"] = e.into();
            }
            // prod7: with no frames reaching the window, nothing was checked: say that
            // once, and do not call the page frozen.
            if self.frames_known_off() {
                v["note"] = NO_FRAMES_NOTE.into();
            } else if !drawn {
                v["drawn"] = false.into();
                v["warning"] = "the tab is shown but its page has not drawn a frame; it may be frozen (a WebKit fault that can follow a tab sleeping). Text, snapshot and eval still work; restarting lite clears it".into();
            }
            let _ = r.send(v);
        }
    }

    // ------------------------------------------------------------------ web views

    /// Make a web view for tab `id`, wire its signals, and queue its placement.
    fn spawn_view(&self, id: u32, load: Load) {
        self.spawn_view_in(id, load, None);
    }

    /// `related`: the view whose page opened this one. The new view then lives in that view's
    /// web process and store, and WebKit itself loads the address.
    fn spawn_view_in(&self, id: u32, load: Load, related: Option<&WebView>) {
        let ucm = UserContentManager::new();
        ucm.register_script_message_handler("lite", Some(WORLD));
        // r9t frames: sub-frames link to lite through this handler (src/frames.rs).
        ucm.register_script_message_handler_with_reply("litef", Some(WORLD));
        // 5: edits in any frame (iframe editors too) keep the tab awake. Only trusted
        // input/beforeinput count, so a page cannot pin itself with a faked event, and
        // keydown is not watched (scrolling by key would pin tabs).
        if self.set.frame_watch {
            ucm.add_script(&UserScript::for_world(
                FRAME_WATCH_JS,
                UserContentInjectedFrames::AllFrames,
                UserScriptInjectionTime::Start,
                WORLD,
                &[],
                &[],
            ));
        }
        ucm.add_script(&UserScript::for_world(LOST_JS, UserContentInjectedFrames::AllFrames, UserScriptInjectionTime::Start, WORLD, &[], &[]));
        #[cfg(target_os = "linux")]
        if popup_opener() && !self.with(id, |t| t.owner.is_some()).unwrap_or(true) {
            ucm.add_script(&UserScript::for_world(OPENER_JS, UserContentInjectedFrames::AllFrames, UserScriptInjectionTime::Start, WORLD, &[], &[]));
        }
        #[cfg(target_os = "linux")]
        crate::stills::set_up(&ucm, id);
        // 9: the home page's figures, on the home page only.
        if let Some(home) = crate::home::url().filter(|_| crate::home::enabled()) {
            let data = crate::home::data_script();
            if !data.is_empty() {
                ucm.add_script(&UserScript::new(&data, UserContentInjectedFrames::TopFrame, UserScriptInjectionTime::Start, &[home], &[]));
            }
        }
        // Speed round, tests only: LITE_TOP_JS=FILE runs FILE at the top of every page.
        if let Some(js) = std::env::var("LITE_TOP_JS").ok().and_then(|p| std::fs::read_to_string(p).ok()) {
            ucm.add_script(&UserScript::new(&js, UserContentInjectedFrames::TopFrame, UserScriptInjectionTime::Start, &[], &[]));
        }
        // Round 5, idea 1: the page-world tracker, only with LITE_SMART_WAIT on.
        {
            let tmax: u32 = std::env::var("LITE_TIMER_MAX").ok().and_then(|v| v.parse().ok()).unwrap_or(1500);
            let js = TRACK_JS.replace("'PFX'", &format!("'{}'", track_prefix())).replace("'TMAX'", &tmax.to_string())
                .replace("'LOADT'", "'on'").replace(
                "'OBSW'",
                // Round 6 (idea 1): observer-following wait, on unless LITE_OBSERVER_WAIT=off.
                "'on'",
            );
            // Web test 34: in every frame (was the top one only). An example shown in a frame
            // got no animation frames and no end to its transitions in a tab that is not
            // drawn, so a dialog in it never finished opening and could not be closed.
            ucm.add_script(&UserScript::new(&js, UserContentInjectedFrames::AllFrames, UserScriptInjectionTime::Start, &[], &[]));
        }
        // Round 5: settings agent.js reads (in lite's own world, out of the page's reach).
        let opts = agent_opts();
        let opts = format!("window.__liteOpts = {opts}; window.__liteListed = {};", crate::signed::LISTED_JS.trim_end());
        // Speed round, tests only: LITE_AGENT_JS=off leaves agent.js out, to measure its cost.
        // r9t frames: in every frame (LITE_FRAMES=off: top frame only, as before). In a
        // sub-frame agent.js only links to lite and starts when lite asks it something.
        let frames_on = true;
        let inj = if frames_on { UserContentInjectedFrames::AllFrames } else { UserContentInjectedFrames::TopFrame };
        {
            ucm.add_script(&UserScript::for_world(&opts, inj, UserScriptInjectionTime::Start, WORLD, &[], &[]));
            ucm.add_script(&UserScript::for_world(
                AGENT_JS,
                inj,
                UserScriptInjectionTime::Start,
                WORLD,
                &[],
                &[],
            ));
        }
        let me = self.me.clone();
        ucm.connect_script_message_with_reply_received(Some("litef"), move |_, v, reply| match me.upgrade() {
            // Loop 1 (red team 8): guarded, so a fault in the frame code fails one
            // command and does not end lite (this runs inside WebKit's own call).
            Some(a) => crate::control::catch("frames on_message", || crate::frames::on_message(&a, id, v, reply)).unwrap_or(false),
            None => false,
        });
        let me = self.me.clone();
        ucm.connect_script_message_received(Some("lite"), move |_, v| { crate::control::gs("tabs.rs:2072 connect_script_message_received", || {
            let s = v.to_str().to_string();
            let Some(a) = me.upgrade() else { return };
            let m: serde_json::Value = serde_json::from_str(&s).unwrap_or_default();
            if m["t"] == "opener" {
                a.with(id, |t| t.opener_asked = Some(Instant::now()));
                return;
            }
            if matches!(m["t"].as_str(), Some("op_query" | "op_fill" | "op_open_menu")) {
                let is_human = a.with(id, |t| t.owner.is_none() && t.signin.is_none()).unwrap_or(false);
                if let Some(wv) = a.view_of(id) {
                    let _ = crate::onepass::handle_inline_message(&wv, is_human, &m);
                }
                return;
            }
            if m["t"] == "blocked" {
                let is_human = a.with(id, |t| t.owner.is_none() && t.signin.is_none()).unwrap_or(false);
                if is_human {
                    crate::stats::count_message(&m);
                }
                return;
            }
            if m["t"] == "lost" {
                let u = m["u"].as_str().unwrap_or("");
                let top = a.with(id, |t| t.uri.clone()).unwrap_or_default();
                if crate::modes::tracker_url(u) && site(u) != site(&top) && a.blocking(id, &top) == Block::Full {
                    crate::netlog::blocked(id, u, match m["k"].as_str() { Some("script") => "script", Some("img") => "img", Some("link") => "css", _ => "req" });
                }
                return;
            }
            // prod3 (fault D2): lite's own fill is the agent's edit, kept apart from the
            // owner's typing (see Tab::agent_edit).
            if m["t"] == "edited" && m["agent"] == true {
                a.with(id, |t| t.agent_edit = true);
                a.refresh_label(id);
                return;
            }
            // prod4 (fault 5A): text counts as a person's typing only if a person's key,
            // press or drop reached this tab in the 3 s before, and only in the top page or
            // a frame from the page's own origin. A bot-check frame that types into its own
            // fields by script (trusted events, via execCommand) no longer marks the tab,
            // so `look` no longer opens a new tab each time.
            if m["t"] == "edited" && prod4("LITE_PROD4_TYPED") {
                let recent = a.with(id, |t| t.person_input.map(|i| i.elapsed() < Duration::from_secs(3)).unwrap_or(false)).unwrap_or(false);
                let page_origin = a.with(id, |t| origin_of(&t.uri)).unwrap_or_default();
                let same = m["top"] == true || m["o"].as_str().map(|o| o == page_origin).unwrap_or(false);
                if !recent || !same {
                    if !a.with(id, |t| std::mem::replace(&mut t.untyped_noted, true)).unwrap_or(true) {
                        a.note(format!("tab {id}: input by the page itself ignored ({} frame, person input {}): not a person's typing",
                            if m["top"] == true { "top" } else if same { "same-origin" } else { "other-site" }, if recent { "recent" } else { "none" }));
                    }
                    return;
                }
            }
            if m["t"] == "edited" {
                let first = a.with(id, |t| !std::mem::replace(&mut t.edited, true)).unwrap_or(false);
                if first {
                    let touched = a.with(id, |t| t.touched).unwrap_or(false);
                    let f: String = m["f"].as_str().unwrap_or("").chars().take(100).collect();
                    a.note(format!(
                        "tab {id}: edited mark: {} {} in {} frame {f}, touched {touched}",
                        m["e"].as_str().unwrap_or("?"),
                        m["i"].as_str().unwrap_or(""),
                        if m["top"] == true { "top" } else { "sub" }
                    ));
                }
                a.refresh_label(id);
            }
            // Part B: page errors seen by agent.js (litectl console).
            if m["t"] == "console" {
                // fix3: a JSON parse failure says which bad reply it likely came from.
                let line = crate::netlog::hint(id, m["m"].as_str().unwrap_or(""));
                a.push_console(id, line);
            }
        }) });
        // --debug only: also record console.log/info/warn/error/debug. This needs a small
        // script in the PAGE's own world, so the page could notice it; that is why it is
        // off unless lite runs with --debug (same rule as eval).
        if self.debug {
            ucm.register_script_message_handler("liteconsole", None);
            ucm.add_script(&UserScript::new(
                CONSOLE_SHIM,
                UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::Start,
                &[],
                &[],
            ));
            let me = self.me.clone();
            ucm.connect_script_message_received(Some("liteconsole"), move |_, v| { crate::control::gs("tabs.rs:2134 connect_script_message_received", || {
                if let Some(a) = me.upgrade() {
                    a.push_console(id, v.to_str().to_string());
                }
            }) });
        }
        // Plugins (Anti-Slop + ~/.config/lite/plugins/): human tabs only, never agent sessions.
        let is_human = self.with(id, |t| t.owner.is_none() && t.signin.is_none()).unwrap_or(false);
        crate::plugins::apply_to_ucm(&ucm, is_human);
        // Inline Chromium-like 1Password autofill dropdown (isolated WORLD, human tabs only).
        if is_human && !crate::signed::agent_only() {
            ucm.add_script(&UserScript::for_world(
                crate::onepass::INLINE_JS,
                // Top frame only. Messages from the picker carry no frame identity that
                // WebKit vouches for, answers and fills go to the main frame, and logins
                // are matched against the tab's own address; a picker inside an iframe
                // could only ever show an empty list, and must never be offered the
                // embedding site's logins.
                UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::End,
                WORLD,
                &[],
                &[],
            ));
        }
        // The tab's store is settled here, from its address, for the life of the view.
        let ses = self.store_for(id, &match &load { Load::Uri(u) => u.clone(), _ => self.pending_uri(id) });
        // Round 3: each view has its own Settings, so No scripts can be set per tab.
        #[cfg(target_os = "macos")]
        let v = WebView::make(&ses, &ucm, &self.tab_settings());
        #[cfg(target_os = "linux")]
        let v: WebView = match related {
            // Context and store come from the opener's view.
            Some(r) => glib::Object::builder()
                .property("related-view", r)
                .property("user-content-manager", &ucm)
                .property("settings", &self.tab_settings())
                .build(),
            None => glib::Object::builder()
                .property("web-context", &self.ctx)
                .property("network-session", &ses)
                .property("user-content-manager", &ucm)
                .property("settings", &self.tab_settings())
                .build(),
        };
        v.set_vexpand(true);
        v.set_hexpand(true);
        self.wire(id, &v);
        let page = self.with(id, |t| {
            t.view = Some(v.clone());
            t.dialog = None;
            t.state = State::Awake;
            t.killing = false;
            t.edited = false;
            t.agent_edit = false;
            t.slept_for_memory = false;
            t.confirmed = false;
            t.connected = false;
            t.connected_at = None;
            t.web_pids.clear();
            t.nav_open = false;
            t.nav_at = None;
            t.crash_box.set_visible(false);
            t.reloading = false;
            t.crash_why = None;
            t.pending = Some(load);
            // Round 3: the new view has its own content manager with no filter in it yet.
            t.filter_id = None;
            t.page.clone()
        });
        if let Some(page) = page {
            page.set_child(Some(&v));
        }
        // Round 3: the site's mode is in place before the first request.
        let target = self.pending_uri(id);
        self.apply_mode(id, &target);
        if related.is_some() {
            // Its process is the opener's, which is running; WebKit loads the page.
            self.with(id, |t| {
                t.pending = None;
                t.connected = true;
                t.connected_at = Some(Instant::now());
            });
            self.refresh_label(id);
            return;
        }
        self.queue.borrow_mut().push_back(id);
        self.next_placement();
        self.refresh_label(id);
    }

    fn wire(&self, id: u32, v: &WebView) {
        // Round 6 (idea 2): page dialogs while an agent drives.
        self.hook_dialogs(id, v);
        // prod9 (H3): a wheel notch scrolls LITE_WHEEL_STEP px at once.
        crate::ui::wheel_setup(v);
        // r9t (litectl scripts): keep a handle on each script the page loads, so its text
        // can be read from WebKit's own copy later (no new request, nothing the page sees).
        v.connect_resource_load_started(move |_, res, _| crate::scripts::seen(id, res));
        // Build 18: large animated pictures that would take all memory (src/stills.rs).
        #[cfg(target_os = "linux")]
        v.connect_resource_load_started(|_, res, _| crate::stills::seen(res));
        // fix3: lite's own record of every request (status, failures) for `litectl net`.
        v.connect_resource_load_started(move |v, res, req| crate::netlog::watch(id, v, res, req));
        // Round 3: notice a person acting on the page (keys, pointer presses, touch,
        // drops; paste and input methods arrive as keys). Scrolling and moving the
        // pointer do not count. The event is passed on unchanged.
        let legacy = gtk4::EventControllerLegacy::new();
        legacy.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let me = self.me.clone();
        legacy.connect_event(move |_, ev| {
            use gtk4::gdk::EventType as E;
            if matches!(ev.event_type(), E::KeyPress | E::ButtonPress | E::TouchBegin | E::DragEnter | E::DropStart) {
                if let Some(a) = me.upgrade() {
                    a.with(id, |t| t.person_input = Some(Instant::now()));
                    a.touch(id, "input");
                }
            }
            glib::Propagation::Proceed
        });
        v.add_controller(legacy);
        // Round 5 (ledger row 42 check): WebKitGTK 6 does have resource-load-started.
        // Count requests started and finished per tab; shown as `res` in `tabs --long`.
        {
            let me = self.me.clone();
            v.connect_resource_load_started(move |_, res, _| {
                let Some(a) = me.upgrade() else { return };
                let h = res.uri().and_then(|u| glib::Uri::parse(&u, glib::UriFlags::NONE).ok()).and_then(|u| u.host()).map(|h| h.to_string());
                a.with(id, |t| {
                    t.res[0] += 1;
                    if let Some(h) = h {
                        if t.hosts.len() < 500 {
                            t.hosts.insert(h);
                        }
                    }
                });
                let me2 = a.me.clone();
                res.connect_finished(move |_| { crate::control::gs("tabs.rs:2222 connect_finished", || {
                    if let Some(a) = me2.upgrade() {
                        a.with(id, |t| t.res[1] += 1);
                    }
                }) });
            });
        }
        let me = self.me.clone();
        v.connect_load_changed(move |v, e| { crate::control::gs("tabs.rs:2230 connect_load_changed", || {
            let Some(a) = me.upgrade() else { return };
            // 1: a load event was taken to prove WebKit is connected to the process.
            // prod6 (priority 1, LITE_END_GATE): not every load event comes from the web
            // process (a load WebKit starts or cancels itself is reported by the UI side),
            // so only a commit counts (plus a script answer, see next_placement). Ending
            // a process on that false evidence aborted the browser (tester 4, 11:06:04).
            if e == LoadEvent::Committed {
                a.mark_connected(id, v);
            }
            if matches!(e, LoadEvent::Started | LoadEvent::Committed) && a.current.get() == Some(id) {
                crate::ui::addr_fresh();
            }
            match e {
                // Round 3: set the new address's mode before anything of it loads
                // (also after a redirect to another site).
                LoadEvent::Started | LoadEvent::Redirected => {
                    // prod1 (history): a new load clears an earlier failure mark.
                    // An agent's page on its way to an address of the other store: stopped,
                    // and that address opens in a tab of its own.
                    let to = v.uri().map(|s| s.to_string()).unwrap_or_default();
                    if a.wrong_store(id, &to) {
                        v.stop_loading();
                        a.other_store(id, to);
                        return;
                    }
                    if e == LoadEvent::Started {
                        a.with(id, |t| { t.listed_said = None; t.listed_hold = None; });
                    }
                    if e == LoadEvent::Started && !a.with(id, |t| t.signin.is_some()).unwrap_or(false) {
                        crate::history::tab_started(id, &v.uri().map(|s| s.to_string()).unwrap_or_default());
                    }
                    a.with(id, |t| {
                        // Waking a tab restores its page without asking us first (no policy
                        // question), so the start time has to be set here as well.
                        if !t.nav_open || t.nav_at.is_none() {
                            t.nav_at = Some(Instant::now());
                        }
                        t.nav_open = true;
                    });
                    let u = v.uri().map(|s| s.to_string()).unwrap_or_default();
                    a.apply_mode_late(id, &u);
                }
                LoadEvent::Committed => {
                    let u = v.uri().map(|s| s.to_string()).unwrap_or_default();
                    // prod6: a person's click or key in an agent session's tab led here.
                    a.with(id, |t| if t.owner.is_some() && t.person_input.map(|i| i.elapsed() < Duration::from_secs(3)).unwrap_or(false) {
                        t.foreign_nav = Some("a person (in the page)".into());
                    });
                    a.check_mode_at_commit(id, v, &u);
                    // prod6: whether this document's own scripts run is decided as it is
                    // parsed; a later change of the setting does not run them. Kept for
                    // the no-effect guard (drive.rs).
                    let mk = WebViewExt::settings(v).map(|st| st.enables_javascript_markup()).unwrap_or(true);
                    a.with(id, |t| t.scripts_at_commit = mk);
                    if !mk && (u.starts_with("http://") || u.starts_with("https://")) {
                        crate::stats::inc("scripts", 1);
                    }
                    a.with(id, |t| {
                        t.nav_open = false;
                        t.start_retry = false;
                        t.go_wait = None;
                        // prod5: a new document arrived; an earlier failure no longer applies.
                        // WebKit's own error page (shown at about:blank right after the
                        // failure) is not a new document.
                        // WebKit commits its error page at the failed address right after
                        // load-failed: load_failed sets err_page_next for that one commit.
                        let errpage = u.is_empty() || u == "about:blank"
                            || (std::mem::take(&mut t.err_page_next)
                                && t.go_fail.as_ref().map(|(f, _)| same_addr(f, &u)).unwrap_or(false));
                        if !errpage {
                            t.go_fail = None;
                        }
                        // prod9 (tester 6 item 8, LITE_RELOAD_NOTE_SAME): the "page loaded again"
                        // note is about a page that reloaded itself (same address) after an
                        // action. A move to another address within 10 s of the action is the
                        // action's own result (a sent form's answer page), already told by
                        // its reply: the mark is dropped (before: 65 of 76 commands after a
                        // form carried the note).
                        if prod9("LITE_RELOAD_NOTE_SAME") {
                            let other = !same_addr(&t.committed_uri, &u);
                            if other && t.act_gen.as_ref().map(|m| m.2.elapsed() < Duration::from_secs(10)).unwrap_or(false) {
                                t.act_gen = None;
                            }
                        }
                        t.committed_uri = u.clone();
                        t.crash_said = false;
                    });
                    a.sweep_soon(env_u64("LITE_SWEEP_AFTER_MS", 400), 0);
                    let mut lost = false;
                    a.push_console(id, format!("(navigated to {})", u.chars().take(100).collect::<String>()));
                    // r9t: the old page's frames and scripts are gone.
                    crate::frames::reset(&a, id);
                    crate::scripts::reset(id);
                    #[cfg(target_os = "linux")]
                    crate::stills::reset(id);
                    let guard = a.set.post_guard;
                    let recheck = a.set.freeze_recheck;
                    a.with(id, |t| {
                        // Round 6 (#132): the do-not-freeze mark lasts one page.
                        if recheck {
                            t.no_freeze = false;
                        }
                        t.edited = false;
                        t.agent_edit = false;
                        t.nav_gen += 1;
                        // 2: the page now shown is the answer to a POST (a sent form).
                        // Not "form submitted": GET searches are safe to load again.
                        t.post = guard && t.resp_method.eq_ignore_ascii_case("POST");
                        t.resp_method.clear();
                        if !t.post {
                            t.post_blocked = None;
                            t.note_box.set_visible(false);
                        }
                        t.uri = u.clone();
                        if t.confirmed && !t.place_site.is_empty() && site(&u) != t.place_site {
                            t.confirmed = false;
                            lost = true;
                        }
                    });
                    if lost {
                        a.note(format!("tab {id}: cross-site to {} - process may have swapped, will sleep not freeze", site(&u)));
                    }
                    if a.with(id, |t| t.post).unwrap_or(false) {
                        let touched = a.with(id, |t| t.touched).unwrap_or(false);
                        a.note(format!("tab {id}: form-answer mark: POST answer at {}, touched {touched}", u.chars().take(100).collect::<String>()));
                    }
                    if a.current.get() == Some(id) {
                        a.refresh_chrome();
                        let u = v.uri().map(|s| s.to_string()).unwrap_or_default();
                        if crate::home::is_home_url(&u) {
                            crate::ui::push_home_update(&a);
                        }
                        let should_focus_q = crate::home::is_home_url(&u)
                            && crate::prefs::focus_main_search()
                            && a.with(id, |t| std::mem::take(&mut t.focus_home_search)).unwrap_or(false)
                            && !crate::ui::bar_typed();
                        if should_focus_q {
                            v.grab_focus();
                            v.evaluate_javascript(
                                "const q=document.getElementById('q'); if(q){q.focus();}",
                                None,
                                None,
                                None::<&gio::Cancellable>,
                                |_| {},
                            );
                        }
                    }
                    a.refresh_label(id);
                    a.run_load_hooks(id);
                }
                LoadEvent::Finished => {
                    // Re-arm quiet leftover cleanup & idle reclaim for human browsing sessions,
                    // and sweep orphaned cross-site WebKitWebProcesses shortly after load finishes.
                    a.mark_human_activity();
                    a.sweep_soon(1500, 0);
                    // prod4 (fault 1a): the wake has finished loading.
                    // prod5 (fault 6): remember whether this load was lite's own wake.
                    let was_wake = a.with(id, |t| {
                        t.nav_open = false;
                        t.waking.take().is_some() || t.from_session
                    }).unwrap_or(false);
                    a.run_load_hooks(id);
                    a.learn_later(id);
                    let asleep_switch = a.switch.borrow().as_ref().map(|s| s.id == id && s.from == State::Asleep).unwrap_or(false);
                    if asleep_switch {
                        a.await_frame(id);
                    }
                    // prod1: does the shown page still draw now it has loaded?
                    a.check_drawing(id);
                    // prod1 (history): record the page at the address it ended on (a
                    // redirect's in-between addresses never get here); failed loads,
                    // non-web addresses and a reload/wake of the same page are skipped
                    // inside history.rs.
                    if !a.with(id, |t| t.killing).unwrap_or(true) {
                        let u = v.uri().map(|s| s.to_string()).unwrap_or_default();
                        let t = v.title().map(|s| s.to_string()).unwrap_or_default();
                        // prod5 (fault 6, LITE_HISTORY_FIX): only a document that arrived
                        // (committed at this address) is recorded, and each load that is
                        // not lite's own wake counts as a visit (a page loaded twice: 2x).
                        {
                            let arrived = a.with(id, |x| x.committed_uri == u).unwrap_or(false);
                            if arrived {
                                if !a.with(id, |t| t.signin.is_some()).unwrap_or(false) { crate::history::tab_finished2(id, &u, &t, !was_wake); }
                            }
                        }
                    }
                    if a.current.get() == Some(id) {
                        a.refresh_chrome();
                        let u = v.uri().map(|s| s.to_string()).unwrap_or_default();
                        if crate::home::is_home_url(&u) {
                            crate::ui::push_home_update(&a);
                        }
                        let should_focus_q = crate::home::is_home_url(&u)
                            && crate::prefs::focus_main_search()
                            && a.with(id, |t| std::mem::take(&mut t.focus_home_search)).unwrap_or(false)
                            && !crate::ui::bar_typed();
                        if should_focus_q {
                            v.grab_focus();
                            v.evaluate_javascript(
                                "const q=document.getElementById('q'); if(q){q.focus();}",
                                None,
                                None,
                                None::<&gio::Cancellable>,
                                |_| {},
                            );
                        }
                    }
                }
                _ => {}
            }
        }) });
        let me = self.me.clone();
        v.connect_load_failed(move |_, _, uri, err| {
            if let Some(a) = me.upgrade() {
                a.note(format!("tab {id}: load failed {uri}: {err}"));
                // prod4 (fault 5J): the asked page will not come; reads may say so.
                let e = err.to_string();
                // prod5 (fault 3, LITE_STALE_GUARD): only the failure of the load an agent
                // asked for ends its wait. A superseded load (the earlier slow page,
                // cancelled when the new address was asked for) used to clear it, so
                // reads then gave the old page as if it were the new one. A load that
                // became a download is not a failure the agent must see.
                let fixed = true;
                let download = e.contains("policy change") || e.contains("download");
                a.with(id, |t| {
                    // The page asked for led to a block-listed address and was stopped there.
                    if let Some(m) = t.listed_hold.take().filter(|_| download || e.contains("interrupted")) {
                        if let Some((_, w)) = t.go_wait.take() {
                            t.go_fail = Some((w, m));
                        }
                        t.last_go = None;
                    }
                    // WebKit may commit its error page (clearing go_wait) before
                    // load-failed arrives; the address last asked for still counts.
                    let mine = t.go_wait.as_ref().map(|(_, w)| same_addr(w, uri)).unwrap_or(false)
                        || (fixed && t.go_wait.is_none() && t.last_go.as_deref().map(|w| same_addr(w, uri)).unwrap_or(false));
                    if !fixed || mine || t.go_wait.is_none() {
                        if fixed && mine && !download {
                            t.go_fail = Some((uri.to_string(), e.clone()));
                            // The error page is still to be committed (unless it already was).
                            t.err_page_next = !same_addr(&t.committed_uri, uri);
                            t.last_go = None;
                        }
                        t.go_wait = None;
                    }
                    t.last_fail = Some((Instant::now(), e));
                });
                // prod1 (history): a failed load is not recorded.
                crate::history::tab_failed(id, uri);
                // An asleep tab that fails to reload still counts as woken (with error).
                let s = a.switch.borrow().as_ref().map(|s| s.id == id && s.from == State::Asleep).unwrap_or(false);
                if s {
                    a.switch_done(id, Some("load failed"));
                }
            }
            false
        });
        let me = self.me.clone();
        v.connect_title_notify(move |v| { crate::control::gs("tabs.rs:2413 connect_title_notify", || {
            if let Some(a) = me.upgrade() {
                let t = v.title().map(|s| s.to_string()).unwrap_or_default();
                // A view being put to sleep reports an empty title; keep the old one.
                // prod1 (history): the recorded page gets its title when it arrives.
                if !t.is_empty() {
                    let u = v.uri().map(|s| s.to_string()).unwrap_or_default();
                    if !a.with(id, |t| t.signin.is_some()).unwrap_or(false) { crate::history::title_changed(id, &u, &t); }
                }
                a.with(id, |x| {
                    if !(t.is_empty() && x.killing) {
                        x.title = t
                    }
                });
                a.refresh_label(id);
            }
        }) });
        let me = self.me.clone();
        v.connect_uri_notify(move |v| { crate::control::gs("tabs.rs:2431 connect_uri_notify", || {
            if let Some(a) = me.upgrade() {
                // prod9 (H1): lite's own new-tab page and about:blank show an empty bar.
                if a.current.get() == Some(id) {
                    let u = a.crashed_uri(id).unwrap_or_else(|| v.uri().map(|s| s.to_string()).unwrap_or_default());
                    crate::ui::show_in_bar(&a, id, &crate::ui::shown_addr(&u));
                }
            }
        }) });
        // prod9 (H5, LITE_UI_POLISH): a thin loading line under the address of the shown
        // tab, from WebKit's own load estimate. Drawn only while a load runs; 0 hides it.
        if crate::ui::polish_on() {
            let me = self.me.clone();
            v.connect_estimated_load_progress_notify(move |v| { crate::control::gs("tabs.rs connect_estimated_load_progress_notify", || {
                if let Some(a) = me.upgrade() {
                    if a.current.get() == Some(id) {
                        let p = v.estimated_load_progress();
                        a.addr.set_progress_fraction(if v.is_loading() && p < 1.0 { p.max(0.05) } else { 0.0 });
                    }
                }
            }) });
            let me = self.me.clone();
            v.connect_is_loading_notify(move |v| { crate::control::gs("tabs.rs connect_is_loading_notify (H5)", || {
                if let Some(a) = me.upgrade() {
                    if a.current.get() == Some(id) && !v.is_loading() {
                        a.addr.set_progress_fraction(0.0);
                    }
                }
            }) });
        }
        let me = self.me.clone();
        v.connect_is_playing_audio_notify(move |v| { crate::control::gs("tabs.rs:2439 connect_is_playing_audio_notify", || {
            if let Some(a) = me.upgrade() {
                a.with(id, |t| t.playing = v.is_playing_audio());
                a.refresh_label(id);
            }
        }) });
        let me = self.me.clone();
        v.connect_web_process_terminated(move |v, reason| { crate::control::gs("tabs.rs:2446 connect_web_process_terminated", || {
            let Some(a) = me.upgrade() else { return };
            let ours = a.with(id, |t| t.killing).unwrap_or(true);
            if ours || reason == WebProcessTerminationReason::TerminatedByApi {
                return;
            }
            a.note(format!("tab {id}: web process ended: {reason:?}"));
            // prod4 (fault 1e): remember it for the next reply. A kill in the unit's oom_kill
            // count that no tab has taken yet means the kernel ended it for memory.
            if prod4("LITE_CRASH_NOTE") {
                let oom = a.cg.as_ref().map(|cg| crate::cgroup::read(&cg.root.join("memory.events")).lines()
                    .find_map(|l| l.strip_prefix("oom_kill ").and_then(|v| v.trim().parse::<u64>().ok())).unwrap_or(0)).unwrap_or(0);
                let (own, others) = a.pids_of(id);
                let end = crate::mem::ended(&own, &others, reason == WebProcessTerminationReason::ExceededMemoryLimit, oom, &a.oom_seen);
                if end.memory {
                    return a.out_of_memory(id, v, end.peak, end.stopped);
                }
                // prod5 (fault 6, LITE_CRASH_ONCE): once per page.
                let once = true;
                a.with(id, |t| {
                    if !(once && t.crash_said) {
                        // prod8: the command to run, whole (`litectl reload N`).
                        t.crash_note = Some(format!("tab {id} crashed (its web process ended); litectl reload {id}"));
                        t.crash_said = true;
                    }
                });
            }
            // Round 4 (#103): whatever is still alive in the crashed tab's cgroup is
            // cleared the same careful way as on sleep.
            if a.set.kill_leftovers && a.set.leftover_check {
                a.clear_leftovers(id, "crash");
            }
            let s = v.session_state();
            a.with(id, |t| {
                t.session = s;
                // Loaded again it gets a process of its own, and no opener.
                t.group = None;
                t.shares_split_process = false;
                t.state = State::Crashed;
                t.counts[2] += 1;
                crate::ui::crash_show(&t.crash_box, "This page crashed.", false);
            });
            a.refresh_label(id);
            a.crash_addr(id);
        }) });
        // A page's new window is a new tab: for a person a real pop-up (its page knows its
        // opener), for an agent's session a plain tab (no opener link).
        let me = self.me.clone();
        v.connect_create(move |v, nav| {
            let nav = nav.clone();
            let u = nav.request().and_then(|r| r.uri()).map(|s| s.to_string());
            #[cfg(target_os = "linux")]
            if let Some(a) = me.upgrade().filter(|a| a.real_popups(id)) {
                return crate::control::catch("real_popup", || a.real_popup(id, v, u.as_deref().unwrap_or(""))).ok().flatten();
            }
            if let (Some(a), Some(u)) = (me.upgrade(), u) {
                let opener = v.uri().map(|s| s.to_string()).unwrap_or_default();
                a.popup(id, &opener, u);
            }
            None
        });
        let me = self.me.clone();
        v.connect_decide_policy(move |wv, d, t| {
            // Part B: remember the main document's HTTP status for `litectl net`.
            if t == PolicyDecisionType::Response {
                if let Some(rd) = d.downcast_ref::<webkit6::ResponsePolicyDecision>() {
                    if rd.is_main_frame_main_resource() {
                        if let (Some(a), Some(resp)) = (me.upgrade(), rd.response()) {
                            let s = format!("{} {}", resp.status_code(), resp.uri().map(|u| u.to_string()).unwrap_or_default());
                            // 2: method of the request this response answers (after any
                            // redirect, so a 303 to a GET page is a GET).
                            let m = rd.request().and_then(|r| r.http_method()).map(|m| m.to_string()).unwrap_or_default();
                            a.with(id, |x| {
                                x.doc_status = s;
                                x.resp_method = m;
                            });
                            // Round 3: the main document's address is certain here, before
                            // it is shown and before any of its scripts load.
                            if let Some(u) = resp.uri() {
                                a.apply_mode_late(id, &u);
                            }
                        }
                    }
                }
                return false;
            }
            // Ctrl/middle-click style "new window" decisions: open in a tab.
            if t == PolicyDecisionType::NewWindowAction {
                if let Some(nd) = d.downcast_ref::<webkit6::NavigationPolicyDecision>() {
                    let u = nd.navigation_action().and_then(|n| n.request()).and_then(|r| r.uri()).map(|s| s.to_string());
                    if let (Some(a), Some(u)) = (me.upgrade(), u) {
                        // A person's link or form that wants its opener known: `create` is
                        // asked next. Not a middle or Ctrl click: those want a plain tab.
                        #[cfg(target_os = "linux")]
                        {
                            let asked = a.with(id, |t| t.opener_asked.take()).flatten().map(|i| i.elapsed() < Duration::from_secs(1)).unwrap_or(false);
                            let plain = nd.navigation_action().map(|n| n.mouse_button() == 2 || n.modifiers() & gtk4::gdk::ModifierType::CONTROL_MASK.bits() != 0).unwrap_or(false);
                            if asked && !plain && a.real_popups(id) {
                                return false;
                            }
                        }
                        d.ignore();
                        // Block list: a form for a new tab (its fields may be in the address).
                        if a.listed_stop(id, &u, sends(nd), true) {
                            return true;
                        }
                        let opener = wv.uri().map(|s| s.to_string()).unwrap_or_default();
                        a.popup(id, &opener, u);
                        return true;
                    }
                }
            }
            // 2: never send a form again by Back, Forward, Reload or waking, unless asked.
            if t == PolicyDecisionType::NavigationAction {
                if let Some(a) = me.upgrade() {
                    a.with(id, |x| x.nav_at = Some(Instant::now()));
                    let to = d
                        .downcast_ref::<webkit6::NavigationPolicyDecision>()
                        .and_then(|n| n.navigation_action())
                        .and_then(|n| n.request())
                        .and_then(|q| q.uri());
                    // Local New Tab home page quick actions (never callable from web pages).
                    if let Some(u) = to.as_ref() {
                        let from = wv.uri().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                        if u.starts_with("lite-action://") {
                            d.ignore();
                            if crate::home::is_home_url(&from) {
                                match u.trim() {
                                    "lite-action://open-file" => crate::ui::open_file_dialog(&a),
                                    "lite-action://split-preset" => crate::ui::open_split_preset(&a),
                                    "lite-action://incognito" => crate::ui::launch_incognito(),
                                    "lite-action://history" => if crate::history::enabled() { crate::ui::history_window(&a) },
                                    s if s.starts_with("lite-action://split-open/") => {
                                        let id = &s["lite-action://split-open/".len()..];
                                        let id = glib::Uri::unescape_string(id, None).map(|x| x.to_string()).unwrap_or_else(|| id.to_string());
                                        crate::ui::open_split_by_id(&a, &id);
                                    }
                                    s if s.starts_with("lite-action://split-delete/") => {
                                        let id = &s["lite-action://split-delete/".len()..];
                                        let id = glib::Uri::unescape_string(id, None).map(|x| x.to_string()).unwrap_or_else(|| id.to_string());
                                        crate::bookmarks::remove_split_preset(&id);
                                        crate::ui::push_home_update(&a);
                                    }
                                    s if s.starts_with("lite-action://split-rename/") => {
                                        let rest = &s["lite-action://split-rename/".len()..];
                                        let (raw_id, qs) = rest.split_once('?').unwrap_or((rest, ""));
                                        let id = glib::Uri::unescape_string(raw_id, None).map(|x| x.to_string()).unwrap_or_else(|| raw_id.to_string());
                                        let mut name = String::new();
                                        for part in qs.split('&') {
                                            if let Some(("name", v)) = part.split_once('=') {
                                                name = glib::Uri::unescape_string(&v.replace('+', " "), None)
                                                    .map(|x| x.to_string())
                                                    .unwrap_or_else(|| v.to_string());
                                            }
                                        }
                                        crate::bookmarks::rename_split_preset(&id, &name);
                                        crate::ui::push_home_update(&a);
                                    }
                                    "lite-action://split-reset" => {
                                        crate::bookmarks::reset_split_presets();
                                        crate::ui::push_home_update(&a);
                                    }
                                    s if s.starts_with("lite-action://suggest?") => {
                                        let qs = &s["lite-action://suggest?".len()..];
                                        let mut q = String::new();
                                        for part in qs.split('&') {
                                            if let Some(("q", v)) = part.split_once('=') {
                                                q = glib::Uri::unescape_string(&v.replace('+', " "), None)
                                                    .map(|x| x.to_string())
                                                    .unwrap_or_else(|| v.to_string());
                                            }
                                        }
                                        crate::home::fetch_suggestions_async(&wv, q);
                                    }
                                    s if s.starts_with("lite-action://split-add?") => {
                                        let qs = &s["lite-action://split-add?".len()..];
                                        let (mut name, mut left, mut right) = (String::new(), String::new(), String::new());
                                        for part in qs.split('&') {
                                            if let Some((k, v)) = part.split_once('=') {
                                                let decoded = glib::Uri::unescape_string(&v.replace('+', " "), None)
                                                    .map(|x| x.to_string())
                                                    .unwrap_or_else(|| v.to_string());
                                                match k {
                                                    "name" => name = decoded,
                                                    "left" => left = decoded,
                                                    "right" => right = decoded,
                                                    _ => {}
                                                }
                                            }
                                        }
                                        let l_url = crate::ui::to_url(&left);
                                        let r_url = crate::ui::to_url(&right);
                                        let added = crate::bookmarks::add_split_preset(&name, &l_url, &r_url);
                                        crate::ui::push_home_update(&a);
                                        // Tell Home whether it was kept: it clears the form only on success.
                                        let msg = serde_json::to_string(added.as_ref().err().map(|e| e.message()).unwrap_or("")).unwrap_or_else(|_| "\"\"".into());
                                        let js = format!("window.liteHome && window.liteHome.splitAdded({}, {msg});", added.is_ok());
                                        wv.evaluate_javascript(&js, None, None, None::<&gtk4::gio::Cancellable>, |_| {});
                                    }
                                    _ => {}
                                }
                            }
                            return true;
                        }
                        if crate::home::is_home_url(&from) {
                            if let Some(words) = crate::history::search_words_of(u) {
                                crate::history::search(&words);
                            }
                            if let Some(player) = crate::localmedia::maybe_serve_file_uri(u) {
                                d.ignore();
                                let wv2 = wv.clone();
                                glib::idle_add_local_once(crate::control::g0("tabs.rs:localmedia", move || {
                                    wv2.load_uri(&player);
                                }));
                                return true;
                            }
                        }
                    }
                    // prod5 (fault 6, LITE_FILE_GUARD): a web page may not take its tab to
                    // a local file (file:), whatever WebKit itself would allow.
                    if let Some(u) = to.as_ref() {
                        let from = wv.uri().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                        if u.trim().to_ascii_lowercase().starts_with("file:")
                            && (from.starts_with("http:") || from.starts_with("https:")) {
                            a.note(format!("tab {id}: a web page tried to open a local file; refused"));
                            d.ignore();
                            return true;
                        }
                    }
                    // Block list (signed.rs): asked for every page and frame, and again for each
                    // redirect, before the request goes out.
                    if let (Some(u), Some(nd)) = (to.as_ref(), d.downcast_ref::<webkit6::NavigationPolicyDecision>()) {
                        let link = nd.navigation_action().map(|n| n.navigation_type() == webkit6::NavigationType::LinkClicked).unwrap_or(false);
                        #[cfg(target_os = "linux")]
                        if a.popup_listed(id, u, nd.navigation_action().map(|n| n.is_user_gesture() || n.is_redirect()).unwrap_or(false)) {
                            d.ignore();
                            return true;
                        }
                        if a.with(id, |t| t.signin.is_some()).unwrap_or(false) {
                            if let Some(dom) = crate::signed::signin_provider(u) {
                                a.record_provider_signin(&dom);
                            }
                        }
                        if a.listed_stop(id, u, sends(nd), link) {
                            d.ignore();
                            return true;
                        }
                    }
                    // A link to an address of the other store (signed.rs): asked before any
                    // request goes out. Other ways there are caught when the load starts.
                    if let Some(u) = to.as_ref().filter(|u| a.wrong_store(id, u)) {
                        let link = d.downcast_ref::<webkit6::NavigationPolicyDecision>().and_then(|n| n.navigation_action()).map(|n| n.navigation_type() == webkit6::NavigationType::LinkClicked).unwrap_or(false);
                        if link {
                            d.ignore();
                            a.other_store(id, u.to_string());
                            return true;
                        }
                    }
                    if let Some(u) = to {
                        a.thaw_site(id, &u);
                        // Mac: WebKit asks here, once per page, whether the page's scripts
                        // may run, so the address's mode has to be in place now.
                        #[cfg(target_os = "macos")]
                        if d.is_main_frame() {
                            a.apply_mode(id, &u);
                        }
                        // fix3: a frame lite's filter will refuse shows in `net` as blocked.
                        if a.blocking(id, &a.with(id, |t| t.uri.clone()).unwrap_or_default()) != Block::Nothing {
                            crate::netlog::nav_asked(id, wv, &u);
                        }
                    }
                }
                if let (Some(a), Some(nd)) = (me.upgrade(), d.downcast_ref::<webkit6::NavigationPolicyDecision>()) {
                    if a.set.post_guard {
                        if let Some(act) = nd.navigation_action() {
                            let ty = act.navigation_type();
                            let req = act.request();
                            let post = req.as_ref().and_then(|r| r.http_method()).map(|m| m.eq_ignore_ascii_case("POST")).unwrap_or(false);
                            let resend = ty == webkit6::NavigationType::FormResubmitted
                                || (post && matches!(ty, webkit6::NavigationType::BackForward | webkit6::NavigationType::Reload));
                            if resend {
                                let ok = a.with(id, |x| std::mem::take(&mut x.confirm_post)).unwrap_or(false);
                                // Round 3: a form the page sent on its own, in a tab nobody
                                // acted on, is not sent again either: the address is loaded
                                // again by GET instead, as when it was first opened.
                                let untouched = a.with(id, |x| !x.marks_count(a.set.mark_rule)).unwrap_or(false);
                                if !ok && untouched {
                                    let u = req.and_then(|r| r.uri()).map(|s| s.to_string()).unwrap_or_default();
                                    d.ignore();
                                    a.note(format!("tab {id}: untouched form answer; loading {} again by GET", u.chars().take(100).collect::<String>()));
                                    let w = wv.clone();
                                    glib::idle_add_local_once(crate::control::g0("tabs.rs:2583", move || w.load_uri(&u)));
                                    return true;
                                }
                                if !ok {
                                    let u = req.and_then(|r| r.uri()).map(|s| s.to_string()).unwrap_or_default();
                                    d.ignore();
                                    a.post_refused(id, u);
                                    return true;
                                }
                            }
                        }
                    }
                }
            }
            false
        });
    }

    // ------------------------------------------------------------------ placement (A1)

    /// Start the next queued placement if none is running.
    fn next_placement(&self) {
        if self.placing.borrow().is_some() {
            return;
        }
        // Round 3: a Light tab waits until the Light filter is built (only at start-up
        // or just after the filter changed); `build_light` starts the queue again.
        // Round 7: with LITE_TRACKERS=on, the first pages wait for the tracker filter.
        // fix2: the frames-only filter (LITE_FRAME_BLOCK) does not hold tabs back: while
        // they waited, WebKit started the first tab's web process outside its cgroup (it
        // was never placed, so it could not sleep). It is added to open tabs when ready
        // (build_trackers); a tracker frame in those first ~50 ms is still not read
        // (frames.rs refuses frames from tracker hosts).
        // Only LITE_TRACKERS=on, said outright, holds the first pages back until it is built.
        if std::env::var("LITE_TRACKERS").as_deref() == Ok("on") && self.trackers.borrow().is_none() && !self.queue.borrow().is_empty() {
            self.build_trackers();
            if self.trackers_building.get() {
                return;
            }
        }
        if let Some(&front) = self.queue.borrow().front() {
            let wants_light = self.modes.borrow().for_uri(&self.pending_uri(front)) == Mode::Light;
            if wants_light && self.light.borrow().is_none() {
                self.build_light();
                if self.light_building.get() {
                    return;
                }
            }
        }
        let Some(id) = self.queue.borrow_mut().pop_front() else { return };
        // Filter may have been built after the view was made.
        let target = self.pending_uri(id);
        self.thaw_site(id, &target);
        self.apply_mode(id, &target);
        let Some((view, load)) = self.with(id, |t| (t.view.clone(), t.pending.take())) else {
            return self.next_placement();
        };
        let (Some(view), Some(load)) = (view, load) else { return self.next_placement() };
        let mut placed = false;
        if let Some(cg) = &self.cg {
            if let Ok(dir) = cg.make_tab(id) {
                let before = web_pids(cg);
                if cg.enter(&dir).is_ok() {
                    *self.placing.borrow_mut() = Some(Placing { id, dir, before, started: Instant::now() });
                    placed = true;
                }
            }
        }
        // Tests: LITE_TEST_NO_START=N leaves out the load when a tab that has slept is woken (its first N tries).
        let skip = match std::env::var("LITE_TEST_NO_START").as_deref() {
            Ok("1") => self.with(id, |t| t.counts[1] > 0 && !t.start_retry).unwrap_or(false),
            Ok("2") => self.with(id, |t| t.counts[1] > 0).unwrap_or(false),
            _ => false,
        };
        // The load call is what makes WebKit start the web process.
        match load {
            _ if skip => self.note(format!("tab {id}: TEST, load left out")),
            Load::Uri(u) => view.load_uri(&u),
            Load::Restore(s) => {
                view.restore_session_state(&s);
                if let Some(item) = view.back_forward_list().and_then(|l| l.current_item()) {
                    view.go_to_back_forward_list_item(&item);
                } else {
                    let u = self.with(id, |t| t.uri.clone()).unwrap_or_default();
                    view.load_uri(&u);
                }
            }
        }
        // 1: a script answer proves WebKit is connected to the new process even when the
        // load itself is refused (no load event then).
        if !skip {
            let me = self.me.clone();
            let v2 = view.clone();
            view.evaluate_javascript("1", Some(WORLD), None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:2675", move |r| {
                if let (Some(a), true) = (me.upgrade(), r.is_ok()) {
                    a.mark_connected(id, &v2);
                }
            }));
        }
        if !placed {
            return self.next_placement();
        }
        // Check every 5 ms until the new web process is in the tab cgroup (30-55 ms in
        // the A1 spike), then move the UI process back to main/.
        let me = self.me.clone();
        glib::timeout_add_local(Duration::from_millis(5), crate::control::gm("tabs.rs:2687", move || {
            let Some(a) = me.upgrade() else { return glib::ControlFlow::Break };
            if a.placement_tick() {
                glib::ControlFlow::Continue
            } else {
                a.next_placement();
                glib::ControlFlow::Break
            }
        }));
    }

    /// Returns true while still waiting.
    fn placement_tick(&self) -> bool {
        // prod5 (fault 1): no unwrap: a placement cleared by another path (tab closed
        // meanwhile) just ends this timer.
        let Some(cg) = self.cg.as_ref() else { return false };
        let Some((id, dir, started, before)) = self.placing.borrow().as_ref().map(|p| (p.id, p.dir.clone(), p.started, p.before.clone())) else {
            return false;
        };
        let here: Vec<i32> = cg.procs(&dir).into_iter().filter(|p| is_web(*p)).collect();
        let new: Vec<i32> = here.iter().copied().filter(|p| !before.contains(p)).collect();
        let timed_out = started.elapsed() > Duration::from_secs(3);
        if new.is_empty() && !timed_out {
            return true;
        }
        let _ = cg.leave();
        self.placing.borrow_mut().take();
        // Helpers that must not be frozen with a tab go back to main/.
        for p in cg.procs(&dir) {
            let c = crate::cgroup::comm(p);
            if c.starts_with("WebKitNetwork") || c.starts_with("WebKitGPU") {
                let _ = cg.move_pid(p, &cg.main());
                self.note(format!("tab {id}: moved {c} out of the tab cgroup"));
            }
        }
        // Confirmed only if exactly one new web process was born here, and no other
        // web process from before is sitting in this cgroup.
        let others = here.len() - new.len();
        if new.is_empty() {
            // WebKit started no process for this page: say what there was instead.
            let v = self.with(id, |t| t.view.clone()).flatten();
            let seen: Vec<String> = web_pids(cg)
                .iter()
                .map(|p| format!("{p} in {:?}", cg.dir_of(*p).and_then(|d| d.file_name().map(|f| f.to_string_lossy().to_string())).unwrap_or_default()))
                .collect();
            self.note(format!(
                "tab {id}: no new web process after 3 s; loading {:?}, address {:?}, connected {:?}, processes {seen:?}",
                v.as_ref().map(|v| v.is_loading()),
                v.as_ref().and_then(|v| v.uri()).map(|u| u.chars().take(80).collect::<String>()),
                self.with(id, |t| t.connected)
            ));
        }
        raise_web_oom(cg);
        let ok = new.len() == 1 && others == 0;
        let uri = self.with(id, |t| t.uri.clone()).unwrap_or_default();
        self.with(id, |t| {
            t.confirmed = ok;
            t.web_pids = new.clone();
            t.place_site = site(&uri);
        });
        self.note(format!(
            "tab {id}: placed in {} ms, new web pids {:?}, others {others}, confirmed {ok}",
            started.elapsed().as_millis(),
            new
        ));
        if new.is_empty() && !setting("LITE_NO_RETRY", false) && !self.with(id, |t| t.connected).unwrap_or(true) {
            self.start_again(id);
        }
        false
    }

    /// WebKit started no process for tab `id` and no page arrived: seen once, when a
    /// sleeping tab was woken, and `tab N` never replied. Try its address once more; if
    /// that fails too, say so instead of waiting for ever.
    fn start_again(&self, id: u32) {
        if self.with(id, |t| std::mem::replace(&mut t.start_retry, true)).unwrap_or(true) {
            self.note(format!("tab {id}: the page did not start, twice"));
            return self.switch_done(id, Some("the page did not start; try litectl reload"));
        }
        let u = self.with(id, |t| t.uri.clone()).unwrap_or_default();
        if u.is_empty() {
            return self.switch_done(id, Some("the page did not start; open its address again"));
        }
        self.note(format!("tab {id}: the page did not start; trying once more"));
        self.with(id, |t| t.pending = Some(Load::Uri(u)));
        self.queue.borrow_mut().push_back(id);
    }

    // ------------------------------------------------------------------ freeze / sleep

    /// Start freezing tab `id`. The wait for "frozen 1" and the reclaim run on a worker
    /// thread; the answer comes back as Msg::Frozen.
    fn freeze(&self, id: u32) {
        if self.tied_id(id) {
            return;
        }
        if self.with(id, |t| t.no_freeze).unwrap_or(true) {
            return self.sleep(id);
        }
        if self.site_open_elsewhere(id) {
            return self.freeze_if_no_worker(id);
        }
        self.freeze_go(id);
    }

    fn freeze_go(&self, id: u32) {
        if self.set.freeze_ping {
            return self.freeze_checked(id);
        }
        self.freeze_now(id);
    }

    /// Is another awake tab on the same site as tab `id`?
    fn site_open_elsewhere(&self, id: u32) -> bool {
        let Some(here) = self.with(id, |t| site(&t.uri)).filter(|h| !h.is_empty()) else { return false };
        self.tabs.borrow().iter().any(|t| t.id != id && t.state == State::Awake && site(&t.uri) == here)
    }

    /// WebKit runs a site's background (service) worker in one tab's process, and every
    /// page of that site waits for it. With that tab frozen, another tab could not open
    /// the site at all (25 s and more). So a hidden tab whose site is also open in an
    /// awake tab is frozen only if the site has no worker; with one it sleeps instead (a
    /// form answer stays awake). No answer: nothing is done until the next pass.
    fn freeze_if_no_worker(&self, id: u32) {
        let Some(v) = self.view_of(id) else { return };
        if self.with(id, |t| std::mem::replace(&mut t.worker_asked, true)).unwrap_or(true) {
            return;
        }
        let gen = self.with(id, |t| t.nav_gen);
        let me = self.me.clone();
        v.call_async_javascript_function(
            "if(!navigator.serviceWorker)return 0;return (await navigator.serviceWorker.getRegistrations()).length",
            None,
            Some(WORLD),
            None,
            None::<&gio::Cancellable>,
            crate::control::gjs("tabs.rs:2813", move |r| {
                let Some(a) = me.upgrade() else { return };
                a.with(id, |t| t.worker_asked = false);
                let hidden = a.current.get() != Some(id);
                let same = a.with(id, |t| t.nav_gen) == gen && a.with(id, |t| t.state) == Some(State::Awake);
                // A page where workers are not allowed answers with an error: no worker.
                let n = r.map(|x| x.to_double()).unwrap_or(0.0);
                if !hidden || !same {
                    return;
                }
                if n > 0.0 {
                    if !a.with(id, |t| t.post || t.playing || t.agent).unwrap_or(true) {
                        a.note(format!("tab {id}: its site is open in another tab and has a background worker; sleeping, not freezing"));
                        a.sleep(id);
                    }
                } else {
                    a.freeze_go(id);
                }
            }),
        );
    }

    /// A tab is about to open `uri`: wake the frozen tabs of that site first (see above).
    fn thaw_site(&self, id: u32, uri: &str) {
        let to = site(uri);
        if to.is_empty() {
            return;
        }
        let ids: Vec<u32> = self.tabs.borrow().iter().filter(|t| t.id != id && t.state == State::Frozen && site(&t.uri) == to).map(|t| t.id).collect();
        for f in ids {
            self.note(format!("tab {f}: thawed, because tab {id} opens the same site"));
            self.thaw(f);
        }
    }

/// Synthetic ID representing the Split View secondary WebView during sweep/recheck pings.
const SPLIT_PING_ID: u32 = u32::MAX - 1;

/// Awake, connected tabs other than `id`, with their views (to be pinged).
    fn others_awake(&self, id: u32) -> Vec<(u32, WebView)> {
        let mut out: Vec<(u32, WebView)> = self
            .tabs
            .borrow()
            .iter()
            .filter(|t| t.id != id && t.state == State::Awake && t.connected)
            .filter_map(|t| t.view.clone().map(|v| (t.id, v)))
            .collect();
        if id != Self::SPLIT_PING_ID {
            if let Some(sv) = crate::ui::split_web_view() {
                out.push((Self::SPLIT_PING_ID, sv));
            }
        }
        out
    }

    /// Ask every tab in `asks` to run "1"; call `done` with the ids that answered
    /// within `ms` milliseconds (or as soon as all have answered).
    fn ping(&self, asks: Vec<(u32, WebView)>, ms: u64, done: impl FnOnce(Vec<u32>) + 'static) {
        let answered: Rc<RefCell<Vec<u32>>> = Rc::new(RefCell::new(vec![]));
        let done: Rc<RefCell<Option<Box<dyn FnOnce(Vec<u32>)>>>> = Rc::new(RefCell::new(Some(Box::new(done))));
        let n = asks.len();
        if n == 0 {
            if let Some(f) = done.borrow_mut().take() {
                f(vec![]);
            }
            return;
        }
        for (tid, v) in asks {
            let answered = answered.clone();
            let done = done.clone();
            v.evaluate_javascript("1", Some(WORLD), None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:2879", move |r| {
                // Tests only (test_prod9_abort CBPANIC=1): a panic in this callback, the place
                // of tester 6's abort, to show the guard catches it.
                if std::env::var("LITE_TEST_CB_PANIC").as_deref() == Ok("ping") {
                    panic!("test panic in ping's script callback (LITE_TEST_CB_PANIC)");
                }
                // prod9 (tester 6 item 1): no RefCell borrow is held while `done` runs.
                // Before, `f(answered.borrow().clone())` kept `answered` borrowed for the
                // whole of `done` (the temporary lives to the end of the statement); a
                // late answer of this same ping delivered while `done` ran (WebKit
                // flushes replies when a web process goes) then hit `borrow_mut` and
                // panicked inside a C callback, which aborts the browser.
                if r.is_ok() {
                    if let Ok(mut a) = answered.try_borrow_mut() {
                        a.push(tid);
                    }
                }
                let all = answered.try_borrow().map(|a| a.len() == n).unwrap_or(false);
                if all {
                    let f = done.try_borrow_mut().ok().and_then(|mut d| d.take());
                    if let Some(f) = f {
                        let got = answered.borrow().clone();
                        f(got);
                    }
                }
            }));
        }
        glib::timeout_add_local_once(Duration::from_millis(ms), crate::control::g0("tabs.rs:2891", move || {
            let f = done.try_borrow_mut().ok().and_then(|mut d| d.take());
            if let Some(f) = f {
                let got = answered.borrow().clone();
                f(got);
            }
        }));
    }

    /// Round 5 (#113): freeze with a check that no other tab stops with it.
    fn freeze_checked(&self, id: u32) {
        if self.with(id, |t| t.freeze_pending).unwrap_or(true) {
            return;
        }
        self.with(id, |t| t.freeze_pending = true);
        let asks = self.others_awake(id);
        let me = self.me.clone();
        self.ping(asks, 300, move |before| {
            let Some(a) = me.upgrade() else { return };
            a.with(id, |t| t.freeze_pending = false);
            // Still a candidate? (not shown now, still awake, still confirmed)
            let ok = a
                .with(id, |t| t.state == State::Awake && t.confirmed && !t.no_freeze)
                .unwrap_or(false)
                && a.current.get() != Some(id)
                && !a.nav_elsewhere(id);
            if !ok {
                return;
            }
            a.freeze_now(id);
            let Some(gen) = a.with(id, |t| t.freeze_gen) else { return };
            if a.with(id, |t| t.state) != Some(State::Frozen) {
                return;
            }
            let me2 = a.me.clone();
            glib::timeout_add_local_once(Duration::from_millis(freeze_ping_ms()), crate::control::g0("tabs.rs:2925", move || {
                let Some(a) = me2.upgrade() else { return };
                let asks: Vec<(u32, WebView)> =
                    a.others_awake(id).into_iter().filter(|(t, _)| before.contains(t)).collect();
                let me3 = a.me.clone();
                a.ping(asks.clone(), 100, move |after| {
                    let Some(a) = me3.upgrade() else { return };
                    let stopped: Vec<u32> = asks.iter().map(|(t, _)| *t).filter(|t| !after.contains(t)).collect();
                    if stopped.is_empty() {
                        return;
                    }
                    let still = a.with(id, |t| t.state == State::Frozen && t.freeze_gen == gen).unwrap_or(false);
                    if still {
                        a.thaw(id);
                    }
                    if !a.set.freeze_recheck {
                        a.blame_freeze(id, &stopped);
                        return;
                    }
                    // Round 6 (#132): a busy page can miss a ping too. Blame the freeze only
                    // if the silent tab(s) answer twice running now that this tab is thawed.
                    let me4 = a.me.clone();
                    a.recheck(stopped.clone(), move |back| {
                        let Some(a) = me4.upgrade() else { return };
                        if back.is_empty() {
                            a.note(format!(
                                "tab {id}: tab(s) {stopped:?} missed a ping while it was frozen but not after thawing (busy page?); not blamed"
                            ));
                            a.refresh_label(id);
                            return;
                        }
                        // Freezing a group can only stop another tab through a process in
                        // that group: one that is not this tab's own, or one the silent tab uses.
                        if !a.foreign_in_group(id, &back) {
                            a.note(format!(
                                "tab {id}: tab(s) {back:?} missed a ping while it was frozen, but its group holds only its own processes; not blamed"
                            ));
                            return;
                        }
                        a.blame_freeze(id, &back);
                    });
                });
            }));
        });
    }

    /// Mark tab `id` do-not-freeze: freezing it stopped `stopped`.
    fn blame_freeze(&self, id: u32, stopped: &[u32]) {
        self.with(id, |t| {
            t.no_freeze = true;
            t.confirmed = false;
        });
        let until = if self.set.freeze_recheck { " until its next page load" } else { "" };
        self.note(format!(
            "tab {id}: freezing it stopped tab(s) {stopped:?}; thawed, marked do-not-freeze{until}, its group will not be killed"
        ));
        self.refresh_label(id);
    }

    /// Round 6 (#132): does tab `id`'s cgroup hold a web process that is not its own, or
    /// one that a tab in `others` uses?
    fn foreign_in_group(&self, id: u32, others: &[u32]) -> bool {
        let Some(cg) = self.cg.clone() else { return true };
        let me_pid = std::process::id() as i32;
        let own = self.with(id, |t| t.web_pids.clone()).unwrap_or_default();
        let theirs: Vec<i32> = self
            .tabs
            .borrow()
            .iter()
            .filter(|t| others.contains(&t.id))
            .flat_map(|t| t.web_pids.clone())
            .collect();
        cg.procs(&cg.tab_dir(id))
            .into_iter()
            .filter(|p| *p != me_pid && is_web(*p))
            .any(|p| !own.contains(&p) || theirs.contains(&p))
    }

    /// Round 6 (#132): ping `ids` twice in a row (400 ms each); `done` gets the ids that
    /// answered both times.
    fn recheck(&self, ids: Vec<u32>, done: impl FnOnce(Vec<u32>) + 'static) {
        let views = |a: &Self, ids: &[u32]| -> Vec<(u32, WebView)> {
            let mut out: Vec<(u32, WebView)> = a
                .tabs
                .borrow()
                .iter()
                .filter(|t| ids.contains(&t.id) && t.state == State::Awake && t.connected)
                .filter_map(|t| t.view.clone().map(|v| (t.id, v)))
                .collect();
            if ids.contains(&Self::SPLIT_PING_ID) {
                if let Some(sv) = crate::ui::split_web_view() {
                    out.push((Self::SPLIT_PING_ID, sv));
                }
            }
            out
        };
        let first = views(self, &ids);
        if first.is_empty() {
            return done(vec![]);
        }
        let me = self.me.clone();
        self.ping(first, 400, move |one| {
            let Some(a) = me.upgrade() else { return };
            if one.is_empty() {
                return done(vec![]);
            }
            let second = views(&a, &one);
            a.ping(second, 400, done);
        });
    }

    fn freeze_now(&self, id: u32) {
        if self.tied_id(id) {
            return; // a pop-up opened while the other tabs were being asked
        }
        let Some(cg) = self.cg.clone() else { return };
        let dir = cg.tab_dir(id);
        if cg.procs(&dir).contains(&(std::process::id() as i32)) {
            return; // UI process is placing into this cgroup right now
        }
        let gen = self.with(id, |t| {
            t.freeze_gen += 1;
            t.state = State::Frozen;
            t.frozen_at = Some(Instant::now());
            t.counts[0] += 1;
            t.freeze_gen
        });
        let Some(gen) = gen else { return };
        if cg.freeze(&dir, true).is_err() {
            return self.sleep(id);
        }
        self.refresh_label(id);
        let inbox = self.inbox.borrow().clone();
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let mut ok = false;
            while t0.elapsed() < Duration::from_millis(1000) {
                if cg.is_frozen(&dir) {
                    ok = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let r0 = Instant::now();
            if ok {
                let _ = Cg::reclaim(&dir, 2 << 30);
            }
            if let Some(i) = inbox {
                i.send(Msg::Frozen { id, gen, ok, reclaim_ms: r0.elapsed().as_millis() as u64 });
            }
        });
    }

    /// Worker thread finished freezing. Double-check the page really stopped: a
    /// frozen page must NOT answer a script call. If it answers within 400 ms its
    /// process is elsewhere, so un-freeze and sleep it instead.
    pub fn frozen_result(&self, id: u32, gen: u64, ok: bool, reclaim_ms: u64) {
        let still = self.with(id, |t| t.state == State::Frozen && t.freeze_gen == gen).unwrap_or(false);
        if !still {
            return;
        }
        if !ok {
            self.note(format!("tab {id}: cgroup.events never said frozen 1; sleeping instead"));
            self.with(id, |t| t.confirmed = false);
            return self.sleep(id);
        }
        self.note(format!("tab {id}: frozen, reclaim {reclaim_ms} ms"));
        let Some(v) = self.view_of(id) else { return };
        let answered = Rc::new(Cell::new(false));
        let ans = answered.clone();
        v.evaluate_javascript("1", Some(WORLD), None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:3085", move |_| ans.set(true)));
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_millis(400), crate::control::g0("tabs.rs:3087", move || {
            let Some(a) = me.upgrade() else { return };
            let still = a.with(id, |t| t.state == State::Frozen && t.freeze_gen == gen).unwrap_or(false);
            if still && answered.get() {
                a.note(format!("tab {id}: page answered while frozen - its process is not in its cgroup; sleeping"));
                a.with(id, |t| t.confirmed = false);
                a.sleep(id);
            }
        }));
    }

    fn thaw(&self, id: u32) {
        if let Some(cg) = &self.cg {
            let _ = cg.freeze(&cg.tab_dir(id), false);
        }
        self.with(id, |t| {
            t.state = State::Awake;
            t.freeze_gen += 1;
        });
        self.refresh_label(id);
    }

    /// Mac: WebKit is only asked to end a page's process. Say so if it is still there 3 s
    /// later (it goes on counting in lite's memory figure until it ends).
    #[cfg(target_os = "macos")]
    fn check_ended(&self, id: u32, pid: Option<i32>) {
        let Some(pid) = pid else { return };
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_secs(3), crate::control::g0("tabs.rs check_ended", move || {
            if let (Some(a), true) = (me.upgrade(), crate::wk::still_there(pid)) {
                a.note(format!("tab {id}: asleep or closed, but its page process {pid} did not end; its memory is still in use"));
            }
        }));
    }

    /// Save the session state and kill the tab's web process.
    pub fn sleep(&self, id: u32) {
        // A pop-up and its opener share a process and wait on each other: both stay awake.
        if self.tied_id(id) {
            return;
        }
        let Some((v, state, connected)) = self.with(id, |t| (t.view.clone(), t.state, t.connected)) else { return };
        // 1: a process that is still starting is never killed; the next pass tries again.
        if self.set.safe_close && v.is_some() && !connected {
            return;
        }
        // prod6 (priority 1): and only once every web process placed for this tab has
        // shown it is fully started (end_ok); otherwise ask again shortly.
        if v.is_some() {
            if let Some(why) = self.end_blocked(id) {
                self.defer_sleep(id, &why);
                return;
            }
        }
        if state == State::Frozen {
            self.thaw(id);
        }
        if let Some(v) = v {
            let s = v.session_state();
            self.with(id, |t| {
                t.session = s;
                t.killing = true;
            });
            #[cfg(target_os = "macos")]
            self.check_ended(id, v.page_pid());
            v.terminate_web_process();
        }
        // Also kill anything left in the tab cgroup (an old process kept after a process
        // swap). Round 3: LITE_KILL_LEFTOVERS=off skips this, to test a suspicion that
        // WebKit may hand that old process to another tab of the same site (not shown).
        if self.set.kill_leftovers && !self.with(id, |t| t.no_freeze).unwrap_or(false) {
            self.clear_leftovers(id, "sleep");
        }
        let lbl = gtk4::Label::new(Some("Asleep - choose this tab to wake it"));
        self.with(id, |t| {
            t.defer_noted = false;
            t.view = None;
            t.state = State::Asleep;
            t.confirmed = false;
            t.web_pids.clear();
            t.nav_open = false;
            t.nav_at = None;
            t.counts[1] += 1;
            t.page.set_child(Some(&lbl));
        });
        self.refresh_label(id);
    }

    /// End the processes left in tab `id`'s cgroup (an old process kept after a process
    /// swap). Round 4: WebKit may hand such a process to another tab, so with
    /// LITE_LEFTOVER_CHECK on they are first moved to a cgroup of their own and frozen,
    /// and every other awake tab is asked to run a tiny script. If all answer, the
    /// leftovers are killed. A tab that does not answer within 400 ms is using one: the
    /// processes are thawed and moved into that tab's cgroup (or main/ if several tabs
    /// are stuck), never killed. Frozen tabs cannot be asked; see `freeze`.
    /// Is a tab other than `id` between two pages (for at most the last 30 s)?
    /// prod8 (LITE_NAV_NARROW): which of `pids` (tab `id`'s processes) a tab now between
    /// pages could be using: a process born after (or 500 ms before) that navigation
    /// started; the youngest web process born before it (WebKit's spare, which a
    /// navigation may take); and all of them when that tab is starting, has no start
    /// time, or is on or going to the same site as tab `id` (a related or same-site page
    /// may share a process). Anything else cannot be that navigation's process.
    fn nav_could_use(&self, id: u32, pids: &[i32]) -> Vec<i32> {
        let Some(cg) = self.cg.clone() else { return pids.to_vec() };
        let my_site = self.with(id, |t| site(&t.uri)).unwrap_or_default();
        let all = web_pids(&cg);
        let mut keep: Vec<i32> = vec![];
        let navs: Vec<(Option<u128>, bool)> = self.tabs.borrow().iter().filter(|t| {
            let ago = t.nav_at.map(|i| i.elapsed()).unwrap_or(Duration::MAX);
            t.id != id && t.view.is_some() && (!t.connected || ago < Duration::from_millis(700) || (t.nav_open && ago < Duration::from_secs(30)))
        }).map(|t| {
            let same = my_site.is_empty() || site(&t.uri) == my_site || t.last_go.as_deref().map(|g| site(g) == my_site).unwrap_or(false);
            (t.nav_at.filter(|_| t.connected).map(|i| i.elapsed().as_millis() + 500), same)
        }).collect();
        for (start, same) in navs {
            let Some(a) = start.filter(|_| !same) else { return pids.to_vec() };
            for p in pids {
                if (age_ms(*p) as u128) <= a && !keep.contains(p) {
                    keep.push(*p);
                }
            }
            // The spare at that moment: the youngest web process born before it started.
            if let Some(sp) = all.iter().copied().filter(|p| (age_ms(*p) as u128) > a).min_by_key(|p| age_ms(*p)) {
                if pids.contains(&sp) && !keep.contains(&sp) {
                    keep.push(sp);
                }
            }
        }
        keep
    }

    fn nav_elsewhere(&self, id: u32) -> bool {
        self.tabs.borrow().iter().any(|t| {
                let ago = t.nav_at.map(|i| i.elapsed()).unwrap_or(Duration::MAX);
                t.id != id && t.view.is_some() && (!t.connected || ago < Duration::from_millis(700) || (t.nav_open && ago < Duration::from_secs(30)))
            })
    }

    fn clear_leftovers(&self, id: u32, why: &str) {
        let Some(cg) = self.cg.clone() else { return };
        let dir = cg.tab_dir(id);
        if !dir.exists() {
            return;
        }
        let me_pid = std::process::id() as i32;
        let mut pids: Vec<i32> = cg.procs(&dir).into_iter().filter(|p| *p != me_pid).collect();
        if self.set.leftover_web {
            let other: Vec<i32> = pids.iter().copied().filter(|p| !is_web(*p)).collect();
            if !other.is_empty() {
                for p in &other {
                    let _ = cg.move_pid(*p, &cg.main());
                }
                let names: Vec<String> = other.iter().map(|p| format!("{p} {}", crate::cgroup::comm(*p))).collect();
                self.note(format!("tab {id}: {why}: not a web process, kept (moved to main): {}", names.join(", ")));
                pids.retain(|p| !other.contains(p));
            }
        }
        // prod6 (priority 1): a web process that is not fully started (too young, stopped,
        // or not yet running WebKit's threads) is never ended: kept in main/, the sweep
        // looks at it again later.
        if !pids.is_empty() {
            let young: Vec<(i32, String)> = pids.iter().copied().filter(|p| is_web(*p)).filter_map(|p| pid_unsettled(p).map(|w| (p, w))).collect();
            if !young.is_empty() {
                for (p, _) in &young {
                    let _ = cg.move_pid(*p, &cg.main());
                }
                self.note(format!("tab {id}: {why}: not fully started yet, kept (moved to main): {young:?}"));
                pids.retain(|p| !young.iter().any(|(y, _)| y == p));
                self.sweep_soon(3000, 0);
            }
        }
        if self.set.start_guard && !pids.is_empty() && self.tab_starting(id) {
            let own = self
                .closing_own
                .borrow()
                .clone()
                .or_else(|| self.with(id, |t| t.web_pids.clone()))
                .unwrap_or_default();
            let keep: Vec<i32> = pids.iter().copied().filter(|p| is_web(*p) && !own.contains(p)).collect();
            if !keep.is_empty() {
                for p in &keep {
                    let _ = cg.move_pid(*p, &cg.main());
                }
                self.note(format!("tab {id}: {why}: a tab is starting; kept web pids {keep:?} (moved to main)"));
                pids.retain(|p| !keep.contains(p));
            }
        }
        // Another tab is between two pages. Its next page may already be loading in one of
        // these, and no page answers for it yet, so the check below cannot see that. Keep
        // them; the sweep ends them once that page has arrived.
        if self.nav_elsewhere(id) && !pids.is_empty() {
            // prod8 (tester 5 item 3, LITE_NAV_NARROW): keep only what such a navigation
            // could be using (see `nav_could_use`); the rest goes on to the usual check
            // below (freeze, every awake tab must answer), which itself keeps a process
            // when a tab does not answer. Before, all were kept and piled up in main/
            // (103 times in 10 minutes with 5 clients; leftovers median 6).
            let keep = { self.nav_could_use(id, &pids) };
            if !keep.is_empty() {
                for p in &keep {
                    let _ = cg.move_pid(*p, &cg.main());
                }
                self.note(format!("tab {id}: {why}: another tab is between pages; kept {keep:?} (moved to main)"));
                self.sweep_soon(800, 0);
            }
            pids.retain(|p| !keep.contains(p));
            if pids.is_empty() {
                return;
            }
        }
        if pids.is_empty() {
            return;
        }
        let names: Vec<String> = pids.iter().filter(|p| is_web(**p)).map(|p| p.to_string()).collect();
        if !self.set.leftover_check {
            self.note(format!("tab {id}: {why}: killing leftovers, web pids [{}]", names.join(",")));
            cg.kill(&dir);
            return;
        }
        let n = self.probe_seq.get() + 1;
        self.probe_seq.set(n);
        let pdir = cg.root.join(format!("tprobe{n}"));
        if std::fs::create_dir(&pdir).is_err() {
            self.note(format!("tab {id}: {why}: leftover check could not start; leftovers kept"));
            return;
        }
        for p in &pids {
            let _ = cg.move_pid(*p, &pdir);
        }
        let _ = cg.freeze(&pdir, true);
        let me = self.me.clone();
        let why = why.to_string();
        self.when_frozen(pdir.clone(), move |frozen| {
            let Some(a) = me.upgrade() else { return };
            if frozen {
                return a.leftovers_ask(id, &why, names, pdir);
            }
            let Some(cg) = a.cg.clone() else { return };
            let _ = cg.freeze(&pdir, false);
            for p in cg.procs(&pdir) {
                let _ = cg.move_pid(p, &cg.main());
            }
            a.note(format!("tab {id}: {why}: [{}] did not freeze in time; kept (moved to main)", names.join(",")));
            std::thread::spawn(move || {
                let _ = cg.remove(&pdir);
            });
            a.sweep_soon(800, 0);
        });
    }

    /// Freezing is a request: the kernel needs a moment, and longer when the process is
    /// busy. A page asked before that can still answer, and then looks as if it did not use
    /// the process (its tab crashed when the process was ended). Calls `then(true)` once
    /// everything in `dir` is frozen, `then(false)` if that takes over 300 ms.
    fn when_frozen(&self, dir: std::path::PathBuf, then: impl FnOnce(bool) + 'static) {
        let Some(cg) = self.cg.clone() else { return then(false) };
        if cg.is_frozen(&dir) {
            return then(true);
        }
        let t0 = Instant::now();
        let mut then = Some(then);
        glib::timeout_add_local(Duration::from_millis(2), crate::control::gm("tabs.rs:3329", move || {
            let frozen = cg.is_frozen(&dir);
            if !frozen && t0.elapsed() < Duration::from_millis(300) {
                return glib::ControlFlow::Continue;
            }
            if let Some(f) = then.take() {
                f(frozen);
            }
            glib::ControlFlow::Break
        }));
    }

    /// Second half of `clear_leftovers`: the leftovers are frozen in `pdir`; end them only
    /// if every awake tab still answers.
    fn leftovers_ask(&self, id: u32, why: &str, names: Vec<String>, pdir: std::path::PathBuf) {
        let Some(cg) = self.cg.clone() else { return };
        let pdir0 = pdir.clone();
        // Awake tabs other than `id` that have a connected view.
        let asks: Vec<(u32, WebView)> = self
            .tabs
            .borrow()
            .iter()
            .filter(|t| t.id != id && t.state == State::Awake && t.connected)
            .filter_map(|t| t.view.clone().map(|v| (t.id, v)))
            .collect();
        let answered: Rc<RefCell<Vec<u32>>> = Rc::new(RefCell::new(vec![]));
        let done = Rc::new(Cell::new(false));
        let rechecked = Rc::new(Cell::new(false));
        let all: Vec<u32> = asks.iter().map(|(i, _)| *i).collect();
        let why = why.to_string();
        let finish = {
            let me = self.me.clone();
            let answered = answered.clone();
            let done = done.clone();
            let rechecked = rechecked.clone();
            move || {
                if done.replace(true) {
                    return;
                }
                let Some(a) = me.upgrade() else { return };
                let Some(cg) = a.cg.clone() else { return };
                let stuck: Vec<u32> = all.iter().copied().filter(|i| !answered.borrow().contains(i)).collect();
                if !stuck.is_empty() && a.set.freeze_recheck && !rechecked.get() {
                    // Round 6 (#132): thaw the leftovers and ask the silent tabs again. Only
                    // tabs that now answer twice running are using them. If none do, the
                    // leftovers are kept (moved to main/, never killed) and nobody is blamed.
                    rechecked.set(true);
                    let _ = cg.freeze(&pdir, false);
                    let me2 = a.me.clone();
                    let pdir2 = pdir.clone();
                    let why2 = why.clone();
                    let names2 = names.clone();
                    a.recheck(stuck.clone(), move |back| {
                        let Some(a) = me2.upgrade() else { return };
                        let Some(cg) = a.cg.clone() else { return };
                        let to = if back.len() == 1 { cg.tab_dir(back[0]) } else { cg.main() };
                        let to = if to.exists() { to } else { cg.main() };
                        for p in cg.procs(&pdir2) {
                            let _ = cg.move_pid(p, &to);
                        }
                        if back.is_empty() {
                            a.note(format!(
                                "tab {id}: {why2}: tab(s) {stuck:?} missed a ping but not after thawing leftovers [{}] (busy page?); kept in main, not blamed",
                                names2.join(",")
                            ));
                        } else {
                            a.note(format!(
                                "tab {id}: {why2}: leftovers [{}] in use by tab(s) {back:?}; kept, moved to {}",
                                names2.join(","),
                                to.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()
                            ));
                            if back.len() == 1 {
                                a.with(back[0], |t| t.confirmed = false);
                            }
                        }
                        let d2 = pdir2.clone();
                        std::thread::spawn(move || {
                            let _ = cg.remove(&d2);
                        });
                    });
                    return;
                }
                let left = cg.procs(&pdir);
                if setting("LITE_LOG_TIME", false) {
                    let n: Vec<String> = a.tabs.borrow().iter().map(|t| format!("{}:{:?} open {} at {:?} conn {}", t.id, t.state, t.nav_open, t.nav_at.map(|i| i.elapsed().as_millis()), t.connected)).collect();
                    a.note(format!("tab {id}: {why}: check done, tabs {n:?}"));
                }
                if stuck.is_empty() && a.nav_elsewhere(id) {
                    let _ = cg.freeze(&pdir, false);
                    for p in left {
                        let _ = cg.move_pid(p, &cg.main());
                    }
                    a.note(format!("tab {id}: {why}: another tab began to load meanwhile; kept [{}] (moved to main)", names.join(",")));
                    a.sweep_soon(800, 0);
                } else if stuck.is_empty() && left.iter().any(|p| is_web(*p) && pid_unsettled(*p).is_some()) {
                    // prod6: one is not fully started after all: keep them all.
                    let _ = cg.freeze(&pdir, false);
                    for p in left {
                        let _ = cg.move_pid(p, &cg.main());
                    }
                    a.note(format!("tab {id}: {why}: leftovers [{}] not fully started; kept (moved to main)", names.join(",")));
                    a.sweep_soon(3000, 0);
                } else if stuck.is_empty() {
                    a.note(format!("tab {id}: {why}: killed leftovers, web pids [{}]", names.join(",")));
                    cg.kill(&pdir);
                } else {
                    let to = if stuck.len() == 1 { cg.tab_dir(stuck[0]) } else { cg.main() };
                    let to = if to.exists() { to } else { cg.main() };
                    let _ = cg.freeze(&pdir, false);
                    for p in left {
                        let _ = cg.move_pid(p, &to);
                    }
                    a.note(format!(
                        "tab {id}: {why}: leftovers [{}] in use by tab(s) {stuck:?}; kept, moved to {}",
                        names.join(","),
                        to.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()
                    ));
                    if stuck.len() == 1 {
                        a.with(stuck[0], |t| t.confirmed = false);
                    }
                }
                // Remove the empty check cgroup off the UI thread (it waits for exits).
                let c2 = cg.clone();
                let d2 = pdir.clone();
                std::thread::spawn(move || {
                    let _ = c2.remove(&d2);
                });
            }
        };
        let finish = Rc::new(finish);
        if asks.is_empty() {
            finish();
            return;
        }
        let left = Rc::new(Cell::new(asks.len()));
        let dbg = setting("LITE_LOG_TIME", false);
        let t0 = Instant::now();
        if dbg {
            self.note(format!("DBG tab {id}: check of {:?} in {:?}, frozen at once: {}", cg.procs(&pdir0), pdir0.file_name(), cg.is_frozen(&pdir0)));
        }
        for (tid, v) in asks {
            let answered = answered.clone();
            let left = left.clone();
            let f = finish.clone();
            let (cg3, pd3, me3) = (cg.clone(), pdir0.clone(), self.me.clone());
            v.evaluate_javascript("1", Some(WORLD), None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:3474", move |r| {
                if dbg {
                    if let Some(a) = me3.upgrade() {
                        a.note(format!("DBG tab {id}: tab {tid} answered {:?} after {:.1} ms; in the check: {:?}, frozen {}", r.as_ref().map(|x| x.to_str().to_string()).map_err(|e| e.to_string()), t0.elapsed().as_secs_f64() * 1e3, cg3.procs(&pd3), cg3.is_frozen(&pd3)));
                    }
                }
                if r.is_ok() {
                    answered.borrow_mut().push(tid);
                }
                left.set(left.get() - 1);
                if left.get() == 0 {
                    f();
                }
            }));
        }
        let f = finish.clone();
        glib::timeout_add_local_once(Duration::from_millis(400), crate::control::g0("tabs.rs:3490", move || f()));
    }

    pub fn close(&self, id: u32) -> bool {
        self.mark_human_activity();
        glib::timeout_add_local_once(Duration::from_secs(2), crate::control::g0("tabs.rs:3494", || {
            std::thread::spawn(|| tidy_sandbox(std::process::id(), false));
        }));
        let Some(pos) = self.tabs.borrow().iter().position(|t| t.id == id) else { return false };
        // r9t: forget the tab's frame links and script records.
        crate::frames::reset(self, id);
        #[cfg(target_os = "linux")]
        crate::stills::reset(id);
        crate::scripts::reset(id);
        crate::netlog::forget(id); // fix3
        crate::history::tab_closed(id); // prod1
        self.load_hooks.borrow_mut().retain(|(t, _)| *t != id); // loop 3: a closed tab's hooks
        self.with(id, |t| t.killing = true);
        let t = self.tabs.borrow_mut().remove(pos);
        let _was_signin = t.signin.is_some();
        let back = t.opener.filter(|_| t.popup);
        self.stack.remove(&t.page);
        self.strip.remove(&t.button);
        let had_owner = t.owner.is_some();
        let gate_why = if t.view.is_some() { self.end_blocked_tab(&t) } else { None };
        if let Some(why) = gate_why.filter(|_| !self.quitting.get()) {
            // prod6 (priority 1): the tab disappears now; its process is stopped only once
            // it is fully started (asked again every 500 ms, never ended on a timer).
            self.note(format!("tab {id}: closed while its process was starting ({why}); stopping it once it is fully started"));
            self.closing.borrow_mut().push(t);
            self.close_when_ready(id);
        } else if self.set.safe_close && t.view.is_some() && !t.connected {
            // 1: the tab disappears now, but its process is only stopped once WebKit has
            // connected to it (killing it earlier aborts the whole browser). If it never
            // connects, stop it after 10 s anyway.
            self.note(format!("tab {id}: closed while its process was starting; stopping it once connected"));
            self.closing.borrow_mut().push(t);
            let me = self.me.clone();
            glib::timeout_add_local_once(Duration::from_secs(10), crate::control::g0("tabs.rs:3521", move || {
                let Some(a) = me.upgrade() else { return };
                let pos = a.closing.borrow().iter().position(|t| t.id == id);
                if let Some(pos) = pos {
                    let t = a.closing.borrow_mut().remove(pos);
                    a.note(format!("tab {id}: never connected; stopping it now"));
                    a.kill_tab(t);
                }
            }));
        } else {
            self.kill_tab(t);
        }
        if self.current.get() == Some(id) {
            self.current.set(None);
            let next = {
                let tabs = self.tabs.borrow();
                back.filter(|b| tabs.iter().any(|t| t.id == *b)).or_else(|| tabs.get(pos.min(tabs.len().saturating_sub(1))).map(|t| t.id))
            };
            if let Some(n) = next {
                self.show(n, None);
            } else if !self.quitting.get()
                && self.tabs.borrow().is_empty()
                && !crate::signed::agent_only()
                && !crate::ui::is_incognito()
                && crate::home::enabled()
                && !had_owner
            {
                let me = self.me.clone();
                glib::idle_add_local_once(crate::control::g0("tabs.rs close_last_home", move || {
                    if let Some(a) = me.upgrade() {
                        if !a.quitting.get() && a.tabs.borrow().is_empty() {
                            crate::ui::open_new_tab(&a);
                        }
                    }
                }));
            }
        }
        true
    }

    /// Quit, but first (1) let processes that are still starting connect, at most 3 s.
    pub fn quit_soon(&self) {
        self.quitting.set(true);
        #[cfg(target_os = "macos")]
        crate::wk::note_webkit_helpers();
        // prod3 (fault B2): a clean quit; the next start begins empty (LITE_RESTORE).
        crate::session::mark_clean();
        let waiting = self.set.safe_close
            && (!self.closing.borrow().is_empty() || self.tabs.borrow().iter().any(|t| t.view.is_some() && !t.connected));
        if !waiting {
            self.shutdown();
        }
        // Close every tab now, the starting ones first (they wait in `closing`; kill_tab
        // calls shutdown when the last has gone). Hard stop after 3 s whatever happens.
        let mut ids: Vec<(bool, u32)> = self.tabs.borrow().iter().map(|t| (t.connected || t.view.is_none(), t.id)).collect();
        ids.sort();
        for (_, id) in ids {
            self.close(id);
        }
        if self.closing.borrow().is_empty() {
            self.shutdown();
        }
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_secs(3), crate::control::g0("tabs.rs:3567", move || {
            if let Some(a) = me.upgrade() {
                a.note("quit: a process never connected; stopping anyway".into());
                a.shutdown();
            }
        }));
    }

    /// Thaw and kill everything we own, then exit. Used by quit and window close.
    pub fn shutdown(&self) -> ! {
        // prod1 (history): write any change not yet saved.
        crate::history::save_now();
        crate::stats::flush();
        crate::session::mark_clean(); // prod3
        if let Some(cg) = &self.cg {
            let ids: Vec<u32> = self.tabs.borrow().iter().chain(self.closing.borrow().iter()).map(|t| t.id).collect();
            for id in ids {
                let d = cg.tab_dir(id);
                cg.kill(&d);
                let _ = cg.remove(&d);
            }
        }
        tidy_sandbox(std::process::id(), true);
        #[cfg(target_os = "macos")]
        crate::wk::end_webkit_helpers();
        std::process::exit(0)
    }

    // ------------------------------------------------------------------ pop-ups (3)

    /// A page in tab `from` (at address `opener`) asks for a new window with `url`.
    /// `url` belongs to the other store than tab `from`'s: open it in its own tab, and say so
    /// if it was the address asked for.
    fn other_store(&self, from: u32, url: String) {
        self.note(format!("tab {from}: an address of the other store opens in its own tab"));
        self.with(from, |t| {
            if let Some((_, u)) = t.go_wait.take() {
                t.go_fail = Some((u, "it led to a site kept in a separate store, which opened in a new tab: litectl tabs".into()));
            }
        });
        let opener = self.with(from, |t| t.uri.clone()).unwrap_or_default();
        self.popup(from, &opener, url);
    }

    pub fn popup(&self, from: u32, opener: &str, url: String) {
        if self.set.popup_guard && !popup_allowed(opener, &url) {
            let short: String = url.chars().take(80).collect();
            self.note(format!("tab {from}: refused a new tab for a non-web address"));
            self.push_console(from, format!("(lite refused to open {short} in a new tab)"));
            return;
        }
        if self.popup_refused(from, &url) {
            return;
        }
        // Agent at work in that tab: open behind, so the agent's next read stays put.
        let behind = self.set.popup_guard && self.with(from, |t| t.agent).unwrap_or(false);
        // prod8 (tester 5 item 5, LITE_POPUP_OWNER): a popup belongs to the session of
        // the tab that opened it (listed in its `tabs`, closed by `session end`), and
        // opens behind: the window is not changed for an agent's page.
        let owner = { self.with(from, |t| t.owner.clone()).flatten() };
        let behind = behind || owner.is_some();
        let signin = self.with(from, |t| t.signin.clone()).flatten();
        let me = self.me.clone();
        glib::idle_add_local_once(crate::control::g0("tabs.rs:3610", move || {
            let Some(a) = me.upgrade() else { return };
            *a.next_owner.borrow_mut() = owner.clone();
            *a.next_signin.borrow_mut() = signin;
            let id = a.open_tab(&url, !behind);
            if let Some(o) = owner {
                a.refresh_label(id);
                a.note(format!("tab {id}: popup of tab {from}, belongs to session {o}"));
            }
            // Round 3: opened by a page, not by a plain address, so its marks always count.
            a.with(id, |t| { t.plain_open = false; t.opener = Some(from); });
            a.opened.borrow_mut().push((from, id));
        }));
    }

    /// Do pages in tab `id` get real pop-ups? A person's tabs do, the sign-in window too. An
    /// agent session's do not: a new tab must be able to go to the other store, or sleep, alone.
    fn real_popups(&self, id: u32) -> bool {
        popup_opener() && !crate::signed::agent_only() && self.with(id, |t| t.owner.is_none()).unwrap_or(false)
    }

    /// Does tab `t` share its web process with another living tab, as pop-up or opener?
    fn tied(&self, t: &Tab) -> bool {
        let other = |o: &Tab| o.id != t.id && o.group == t.group && o.view.is_some() && matches!(o.state, State::Awake | State::Frozen);
        // A split-pane pop-up shares the pane's process; the pane is not a Tab and the
        // pop-up has no group, so it is tied by its flag. (Closing, sleeping or freezing
        // it must leave the process to the pane; with no page left WebKit ends it itself.)
        t.shares_split_process || (t.group.is_some() && (self.tabs.borrow().iter().any(other) || self.closing.borrow().iter().any(other)))
    }

    fn tied_id(&self, id: u32) -> bool {
        self.tabs.borrow().iter().find(|t| t.id == id).map(|t| self.tied(t)).unwrap_or(false)
    }

    /// LITE_POPUP_OPENER: the page in tab `from` opens a window (`window.open()`, or a link or
    /// form that wants its opener known). The view made here, inside WebKit's own question, is
    /// tied to the opener's, so `window.opener`, `postMessage` and `window.close()` work.
    #[cfg(target_os = "linux")]
    fn real_popup(&self, from: u32, opener: &WebView, url: &str) -> Option<gtk4::Widget> {
        let at = opener.uri().map(|s| s.to_string()).unwrap_or_default();
        if self.set.popup_guard && !popup_allowed(&at, url) {
            self.popup(from, &at, url.to_string()); // refuses it, and says so
            return None;
        }
        if self.popup_refused(from, url) {
            return None;
        }
        let (signin, group) = self.with(from, |t| (t.signin.clone(), *t.group.get_or_insert(from)))?;
        *self.next_signin.borrow_mut() = signin;
        let first = if url.trim().is_empty() { "about:blank" } else { url };
        let id = self.tab_record(first);
        self.with(id, |t| {
            t.popup = true;
            t.group = Some(group);
            t.opener = Some(from);
            t.plain_open = false;
            t.hidden_since = Some(Instant::now());
        });
        self.spawn_view_in(id, Load::Uri(first.to_string()), Some(opener));
        let v = self.view_of(id)?;
        let me = self.me.clone();
        v.connect_close(move |_| {
            // Not inside WebKit's own call: the view goes with the tab.
            let me = me.clone();
            glib::idle_add_local_once(crate::control::g0("tabs.rs popup close", move || {
                if let Some(a) = me.upgrade() {
                    a.note(format!("tab {id}: the pop-up closed itself"));
                    a.close(id);
                }
            }));
        });
        self.note(format!("tab {id}: pop-up of tab {from}, tied to it"));
        self.opened.borrow_mut().push((from, id));
        let me = self.me.clone();
        glib::idle_add_local_once(crate::control::g0("tabs.rs popup show", move || {
            if let Some(a) = me.upgrade().filter(|a| a.with(id, |_| ()).is_some()) {
                a.show(id, None);
            }
        }));
        Some(v.upcast())
    }

    /// Open a popup tab tied to a secondary WebView (e.g. the split-view pane) so OAuth
    /// flows like "Continue with Google" keep `window.opener`, `postMessage`, and `window.close()`.
    #[cfg(target_os = "linux")]
    pub fn popup_from_view(&self, opener: &WebView, url: &str) -> Option<gtk4::Widget> {
        let at = opener.uri().map(|s| s.to_string()).unwrap_or_default();
        if self.set.popup_guard && !popup_allowed(&at, url) {
            let from = self.current.get().unwrap_or(0);
            if from != 0 {
                self.popup(from, &at, url.to_string());
            }
            return None;
        }
        let first = if url.trim().is_empty() { "about:blank" } else { url };
        let id = self.tab_record(first);
        self.with(id, |t| {
            t.popup = true;
            t.shares_split_process = true;
            t.plain_open = false;
            t.hidden_since = Some(Instant::now());
        });
        self.spawn_view_in(id, Load::Uri(first.to_string()), Some(opener));
        let v = self.view_of(id)?;
        let me = self.me.clone();
        v.connect_close(move |_| {
            let me = me.clone();
            glib::idle_add_local_once(crate::control::g0("tabs.rs split popup close", move || {
                if let Some(a) = me.upgrade() {
                    a.note(format!("tab {id}: split-pane pop-up closed itself"));
                    a.close(id);
                }
            }));
        });
        self.note(format!("tab {id}: pop-up opened from split pane"));
        let me = self.me.clone();
        glib::idle_add_local_once(crate::control::g0("tabs.rs split popup show", move || {
            if let Some(a) = me.upgrade().filter(|a| a.with(id, |_| ()).is_some()) {
                a.show(id, None);
            }
        }));
        Some(v.upcast())
    }

    /// The block list holds for pop-ups of the sign-in window: refused, and said in its tab.
    /// An OAuth sign-in provider (accounts.google.com) is allowed and kept under a 30-day lease.
    fn popup_refused(&self, from: u32, url: &str) -> bool {
        if !popup_opener() || !self.with(from, |t| t.signin.is_some()).unwrap_or(false) {
            return false;
        }
        if let Some(dom) = crate::signed::signin_provider(url) {
            self.record_provider_signin(&dom);
            self.note(format!("tab {from}: allowed sign-in provider ({dom}) in sign-in window; kept on a 30-day lease"));
            return false;
        }
        let Some(e) = crate::signed::blocked(url) else { return false };
        self.note(format!("tab {from}: refused a pop-up to {e}, which is on the block list"));
        if let Some(page) = self.with(from, |t| t.page.clone()) {
            crate::ui::say_on_page(&page, &format!("The pop-up was not opened: {e} is on the block list.\nSign in with your password for this site, not with {e}."));
        }
        true
    }

    /// The same for a page or frame in such a pop-up that goes to a listed address later (it
    /// was opened blank, or is sent on). True: stop it; nothing has been sent. A pop-up with no
    /// page yet closes, and its opener's tab says why; else the pop-up says it, if a person's
    /// press or a redirect led there (a frame the page loads by itself is only noted).
    #[cfg(target_os = "linux")]
    fn popup_listed(&self, id: u32, uri: &str, say: bool) -> bool {
        let Some((from, page)) = self.with(id, |t| t.opener.filter(|_| t.popup && t.signin.is_some()).map(|o| (o, t.committed_uri.starts_with("http")))).flatten() else { return false };
        if let Some(dom) = crate::signed::signin_provider(uri) {
            self.record_provider_signin(&dom);
            return false;
        }
        let Some(e) = crate::signed::blocked(uri).filter(|_| popup_opener()) else { return false };
        let empty = !page && self.with(from, |_| ()).is_some();
        if empty || say {
            self.popup_refused(if empty { from } else { id }, uri);
        } else {
            self.note(format!("tab {id}: a frame from {e}, which is on the block list, was left out"));
        }
        if empty {
            let me = self.me.clone();
            glib::idle_add_local_once(crate::control::g0("tabs.rs popup listed", move || {
                if let Some(a) = me.upgrade() {
                    a.close(id);
                }
            }));
        }
        true
    }

    // ------------------------------------------------------------------ form answers (2)

    /// We refused to send a form again in tab `id`. Tell the user and the agent.
    fn post_refused(&self, id: u32, uri: String) {
        self.note(format!("tab {id}: did not send a form again (Back, Reload or waking)"));
        self.push_console(id, "(lite did not send a form again; litectl reload --confirm sends it)".into());
        self.with(id, |t| {
            t.post_blocked = Some(uri);
            t.note_box.set_visible(true);
        });
    }

    /// "Send again" on the note: allow one re-send and repeat the refused load.
    pub fn resend(&self, id: u32) {
        let Some(v) = self.view_of(id) else { return };
        let want = self.with(id, |t| {
            t.confirm_post = true;
            t.note_box.set_visible(false);
            t.post_blocked.take()
        });
        let want = want.flatten().unwrap_or_default();
        if v.uri().map(|u| u.to_string()) == Some(want.clone()) {
            return v.reload();
        }
        if let Some(l) = v.back_forward_list() {
            let items = l.back_list().into_iter().chain(l.current_item()).chain(l.forward_list());
            if let Some(it) = items.into_iter().find(|i| i.uri().map(|u| u.to_string()) == Some(want.clone())) {
                return v.go_to_back_forward_list_item(&it);
            }
        }
        v.reload();
    }

    // ------------------------------------------------------------------ load hooks (7)

    /// Run (once) every hook waiting on tab `id`'s next commit or finished load.
    /// Loop 3 (red team 18): every wait leaves a hook that only a page load removed, so
    /// a long session on one page piled them up without end. A wait lives 30 s at most,
    /// so past 200 for one tab the oldest are dead: they are dropped.
    pub fn trim_load_hooks(&self, id: u32) {
        let mut all = self.load_hooks.borrow_mut();
        let n = all.iter().filter(|(t, _)| *t == id).count();
        if n > 200 {
            let mut drop = n - 100;
            all.retain(|(t, _)| if *t == id && drop > 0 { drop -= 1; false } else { true });
        }
    }

    fn run_load_hooks(&self, id: u32) {
        let hooks: Vec<Box<dyn FnOnce(&App)>> = {
            let mut all = self.load_hooks.borrow_mut();
            let (mine, rest): (Vec<_>, Vec<_>) = all.drain(..).partition(|(t, _)| *t == id);
            *all = rest;
            mine.into_iter().map(|(_, f)| f).collect()
        };
        for f in hooks {
            f(self);
        }
    }

    // ------------------------------------------------------------------ budget (A4)

    fn later_budget(&self) {
        let me = self.me.clone();
        glib::timeout_add_local_once(self.grace + Duration::from_millis(50), crate::control::g0("tabs.rs:3676", move || {
            if let Some(a) = me.upgrade() {
                a.budget_pass();
            }
        }));
    }

    /// Decide every hidden tab's state. Runs after each memory reading (2 s) and
    /// after each tab switch.
    /// Round 8 (LITE_IDLE_RECLAIM): once lite has had no command for 10 s
    /// (LITE_IDLE_RECLAIM_S) and no tab is loading, ask the kernel once to reclaim
    /// main/ (the window process and the network process) and every tab group that
    /// holds no process (asleep or closed tabs keep the file cache their old process
    /// read). `file` (default) drops only file cache; `all` also pushes unused memory of
    /// main/ to compressed swap; `off` does nothing. No process is frozen, and a tab
    /// group with a process in it is never touched.
    /// Round 9 (LITE_QUIET_LEFTOVERS, default on; ledger 191): page processes kept in
    /// main/ because a busy tab missed the leftover check are checked again once lite
    /// has had no command for 10 s and no tab is loading or starting. Only web
    /// processes that no tab lists as its own are checked, with the same freeze-and-ask
    /// test as on close: one is ended only if every awake tab still answers while it is
    /// frozen; otherwise it is thawed and kept. Once per quiet spell.
    fn quiet_leftovers(&self) {
        if self.quiet_done.get() || self.quitting.get() {
            return;
        }
        let Some(cg) = self.cg.clone() else { return };
        if self.last_cmd.get().elapsed() < Duration::from_secs(10) {
            return;
        }
        let busy = self.tabs.borrow().iter().any(|t| t.view.as_ref().map(|v| v.is_loading()).unwrap_or(false) || (t.state == State::Awake && !t.confirmed));
        if busy || self.placing.borrow().is_some() || crate::ui::split_web_view().is_some() {
            return;
        }
        self.quiet_done.set(true);
        let claimed: Vec<i32> = self.tabs.borrow().iter().flat_map(|t| t.web_pids.clone()).collect();
        let left: Vec<i32> = cg.procs(&cg.main()).into_iter().filter(|p| is_web(*p) && !claimed.contains(p)).collect();
        if left.is_empty() {
            return;
        }
        let n = self.probe_seq.get() + 1;
        self.probe_seq.set(n);
        let fake = 1_000_000 + n;
        let dir = cg.tab_dir(fake);
        if std::fs::create_dir(&dir).is_err() {
            return;
        }
        for p in &left {
            let _ = cg.move_pid(*p, &dir);
        }
        self.note(format!("quiet recheck: web pids {left:?} in main/ belong to no tab; checking them"));
        self.clear_leftovers(fake, "quiet recheck");
        let c2 = cg.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            let _ = c2.remove(&dir);
        });
    }

    /// Dead-page sweep (LITE_NAV_LEFTOVERS, default on). When a tab moves to another
    /// site, WebKitGTK 2.54 starts a new web process and keeps the old one for good
    /// (plain WebKit does it too, with every cache setting), so one tab visiting 12
    /// sites reached the 2 GB cap. A little after each page arrives, web processes that
    /// no confirmed tab owns are checked oldest first, one at a time: freeze it, ask every
    /// awake tab to run a tiny script, and end it only if all of them answer.
    /// Never touched: the youngest process (WebKit's spare, which the next page will
    /// use), and the process each tab is using (see `sweep_find`).
    /// Nothing is ended while any tab is starting, closing or between two pages.
    fn sweep_soon(&self, ms: u64, tries: u32) {
        if !setting("LITE_NAV_LEFTOVERS", true) || self.cg.is_none() || self.quitting.get() {
            return;
        }
        if self.sweep_on.replace(true) {
            // One is already going round. A page that arrived meanwhile starts its count of
            // tries again: after 12 tries it looks only every 3 s, so an agent moving from
            // site to site left three or four old page processes behind.
            if tries == 0 {
                self.sweep_fresh.set(true);
            }
            return;
        }
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_millis(ms), crate::control::g0("tabs.rs:3749", move || {
            let Some(a) = me.upgrade() else { return };
            a.sweep_step(tries, vec![]);
        }));
    }

    /// Drop any sweep ownership entry belonging to the closed Split View pane so its
    /// web process can be reclaimed cleanly.
    pub fn clear_split_sweep(&self) {
        self.sweep_used.borrow_mut().retain(|_, (t, _)| *t != Self::SPLIT_PING_ID);
        self.sweep_soon(1000, 0);
    }

    /// Is any tab between two pages, starting or closing?
    fn sweep_blocked(&self) -> bool {
        self.placing.borrow().is_some()
            || !self.queue.borrow().is_empty()
            || !self.closing.borrow().is_empty()
            || crate::ui::split_web_view().map(|v| v.is_loading()).unwrap_or(false)
            || self.tabs.borrow().iter().any(|t| {
                // A tab can be frozen while its next page is on the way in another process,
                // and for 400 ms after freezing lite is still checking that it froze the
                // right one (see frozen_result).
                matches!(t.state, State::Awake | State::Frozen)
                    && t.view.is_some()
                    && (!t.connected
                        || t.nav_open
                        || t.frozen_at.map(|i| i.elapsed() < Duration::from_millis(1500)).unwrap_or(false)
                        || t.nav_at.map(|i| i.elapsed() < Duration::from_millis(700)).unwrap_or(false))
            })
    }

    /// The sweep is over; look again later if something was left undecided.
    fn sweep_end(&self, again: bool, tries: u32) {
        self.sweep_on.set(false);
        if !again {
            std::thread::spawn(|| tidy_sandbox(std::process::id(), false));
        }
        let fresh = self.sweep_fresh.replace(false);
        let tries = if fresh { 0 } else { tries };
        if (again || fresh) && tries < 24 {
            self.sweep_soon(if tries < 12 { 250 } else { 3000 }, tries + 1);
        }
    }

    /// Which process serves tab `tid`? Let the page work for 6 ms and see whose main
    /// thread used that time. Only a clear answer counts: at least 5 ms, and at least
    /// twice as much as any other process. Otherwise the sweep is tried again later.
    fn sweep_find(&self, tid: u32, v: WebView, tries: u32, seen: Vec<i32>) {
        let Some(cg) = self.cg.clone() else { return };
        let before: Vec<(i32, u64)> = web_pids(&cg).into_iter().map(|p| (p, cpu_ns(p))).collect();
        let gen = self.with(tid, |x| x.nav_gen as u64);
        let me = self.me.clone();
        let done = Rc::new(Cell::new(false));
        let d2 = done.clone();
        v.evaluate_javascript(
            "{const t=performance.now();while(performance.now()-t<6);}1",
            Some(WORLD),
            None,
            None::<&gio::Cancellable>,
            crate::control::gjs("tabs.rs:3794", move |r| {
                let Some(a) = me.upgrade() else { return };
                if d2.replace(true) {
                    return;
                }
                let mut used: Vec<(u64, i32)> = before.iter().map(|(p, n)| (cpu_ns(*p).saturating_sub(*n), *p)).collect();
                used.sort_by(|x, y| y.cmp(x));
                let second = used.get(1).map(|x| x.0).unwrap_or(0);
                let same = a.with(tid, |x| x.nav_gen as u64) == gen;
                match (used.first(), gen) {
                    (Some((ns, p)), Some(g)) if r.is_ok() && same && *ns >= 5_000_000 && *ns >= 2 * second => {
                        a.sweep_used.borrow_mut().insert(*p, (tid, g));
                        a.sweep_step(tries, seen);
                    }
                    _ => a.sweep_end(true, tries),
                }
            }),
        );
        // A page that does not answer (busy, or a dialog is open): try again later.
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_millis(1500), crate::control::g0("tabs.rs:3819", move || {
            if let (false, Some(a)) = (done.replace(true), me.upgrade()) {
                a.sweep_end(true, tries);
            }
        }));
    }

    /// Check one process, then the next. `seen`: already looked at in this sweep.
    fn sweep_step(&self, tries: u32, mut seen: Vec<i32>) {
        let Some(cg) = self.cg.clone() else { return };
        if self.quitting.get() {
            return;
        }
        if self.sweep_blocked() {
            return self.sweep_end(true, tries);
        }
        let mut all = web_pids(&cg);
        // Key read once per process: a process ending mid-sort changed its key and the sort
        // panicked, aborting lite (found by the cloud run of test_prod6_sessions, 24 Dec).
        all.sort_by_cached_key(|p| start_time(*p));
        self.sweep_used.borrow_mut().retain(|p, _| all.contains(p));
        all.pop(); // the youngest: WebKit's spare process, or the page that just arrived
        let claimed: Vec<i32> = self.tabs.borrow().iter().filter(|t| t.confirmed).flat_map(|t| t.web_pids.clone()).collect();
        let used = self.sweep_used.borrow().clone();
        let holds = |p: i32| {
            used.get(&p)
                .map(|(t, g)| {
                    if *t == Self::SPLIT_PING_ID {
                        crate::ui::split_web_view().is_some()
                    } else {
                        self.with(*t, |x| x.nav_gen as u64 == *g && x.state == State::Awake).unwrap_or(false)
                    }
                })
                .unwrap_or(false)
        };
        let known: Vec<u32> = used.iter().filter(|(p, _)| holds(**p)).map(|(_, (t, _))| *t).collect();
        let mut cand: Vec<i32> = all.into_iter().filter(|p| !claimed.contains(p) && !holds(*p)).collect();
        // A process in a tprobeN group is frozen there by another check that is waiting for
        // the tabs' answers. Taking it would let it run for a moment: the tab that uses it
        // would answer, and the other check would end a process in use. Look again later.
        let mut busy = false;
        {
            cand.retain(|p| {
                let held = cg.dir_of(*p).and_then(|d| d.file_name().map(|n| n.to_string_lossy().starts_with("tprobe"))).unwrap_or(false);
                busy |= held;
                !held
            });
        }
        // A process that has only just started may still be connecting to lite. Ending it
        // then makes WebKit abort the whole browser. Leave it and look again later.
        {
            cand.retain(|p| {
                // The same proof as for ending it (pid_unsettled), so it is asked only once.
                let young = age_ms(*p) < 3000 && pid_unsettled(*p).is_some();
                busy |= young;
                !young
            });
        }
        let Some(pid) = cand.iter().copied().find(|p| !seen.contains(p)) else {
            return self.sweep_end(busy, tries);
        };
        // A page in use must not be frozen, not even for a moment (a click would stall).
        // So first learn which process serves each tab that is not confirmed.
        let unknown = self
            .tabs
            .borrow()
            .iter()
            .find(|t| t.state == State::Awake && !t.confirmed && !known.contains(&t.id))
            .and_then(|t| t.view.clone().map(|v| (t.id, v)));
        if let Some((tid, v)) = unknown {
            return self.sweep_find(tid, v, tries, seen);
        }
        seen.push(pid);
        let home = cg.dir_of(pid).unwrap_or_else(|| cg.main());
        let k = self.probe_seq.get() + 1;
        self.probe_seq.set(k);
        let pdir = cg.root.join(format!("tprobe{k}"));
        if std::fs::create_dir(&pdir).is_err() {
            return self.sweep_end(false, tries);
        }
        let _ = cg.move_pid(pid, &pdir);
        let _ = cg.freeze(&pdir, true);
        let me = self.me.clone();
        self.when_frozen(pdir.clone(), move |frozen| {
            let Some(a) = me.upgrade() else { return };
            if frozen {
                return a.sweep_ask(tries, seen, pid, home, pdir);
            }
            let Some(cg) = a.cg.clone() else { return };
            let _ = cg.freeze(&pdir, false);
            let to = if home.exists() { home } else { cg.main() };
            let _ = cg.move_pid(pid, &to);
            std::thread::spawn(move || {
                let _ = cg.remove(&pdir);
            });
            a.sweep_end(true, tries);
        });
    }

    /// Second half of `sweep_step`: `pid` is frozen in `pdir`; end it only if every awake
    /// tab still answers.
    fn sweep_ask(&self, tries: u32, seen: Vec<i32>, pid: i32, home: std::path::PathBuf, pdir: std::path::PathBuf) {
        let asks = self.others_awake(0);
        let ids: Vec<u32> = asks.iter().map(|(i, _)| *i).collect();
        let me = self.me.clone();
        self.ping(asks, 150, move |ans| {
            let Some(a) = me.upgrade() else { return };
            let Some(cg) = a.cg.clone() else { return };
            let silent: Vec<u32> = ids.iter().copied().filter(|i| !ans.contains(i)).collect();
            let tidy = |cg: Cg, d: std::path::PathBuf| {
                std::thread::spawn(move || {
                    let _ = cg.remove(&d);
                });
            };
            // A page began to load meanwhile, or somebody did not answer: let it go on.
            if a.sweep_blocked() || !silent.is_empty() {
                let _ = cg.freeze(&pdir, false);
                let to = if home.exists() { home.clone() } else { cg.main() };
                let _ = cg.move_pid(pid, &to);
                tidy(cg, pdir.clone());
                if silent.is_empty() {
                    return a.sweep_end(true, tries);
                }
                let me2 = a.me.clone();
                a.recheck(silent, move |back| {
                    let Some(a) = me2.upgrade() else { return };
                    // Answers again now that it runs: that tab uses it. Otherwise the page
                    // was only busy, and the process is looked at again later.
                    if let Some(t) = back.first() {
                        if *t == Self::SPLIT_PING_ID {
                            a.sweep_used.borrow_mut().insert(pid, (Self::SPLIT_PING_ID, 0));
                        } else if let Some(g) = a.with(*t, |x| x.nav_gen as u64) {
                            a.sweep_used.borrow_mut().insert(pid, (*t, g));
                        }
                        a.sweep_step(tries, seen);
                    } else {
                        a.sweep_end(true, tries);
                    }
                });
                return;
            }
            // prod6 (priority 1): never a process that is not fully started.
            if let Some(w) = pid_unsettled(pid).filter(|_| true) {
                let _ = cg.freeze(&pdir, false);
                let to = if home.exists() { home.clone() } else { cg.main() };
                let _ = cg.move_pid(pid, &to);
                tidy(cg, pdir.clone());
                a.note(format!("sweep: web pid {pid} kept: {w}"));
                return a.sweep_end(true, tries);
            }
            a.note(format!("sweep: ended web pid {pid}: no tab uses it any more (age {} ms)", age_ms(pid)));
            cg.kill(&pdir);
            tidy(cg, pdir.clone());
            a.sweep_step(tries, seen);
        });
    }

    fn idle_reclaim(&self) {
        let mode = std::env::var("LITE_IDLE_RECLAIM").unwrap_or_else(|_| "file".into());
        if mode == "off" || self.idle_done.get() {
            return;
        }
        let Some(cg) = self.cg.clone() else { return };
        if self.last_cmd.get().elapsed() < Duration::from_secs(env_u64("LITE_IDLE_RECLAIM_S", 10)) {
            return;
        }
        let loading = self.tabs.borrow().iter().any(|t| t.view.as_ref().map(|v| v.is_loading()).unwrap_or(false));
        if loading || self.placing.borrow().is_some() {
            self.last_cmd.set(Instant::now());
            return;
        }
        self.idle_done.set(true);
        let mut dirs = vec![cg.main()];
        if let Ok(rd) = std::fs::read_dir(&cg.root) {
            for e in rd.flatten() {
                let p = e.path();
                let name = e.file_name().to_string_lossy().to_string();
                if p.is_dir() && name.starts_with('t') && name[1..].parse::<u32>().is_ok() && cg.procs(&p).is_empty() {
                    dirs.push(p);
                }
            }
        }
        let all = mode == "all";
        // Round 9 (LITE_TOP_RECLAIM, default off): also reclaim, as file cache only, as
        // much as the container holds outside its groups (ledger 192).
        let top = setting("LITE_TOP_RECLAIM", false).then(|| (cg.root.clone(), cg.top_gap().0));
        let inbox = self.inbox.borrow().clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            let (mut before, mut after) = (0u64, 0u64);
            for (i, dir) in dirs.iter().enumerate() {
                let b = Cg::mem_current(dir);
                before += b;
                let file = Cg::mem_stat(dir, &["file"]).first().map(|x| x.1).unwrap_or(0);
                // main/ only with `all`: everything; otherwise file cache only.
                let req = if all && i == 0 { format!("{b}") } else { format!("{file} swappiness=0") };
                if file > 0 || (all && i == 0) {
                    let _ = std::fs::write(dir.join("memory.reclaim"), req);
                }
                after += Cg::mem_current(dir);
            }
            let mut msg = format!(
                "idle reclaim ({}) main/ and {} empty tab groups: {} -> {} MB, {} ms",
                if all { "all" } else { "file" }, dirs.len() - 1, before / 1_048_576, after / 1_048_576, t.elapsed().as_millis()
            );
            if let Some((root, gap)) = top {
                if gap > 0 {
                    let b = Cg::mem_current(&root);
                    let _ = std::fs::write(root.join("memory.reclaim"), format!("{gap} swappiness=0"));
                    msg += &format!("; top reclaim asked {} MB: container {} -> {} MB", gap / 1_048_576, b / 1_048_576, Cg::mem_current(&root) / 1_048_576);
                }
            }
            if let Some(i) = inbox {
                i.send(Msg::Note(msg));
            }
        });
    }

    pub fn budget_pass(&self) {
        // prod6: end sessions idle for long (their tabs closed).
        self.session_tick();
        // Experiments only (idea 17): LITE_BUDGET=off keeps every tab awake.
        if std::env::var("LITE_BUDGET").as_deref() == Ok("off") {
            return;
        }
        if self.placing.borrow().is_some() {
            return; // next pass will do it
        }
        let now = Instant::now();
        let total = self.total_mb.get();
        let cur = self.current.get();
        // Hidden tabs that are not kept awake, most recently seen first.
        let safe = self.set.safe_close;
        let mut cands: Vec<(u32, State, bool, Instant, bool)> = self
            .tabs
            .borrow()
            .iter()
            .filter(|t| Some(t.id) != cur)
            .filter(|t| matches!(t.state, State::Awake | State::Frozen) && !self.tied(t))
            .filter(|t| !(t.playing || t.agent || in_use(t) || (t.edited && t.marks_count(self.set.mark_rule))))
            .filter(|t| t.hidden_since.map(|h| now - h >= self.grace).unwrap_or(true))
            // 1: never freeze or kill a process WebKit has not connected to yet.
            .filter(|t| !safe || t.connected)
            .map(|t| (t.id, t.state, t.confirmed, t.last_visible, t.post && t.marks_count(self.set.mark_rule)))
            .collect();
        cands.sort_by(|a, b| b.3.cmp(&a.3));
        // prod3 (fault A): first the two new rules, then the old ones below.
        if self.prod3_budget(now, cur) {
            return; // a tab was put to sleep for memory; the next pass sees the new figure
        }
        let may_freeze = self.cg.is_some() && total > 0 && total < self.freeze_mb;
        let mut slot_used = false;
        for (id, state, confirmed, _, post) in cands {
            if !slot_used && may_freeze && confirmed {
                slot_used = true;
                if state == State::Awake {
                    self.freeze(id);
                }
                continue;
            }
            // 2: a form answer may be frozen but never slept (waking would send it again).
            if post {
                continue;
            }
            self.sleep(id);
        }
    }

    /// prod3 (fault A): the unit's memory limit (memory.max of lite's cgroup) and the part
    /// of its use the kernel cannot simply drop: memory.current minus file cache, plus
    /// shared memory (graphics buffers are shared memory, and count as file in
    /// memory.stat). In MB; (0, 0) without a cgroup or limit.
    pub fn hard_mem_mb(&self) -> (u64, u64) {
        // Mac: nothing outside lite holds it to a limit, so the same limit is kept by this
        // rule alone (LITE_MEM_MAX_MB, 2048 as in run.sh).
        #[cfg(target_os = "macos")]
        if self.cg.is_none() {
            let used: u64 = lite_pids(None, std::process::id() as i32).into_iter().filter_map(crate::plat::footprint).sum();
            return (env_u64("LITE_MEM_MAX_MB", 2048), used / 1_048_576);
        }
        let Some(cg) = self.cg.as_ref() else { return (0, 0) };
        let max: u64 = crate::cgroup::read(&cg.root.join("memory.max")).trim().parse().unwrap_or(0);
        let cur = Cg::mem_current(&cg.root);
        let st = Cg::mem_stat(&cg.root, &["file", "shmem"]);
        let (file, shmem) = (st[0].1, st[1].1);
        (max / 1_048_576, (cur.saturating_sub(file) + shmem) / 1_048_576)
    }

    /// prod3 (fault A): two rules the old budget lacked. Returns true if it put a tab to
    /// sleep (the caller then stops; the next pass, 2 s later, looks again).
    /// 1. Memory pressure (LITE_PRESSURE, default on). When the hard figure (hard_mem_mb)
    ///    reaches LITE_PRESSURE_PCT (default 65) % of the unit's limit, the least recently
    ///    shown hidden tab is put to sleep even if an agent uses it, an agent filled it, it
    ///    holds a form answer (never sent again on waking: LITE_POST_GUARD) or it is
    ///    frozen; one tab per pass. Tabs playing sound or holding the owner's own typing
    ///    are slept only above LITE_PRESSURE_HARD_PCT (default 85) %. Never the shown tab.
    ///    The leftover sweep is started too. Before: nothing was done once every plain
    ///    hidden tab slept, and the kernel killed pages at the 2 GB cap.
    /// 2. A bound on tabs kept awake for agents (LITE_AGENT_AWAKE, default 2): hidden
    ///    tabs that an agent filled stay awake only for the 2 most recently shown.
    fn prod3_budget(&self, now: Instant, cur: Option<u32>) -> bool {
        let rule = self.set.mark_rule;
        let post_guard = self.set.post_guard;
        // Hidden tabs with a process, least recently shown first.
        let mut hidden: Vec<(u32, Instant, bool, bool, bool)> = self
            .tabs
            .borrow()
            .iter()
            .filter(|t| Some(t.id) != cur && matches!(t.state, State::Awake | State::Frozen) && t.view.is_some() && !self.tied(t))
            .filter(|t| !self.set.safe_close || t.connected)
            .filter(|t| t.hidden_since.map(|h| now - h >= self.grace).unwrap_or(true))
            .map(|t| {
                // prod6: a session's current tab counts like the owner's own work: it is
                // slept for memory only at the hard figure, and not by the agent-tab cap.
                // prod8 (LITE_SESSION_IDLE_SLEEP_S, default 60; 0 = off): a session's current
                // tab its session has not used for that long is no longer kept from the
                // pressure rule (4 agents idle between commands held their pages at the cap).
                let idle_s = env_u64("LITE_SESSION_IDLE_SLEEP_S", 60);
                let idle = idle_s > 0 && t.owner_used.elapsed() >= Duration::from_secs(idle_s);
                let owner = t.playing || (t.edited && t.marks_count(rule)) || (t.session_keep && !idle);
                let post = t.post && t.marks_count(rule);
                (t.id, t.last_visible, owner, post, t.agent || t.agent_edit || in_use(t))
            })
            .collect();
        hidden.sort_by(|a, b| a.1.cmp(&b.1));
        // prod9 (tester 6 item 3, LITE_SLEEP_FAIR): who the pressure rule may pick.
        // - Not a tab whose sleep is already pending (deferred by the end gate). Before,
        //   the same tab was picked again every pass while its sleep waited: 544 log lines
        //   in 5 minutes for tab 2, and no other tab was slept meanwhile.
        // - Not a tab a running litectl command uses, nor one its session used in the last
        //   LITE_SLEEP_RECENT_S (10) s, below the hard figure; at the hard figure a recent
        //   tab may go, but never one with a command running.
        // - Least recently *used* first (shown in the window, or used by its session),
        //   not least recently shown: agents' tabs are never shown, so the oldest session's
        //   tab was always first (tester 6: A lost clicks in 7 of 14 rounds, others ~0).
        let fair = prod9("LITE_SLEEP_FAIR");
        if fair {
            let recent_s = env_u64("LITE_SLEEP_RECENT_S", 10);
            let info: HashMap<u32, (Instant, bool, bool, bool)> = self.tabs.borrow().iter().map(|t| {
                let running = t.in_use_by.as_deref().map(client_alive).unwrap_or(false);
                let recent = t.owner.is_some() && t.owner_used.elapsed() < Duration::from_secs(recent_s);
                // A pick that did not end in sleep counts as pending for LITE_SLEEP_REPICK_S.
                let repick_s = env_u64("LITE_SLEEP_REPICK_S", 5);
                let picked = t.pressure_picked.map(|p| p.elapsed() < Duration::from_secs(repick_s)).unwrap_or(false);
                let running = running || in_use(t);
                (t.id, (t.last_visible.max(t.owner_used), t.sleep_deferred || picked, recent, running))
            }).collect();
            hidden.retain(|h| info.get(&h.0).map(|i| !i.1 && !i.3).unwrap_or(true));
            hidden.sort_by_key(|h| info.get(&h.0).map(|i| i.0).unwrap_or(h.1));
            // Recent tabs go to the end, so they are chosen only when nothing else can be.
            hidden.sort_by_key(|h| info.get(&h.0).map(|i| i.2).unwrap_or(false));
        }
        {
            let (max, hard) = self.hard_mem_mb();
            if max > 0 && max < (1 << 40) {
                let soft = max * env_u64("LITE_PRESSURE_PCT", 65) / 100;
                let top = max * env_u64("LITE_PRESSURE_HARD_PCT", 85) / 100;
                if hard >= soft {
                    self.sweep_soon(0, 0);
                    // prod4 (fault 1a): hidden tabs a switch woke and nobody used since
                    // sleep now, all of them, without the 1.5 s grace (before: one tab per
                    // 2 s pass, after the grace, so a burst outran the rule).
                    if prod4("LITE_WAKE_THROTTLE") {
                        let woken: Vec<u32> = self.tabs.borrow().iter()
                            .filter(|t| Some(t.id) != cur && t.switch_woken && !t.agent && t.state == State::Awake && t.view.is_some() && !self.tied(t))
                            .filter(|t| !t.playing && !(t.edited && t.marks_count(rule)) && !t.agent_edit && !(t.post && t.marks_count(rule)))
                            .map(|t| t.id).collect();
                        let mut n = 0;
                        for id in woken {
                            // A process that connected under 0.6 s ago is left for a later
                            // pass (every 250 ms); see `connected_at`.
                            if self.with(id, |t| wake_grace_left(t).is_some()).unwrap_or(true) {
                                continue;
                            }
                            if self.with(id, |t| t.connected || !self.set.safe_close).unwrap_or(false) {
                                self.with(id, |t| { t.slept_for_memory = true; t.switch_woken = false; t.waking = None; });
                                self.sleep(id);
                                n += 1;
                            } else {
                                self.with(id, |t| t.unwanted = true);
                            }
                        }
                        if n > 0 {
                            self.note(format!("memory pressure: {hard} MB of the {max} MB limit in use; {n} hidden tab(s) woken by a switch and not used put back to sleep"));
                            return true;
                        }
                    }
                    let recent_s = env_u64("LITE_SLEEP_RECENT_S", 10);
                    let recent = |id: u32| fair && self.with(id, |t| t.owner.is_some() && t.owner_used.elapsed() < Duration::from_secs(recent_s)).unwrap_or(false);
                    let pick = hidden.iter().find(|h| !h.2 && (!h.3 || post_guard) && !recent(h.0)).or_else(|| if hard >= top { hidden.iter().find(|h| !h.3 || post_guard) } else { None });
                    if let Some(&(id, _, owner, _, _)) = pick {
                        self.note(format!("memory pressure: {hard} MB of the {max} MB limit in use (the kernel cannot drop it); tab {id} put to sleep{}", if owner { " (it held typing or sound)" } else { "" }));
                        self.with(id, |t| { t.slept_for_memory = true; t.pressure_picked = Some(Instant::now()); });
                        self.sleep(id);
                        return true;
                    }
                }
            }
        }
        // prod8 (tester 5 item 3, LITE_SESSION_AWAKE, default 1): each agent session keeps
        // awake only its current tab plus LITE_SESSION_AWAKE - 1 others; its other hidden
        // tabs (not in use by a running command, no typing or sound, not a form answer)
        // sleep, the least recently used first, one per pass. Before, every session's
        // last-used tabs stayed awake until the pressure rule caught up.
        {
            // 1 again. Web test 9 made it 2, because an agent that looked at a tab its page
            // had opened and came back found the first tab asleep and its work there gone.
            // That case is now kept by itself: the tab that opened a session's current tab
            // stays awake for as long as that tab is the current one (`opener`).
            let per = env_u64("LITE_SESSION_AWAKE", 1).max(1) as usize;
            let openers: Vec<u32> = self.tabs.borrow().iter().filter(|t| t.session_keep).filter_map(|t| t.opener).collect();
            let mut by: std::collections::HashMap<String, Vec<(Instant, u32)>> = Default::default();
            for t in self.tabs.borrow().iter() {
                if let (Some(o), true) = (t.owner.clone(), Some(t.id) != cur && t.state == State::Awake && t.view.is_some() && !t.session_keep && !openers.contains(&t.id)) {
                    let ok = hidden.iter().any(|h| h.0 == t.id && !h.2 && !h.3) && !in_use(t) && !t.agent_edit;
                    if ok && t.hidden_since.map(|h| now - h >= self.grace).unwrap_or(true) {
                        by.entry(o).or_default().push((t.owner_used, t.id));
                    }
                }
            }
            for (o, mut v) in by {
                // The current tab counts as one of `per`.
                if v.len() + 1 > per {
                    v.sort();
                    let id = v[0].1;
                    self.note(format!("session {o}: keeps {per} tab(s) awake (LITE_SESSION_AWAKE); its tab {id}, least recently used, put to sleep"));
                    self.sleep(id);
                    return true;
                }
            }
        }
        let keep = env_u64("LITE_AGENT_AWAKE", 2) as usize;
        let agent: Vec<u32> = hidden.iter().filter(|h| h.4 && !h.2 && !h.3).map(|h| h.0).collect();
        if agent.len() > keep {
            let id = agent[0];
            self.note(format!("agent tabs: {} hidden tabs kept awake for agents (limit {keep}); tab {id}, the least recently shown, put to sleep", agent.len()));
            self.sleep(id);
            return true;
        }
        false
    }

    /// prod3 (fault A): web processes older than 3 s that no tab is known to use (after a
    /// tab moved to another site WebKit keeps the old one). An estimate: every awake tab
    /// that is not confirmed is taken to use one of them.
    pub fn leftover_count(&self) -> usize {
        let Some(cg) = self.cg.as_ref() else { return 0 };
        let mut all = web_pids(cg);
        // Key read once per process: a process ending mid-sort changed its key and the sort
        // panicked, aborting lite (found by the cloud run of test_prod6_sessions, 24 Dec).
        all.sort_by_cached_key(|p| start_time(*p));
        all.pop(); // WebKit's spare process
        let claimed: Vec<i32> = self.tabs.borrow().iter().filter(|t| t.confirmed).flat_map(|t| t.web_pids.clone()).collect();
        let unconfirmed = self.tabs.borrow().iter().filter(|t| t.state == State::Awake && !t.confirmed && t.view.is_some()).count();
        let old = all.into_iter().filter(|p| !claimed.contains(p) && age_ms(*p) >= 3000).count();
        old.saturating_sub(unconfirmed)
    }

    /// prod3 (fault A): `go` (litectl look) with leftover web processes waits for the sweep
    /// to end them first (LITE_PRE_SWEEP, default on), at most 2.5 s, then loads. Under
    /// a steady stream of `look` commands the sweep otherwise never found a quiet moment
    /// (it waits while any tab is between pages), and one tab reached the 2 GB cap.
    /// prod3 (fault A): waiting for the sweep before a load is worth it only once memory
    /// is filling: at LITE_PRE_SWEEP_PCT (default 40) % of the unit's limit (hard figure).
    /// Below that the sweep is only started and the page loads at once.
    fn pre_sweep_worth(&self) -> bool {
        let (max, used) = self.hard_mem_mb();
        let pct = env_u64("LITE_PRE_SWEEP_PCT", 40);
        if max == 0 || used * 100 < max * pct {
            self.sweep_soon(0, 0);
            return false;
        }
        true
    }

    pub fn go_after_sweep(&self, r: Request, t0: Instant) {
        let n = self.leftover_count();
        // At most LITE_PRE_SWEEP_MS (default 2000) ms of waiting.
        if n == 0 || t0.elapsed() > Duration::from_millis(env_u64("LITE_PRE_SWEEP_MS", 2000)) || self.quitting.get() {
            if t0.elapsed() > Duration::from_millis(150) {
                self.note(format!("pre-sweep: waited {} ms before loading; {n} leftover process(es) left", t0.elapsed().as_millis()));
            }
            let mut r = r;
            r.args.push("--swept".into());
            return self.handle(r);
        }
        self.sweep_soon(0, 0);
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_millis(100), crate::control::g0("tabs.rs:4249", move || {
            if let Some(a) = me.upgrade() {
                a.go_after_sweep(r, t0);
            }
        }));
    }

    // ------------------------------------------------------------------ memory

    /// Memory thread: every 2 s read the figures and send them to the main thread.
    pub fn start_mem_thread(&self, inbox: Inbox) {
        // prod4 (fault 2): the stuck-page watchdog (see `stall_watchdog`).
        if prod4("LITE_STALL_RECOVER") {
            let me = self.me.clone();
            glib::timeout_add_local(Duration::from_secs(5), crate::control::gm("tabs.rs:4263", move || {
                if let Some(a) = me.upgrade() {
                    a.stall_watchdog();
                }
                glib::ControlFlow::Continue
            }));
        }
        // prod4 (fault 1b): the full reading below runs every 2 s and reads every
        // process's smaps; in a burst of switches memory went from the pressure line to
        // the cap between two readings. This second thread reads only three cgroup files
        // every 250 ms (LITE_PRESSURE_POLL_MS) and wakes the budget at once when the hard
        // figure is at the pressure line, or when the kernel reports memory.high was hit.
        if let (true, Some(cg)) = (prod4("LITE_FAST_PRESSURE"), self.cg.clone()) {
            let inbox = inbox.clone();
            let ms = env_u64("LITE_PRESSURE_POLL_MS", 250).max(50);
            let pct = env_u64("LITE_PRESSURE_PCT", 65);
            std::thread::Builder::new()
                .name("lite-pressure".into())
                .spawn(move || {
                    let mut high_seen = 0u64;
                    loop {
                        std::thread::sleep(Duration::from_millis(ms));
                        let max: u64 = crate::cgroup::read(&cg.root.join("memory.max")).trim().parse().unwrap_or(0);
                        if max == 0 {
                            continue;
                        }
                        let cur = Cg::mem_current(&cg.root);
                        let st = Cg::mem_stat(&cg.root, &["file", "shmem"]);
                        let hard = cur.saturating_sub(st[0].1) + st[1].1;
                        let high: u64 = crate::cgroup::read(&cg.root.join("memory.events"))
                            .lines()
                            .find_map(|l| l.strip_prefix("high ").and_then(|v| v.trim().parse().ok()))
                            .unwrap_or(0);
                        let hit_high = high > high_seen;
                        high_seen = high;
                        if hard * 100 >= max * pct || hit_high {
                            inbox.send(Msg::Pressure(hard / 1_048_576));
                        }
                    }
                })
                .ok();
        }
        // Build 15: watch each page process, for the peak in a crash message and for the
        // runaway guard (LITE_RUNAWAY_GUARD, off as it comes). A page can go from 500 MB to a 2 GB cap in one
        // second, so the unit's figure is read four times a second and, from 40% of the cap
        // on, the page processes twenty times a second (else once a second). The guard ends
        // the process from here: the main thread may be busy, and WebKit itself then tells
        // the right tab, as it does when the kernel ends it (see `out_of_memory`).
        if let Some(cg) = self.cg.clone() {
            // Off as it comes: the kernel ends a runaway just as well, and then the same is said.
            let guard = setting("LITE_RUNAWAY_GUARD", false);
            let inbox = inbox.clone();
            std::thread::Builder::new().name("lite-runaway".into()).spawn(move || {
                let mut n = 0u32;
                let mut pids: Vec<(i32, u64)> = vec![];
                loop {
                    let cap = crate::cgroup::read(&cg.root.join("memory.max")).parse::<u64>().unwrap_or(0) / 1_048_576;
                    let near = cap > 0 && Cg::mem_current(&cg.root) / 1_048_576 * 100 >= cap * 40;
                    std::thread::sleep(Duration::from_millis(if near { 50 } else { 250 }));
                    n = n.wrapping_add(1);
                    if !near && n % 4 != 0 {
                        continue;
                    }
                    // Finding them reads every process of the unit: four times a second at most.
                    if !near || n % 5 == 0 || pids.is_empty() {
                        pids = web_pids(&cg).into_iter().map(|p| (p, age_ms(p))).collect();
                    }
                    let up = crate::mem::watch(&pids, crate::mem::runaway_rise(cap));
                    let Some(&(pid, _, had)) = up.iter().max_by_key(|x| x.1).filter(|_| guard) else { continue };
                    // What the kernel cannot take back by dropping file cache.
                    let used = || {
                        let st = Cg::mem_stat(&cg.root, &["file", "shmem"]);
                        (Cg::mem_current(&cg.root).saturating_sub(st[0].1) + st[1].1) / 1_048_576
                    };
                    if !crate::mem::at_edge(used(), cap) {
                        continue;
                    }
                    // A page that took a lot and now rests, or frees it, is left alone: look again.
                    std::thread::sleep(Duration::from_millis(crate::mem::LOOK_MS));
                    let again = crate::mem::watch(&pids, crate::mem::runaway_rise(cap));
                    let Some(&(_, mb, _)) = again.iter().find(|x| x.0 == pid && x.2 >= had + crate::mem::CLIMB_MB) else { continue };
                    let hard = used();
                    if !crate::mem::at_edge(hard, cap) || !is_web(pid) {
                        continue;
                    }
                    crate::mem::mark_stopped(pid);
                    // SAFETY: a signal to a page process of lite's own, checked just above.
                    unsafe { libc::kill(pid, libc::SIGKILL) };
                    inbox.send(Msg::Note(format!("runaway guard: page process {pid} grew by {mb} MB within 3 s and lite was at {hard} of {cap} MB; stopped")));
                }
            }).ok();
        }
        let cg = self.cg.clone();
        let me_pid = std::process::id() as i32;
        let full = self.set.mem_full;
        std::thread::Builder::new()
            .name("lite-mem".into())
            .spawn(move || loop {
                inbox.send(Msg::Mem(mem_now(cg.as_ref(), me_pid, full)));
                std::thread::sleep(Duration::from_secs(2));
            })
            .ok();
    }

    /// prod4 (fault 1b): the fast check saw pressure; run the budget (at most every
    /// 250 ms; the budget itself puts tabs to sleep).
    pub fn pressure_now(&self, _mb: u64) {
        if self.last_pressure.get().elapsed() < Duration::from_millis(250) {
            return;
        }
        self.last_pressure.set(Instant::now());
        self.budget_pass();
    }

    pub fn got_mem(&self, v: serde_json::Value) {
        self.signed_sync();
        let mut v = v;
        let mb = v["mb"].as_f64().unwrap_or(0.0) as u64;
        let container = v["container_mb"].as_f64().map(|c| c as u64);
        // Round 4 (#100): both figures are shown, labelled, and with LITE_MEM_BUDGET at its
        // default (higher) the budget uses whichever is higher. `lite` budgets on lite's
        // own figure only (round 3).
        let budget = match container {
            Some(c) if self.set.mem_one => c,
            Some(c) if self.set.budget_higher => mb.max(c),
            _ => mb,
        };
        self.total_mb.set(budget);
        let text = match container {
            Some(c) if self.set.mem_one => format!("{c} MB"),
            Some(c) if self.set.mem_both => format!("lite {mb} MB · container {c} MB"),
            _ => format!("{mb} MB"),
        };
        self.mem_label.set_text(&text);
        if let (Some(c), true) = (container, self.set.mem_one) {
            self.mem_label.set_tooltip_text(Some(&format!(
                "{c} MB: lite's whole container as the kernel counts it (memory in use, file cache included, plus swap at its compressed size). Shared pages count once."
            )));
        } else if let Some(c) = container {
            self.mem_label.set_tooltip_text(Some(&format!(
                "lite: {}\ncontainer: the whole cgroup as the kernel counts it (memory in use plus compressed swap, file cache included), {c} MB\nbudget uses {budget} MB",
                v["figure"].as_str().unwrap_or("")
            )));
        }
        v["budget_mb"] = budget.into();
        v["window"] = text.into();
        *self.latest_mem.borrow_mut() = v;
        self.idle_reclaim();
        self.quiet_leftovers();
        // prod3 (fault B2): keep the session file up to date (written only on change).
        if crate::session::enabled() && !self.quitting.get() {
            let list: Vec<(String, String)> = self.tabs.borrow().iter().filter(|t| t.signin.is_none()).map(|t| {
                let u = crate::localmedia::display_uri(&t.uri).unwrap_or_else(|| t.uri.clone());
                (u, t.title.clone())
            }).collect();
            if prod4("LITE_PROD4_SESSION") {
                crate::session::set_posts(self.tabs.borrow().iter().filter(|t| t.post || t.held_post).map(|t| t.uri.clone()).collect());
            }
            // prod8: which session owns each tab, for a restart.
            crate::session::set_owners(self.tabs.borrow().iter().filter(|t| t.signin.is_none()).map(|t| (t.uri.clone(), t.owner.clone().unwrap_or_default())).collect());
            crate::session::update(list);
        }
        // 9: the live figure on a home page, only while it is the shown tab.
        if let (Some(home), Some(v)) = (crate::home::url(), self.current_view()) {
            if self.win.is_visible() && v.uri().as_deref() == Some(home) {
                let (n, awake) = {
                    let t = self.tabs.borrow();
                    (t.len(), t.iter().filter(|t| t.state == State::Awake).count())
                };
                v.evaluate_javascript(&crate::home::memory_js(mb, n, awake), None, None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:4378", |_| {}));
            }
        }
        self.budget_pass();
    }

    /// Round 6 (#145): a console line from WebKit's standard output, for example
    /// "file:///x.html:10:3: CONSOLE JS ERROR ReferenceError: ...". It names no tab, so
    /// it goes to every tab whose address the line starts with. Only errors are kept
    /// unless lite runs with --debug.
    pub fn console_line(&self, line: &str) {
        let Some((loc, rest)) = line.split_once(": CONSOLE ") else { return };
        let is_err = rest.contains(" ERROR ");
        if !is_err && !self.debug {
            return;
        }
        let mut found = vec![];
        for t in self.tabs.borrow().iter() {
            if !t.uri.is_empty() && loc.starts_with(t.uri.as_str()) {
                found.push(t.id);
            }
        }
        // A script file from another address: give it to the shown tab.
        if found.is_empty() {
            found.extend(self.current.get());
        }
        for id in found {
            self.push_console(id, format!("(engine) {} ({})", rest.chars().take(400).collect::<String>(), loc.chars().take(120).collect::<String>()));
        }
    }

    /// Add one line to tab `id`'s console record (at most 100 kept).
    pub fn push_console(&self, id: u32, line: String) {
        self.with(id, |t| {
            t.console.push_back(line);
            while t.console.len() > 100 {
                t.console.pop_front();
            }
        });
    }

    // ------------------------------------------------------------------ chrome

    pub fn refresh_label(&self, id: u32) {
        let is_vertical = crate::prefs::tab_layout() != "horizontal";
        self.with(id, |t| {
            let mark = match t.state {
                State::Awake => "",
                State::Frozen => "❄ ",
                State::Asleep => "☾ ",
                State::Crashed => "⚠ ",
            };
            // Round 9 (LITE_MUTE): a muted tab shows a crossed speaker.
            let muted = t.view.as_ref().map(|v| v.is_muted()).unwrap_or(false);
            let keep = if muted { "🔇 " } else if t.playing { "♪ " } else if t.edited { "✎ " } else { "" };
            let name = if t.title.is_empty() { &t.uri } else { &t.title };
            let max_chars = if is_vertical { 32 } else { 22 };
            let short: String = name.chars().take(max_chars).collect();
            // prod6: an agent session's tab shows its session's name first.
            let who = match t.owner.as_deref().filter(|_| true) { Some(o) => format!("[{}] ", o.chars().take(8).collect::<String>()), None if t.signin.is_some() => "[sign-in] ".into(), None => String::new() };
            t.label.set_text(&format!("{who}{mark}{keep}{short}"));
            t.button.set_tooltip_text(Some(&format!("{} - {}", t.state.name(), name)));
            if t.state == State::Asleep { t.button.add_css_class("tab-asleep"); } else { t.button.remove_css_class("tab-asleep"); }
            if t.state == State::Frozen { t.button.add_css_class("tab-frozen"); } else { t.button.remove_css_class("tab-frozen"); }
        });
        let cur = self.current.get();
        for t in self.tabs.borrow().iter() {
            if Some(t.id) == cur {
                t.button.add_css_class("current");
            } else {
                t.button.remove_css_class("current");
            }
        }
        crate::ui::sync_tab_stacks(self);
    }

    /// The address of the page that crashed in tab `id`: its view has forgotten it.
    fn crashed_uri(&self, id: u32) -> Option<String> {
        self.with(id, |t| (t.state == State::Crashed).then(|| if t.committed_uri.is_empty() { t.uri.clone() } else { t.committed_uri.clone() })).flatten()
    }

    /// Tab `id` has just crashed: the bar shows which page it was.
    fn crash_addr(&self, id: u32) {
        if self.current.get() == Some(id) {
            self.refresh_chrome();
        }
    }

    /// The page processes of tab `id` (with those of the pop-ups and opener it shares one
    /// with), and those of every other tab.
    fn pids_of(&self, id: u32) -> (Vec<i32>, Vec<i32>) {
        let group = self.with(id, |t| t.group).flatten();
        let (mut own, mut others) = (vec![], vec![]);
        for t in self.tabs.borrow().iter() {
            let mine = t.id == id || (group.is_some() && (t.group == group || Some(t.id) == group));
            if mine { &mut own } else { &mut others }.extend(t.web_pids.iter().copied());
        }
        (own, others)
    }

    pub fn refresh_chrome(&self) {
        let Some(id) = self.current.get() else { return };
        let uri = self.with(id, |t| t.uri.clone()).unwrap_or_default();
        let v = self.view_of(id);
        let now = self.crashed_uri(id).or_else(|| v.as_ref().and_then(|v| v.uri()).map(|s| s.to_string())).unwrap_or(uri);
        crate::ui::show_in_bar(self, id, &crate::ui::shown_addr(&now));
        // prod9 (H5): the loading line follows the shown tab.
        if crate::ui::polish_on() {
            let p = v.as_ref().filter(|v| v.is_loading()).map(|v| v.estimated_load_progress().clamp(0.05, 0.99)).unwrap_or(0.0);
            self.addr.set_progress_fraction(p);
        }
        self.refresh_mode_switch();
        self.back.set_sensitive(v.as_ref().map(|v| v.can_go_back()).unwrap_or(false));
        self.fwd.set_sensitive(v.as_ref().map(|v| v.can_go_forward()).unwrap_or(false));
        self.refresh_label(id);
    }

    /// How much of the tracker list is refused in tab `id` at `uri`.
    pub fn blocking(&self, id: u32, uri: &str) -> Block {
        let s = site(uri);
        let (agent, off) = self.with(id, |t| (t.owner.is_some(), t.unblocked.as_deref() == Some(s.as_str()))).unwrap_or((false, false));
        if off || (agent && self.site_notes.borrow().unblocked(&s)) {
            Block::Nothing
        } else if trackers_forced().unwrap_or(agent || self.modes.borrow().block) {
            Block::Full
        } else {
            Block::Frames
        }
    }

    /// "Block trackers" in the window's Full / Light menu. Open pages follow from their next
    /// request on; nothing is loaded again.
    pub fn toggle_block(&self) {
        let on = !self.modes.borrow().block;
        if let Err(e) = self.modes.borrow_mut().set_block(on) {
            self.note(format!("could not save the choice to block trackers: {e}"));
        }
        self.note(format!("trackers in a person's own tabs: {}", if on { "blocked" } else { "not blocked" }));
        self.filters_again();
    }

    /// Build 15: the page of tab `id` ran out of memory (the kernel, WebKit or lite's guard
    /// ended its process). It is loaded again by itself once: not again for the same address,
    /// and not twice in 60 s. In an agent's tab with trackers blocked that one time is without
    /// blocking (some pages take memory without end when a request is refused), and the site
    /// is noted. Otherwise the tab stays crashed and says why.
    fn out_of_memory(&self, id: u32, v: &WebView, peak: u64, stopped: bool) {
        if self.set.kill_leftovers && self.set.leftover_check {
            self.clear_leftovers(id, "crash");
        }
        let uri = self.with(id, |t| if t.committed_uri.is_empty() { t.uri.clone() } else { t.committed_uri.clone() }).unwrap_or_default();
        let st = site(&uri);
        let blocking = self.blocking(id, &uri);
        let hosts = crate::netlog::blocked_hosts(id);
        let shown = self.current.get() == Some(id);
        let (agent, again, twice) = self.with(id, |t| {
            let free = t.mem_reload.as_ref().map(|(at, u)| at.elapsed() > Duration::from_secs(60) && !same_addr(u, &uri)).unwrap_or(true);
            // A sent form is never sent again by itself; a person's hidden tab waits for them.
            (t.owner.is_some(), free && !t.post && t.signin.is_none() && (shown || t.owner.is_some()), !free)
        }).unwrap_or((false, false, false));
        let heal = again && agent && blocking == Block::Full;
        let mb = if peak > 0 { format!(", peak {peak} MB") } else { String::new() };
        let what = format!("out of memory{}{mb}{}", if twice { " again" } else { "" }, if stopped { ", stopped by lite" } else { "" });
        self.note(format!("tab {id}: {what}; trackers blocked: {blocking:?}; refused hosts: {}", if hosts.is_empty() { "none seen".into() } else { hosts.join(", ") }));
        if heal {
            self.site_notes.borrow_mut().set_unblocked(&st, true);
        } else if agent && twice && blocking == Block::Nothing {
            // Blocking was not the cause.
            self.site_notes.borrow_mut().set_unblocked(&st, false);
        }
        let s = v.session_state();
        let why = format!("{what}; not loaded again by itself; litectl reload {id}");
        self.with(id, |t| {
            t.session = s;
            t.group = None;
            t.state = State::Crashed;
            t.counts[2] += 1;
            t.crash_said = true;
            if again {
                t.mem_reload = Some((Instant::now(), uri.clone()));
                t.reloading = true;
                if heal {
                    t.unblocked = Some(st.clone());
                }
                t.crash_note = Some(format!("tab {id} crashed ({what}); lite loaded it again, {}", if heal { "this time with tracker blocking off for this site" } else { "once" }));
            } else {
                t.crash_note = Some(format!("tab {id} crashed ({what}); not loaded again by itself; litectl reload {id}"));
                t.crash_why = Some(why);
                let text = format!("This page used too much memory and was stopped{}.\n{}Lite will not load it again by itself.",
                    if twice { ", twice" } else { "" }, if peak > 0 { format!("It reached {peak} MB. ") } else { String::new() });
                crate::ui::crash_show(&t.crash_box, &text, blocking == Block::Full);
            }
        });
        self.refresh_label(id);
        self.crash_addr(id);
        if again {
            let me = self.me.clone();
            glib::timeout_add_local_once(Duration::from_millis(150), crate::control::g0("tabs.rs out_of_memory", move || {
                let Some(a) = me.upgrade() else { return };
                if a.with(id, |t| t.state == State::Crashed && t.reloading).unwrap_or(false) {
                    a.with(id, |t| t.state = State::Asleep);
                    a.spawn_load(id, None);
                }
            }));
        }
    }

    /// "Reload without tracker blocking" on a crashed tab.
    pub fn reload_unblocked(&self, id: u32) {
        self.with(id, |t| t.unblocked = Some(site(if t.committed_uri.is_empty() { &t.uri } else { &t.committed_uri })));
        self.reload(id);
    }

    /// Reload button on a crashed tab, and toolbar reload on any tab.
    pub fn reload(&self, id: u32) {
        self.with(id, |t| {
            t.crash_note = None;
            t.held_post = false;
        });
        let st = self.with(id, |t| t.state);
        match st {
            Some(State::Crashed) => {
                let s = self.with(id, |t| t.session.take()).flatten();
                self.with(id, |t| t.state = State::Asleep);
                match s {
                    Some(s) => self.spawn_view(id, Load::Restore(s)),
                    None => {
                        let u = self.with(id, |t| t.uri.clone()).unwrap_or_default();
                        self.spawn_view(id, Load::Uri(u))
                    }
                }
            }
            Some(State::Awake) => {
                if let Some(v) = self.view_of(id) {
                    v.reload()
                }
            }
            _ => self.show(id, None),
        }
    }

    // ------------------------------------------------------------------ control (B2)

    /// Short per-tab line for `tabs` (15 tabs must fit in the 4,000-character cap).
    /// The tab's cgroup is always <lite cgroup>/t<id>.
    pub fn tab_json(&self, t: &Tab) -> serde_json::Value {
        let cg_dir = self.cg.as_ref().map(|c| c.tab_dir(t.id));
        let mut keep = vec![];
        let mut ignored = vec![];
        let counts = t.marks_count(self.set.mark_rule);
        if t.edited {
            if counts { keep.push("edited") } else { ignored.push("edited") }
        }
        if t.playing {
            keep.push("playing");
        }
        if t.view.as_ref().map(|v| v.is_muted()).unwrap_or(false) {
            keep.push("muted");
        }
        if t.agent {
            keep.push("agent");
        }
        // prod3: an agent's fill (bounded, see prod3_budget) and the pressure rule.
        if t.agent_edit {
            keep.push("agent-filled");
        }
        if t.slept_for_memory && t.state == State::Asleep {
            keep.push("slept-for-memory");
        }
        if t.post {
            if counts { keep.push("form-answer") } else { ignored.push("form-answer") }
        }
        let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
        serde_json::json!({
            "id": t.id, "state": t.state.name(), "vis": self.current.get() == Some(t.id),
            "title": cut(&t.title, 40), "uri": cut(&t.uri, 70), "keep": keep, "conf": t.confirmed,
            "marks_ignored": if ignored.is_empty() { serde_json::Value::Null } else { serde_json::json!(ignored) },
            "touched": t.touched, "loading": t.view.as_ref().map(|v| v.is_loading()).unwrap_or(false),
            "mode": t.mode.name(),
            "cg_mb": cg_dir.as_ref().filter(|d| d.exists()).map(|d| Cg::mem_current(d) / 1_048_576),
            "sw": t.last_switch.as_ref().map(|(f, ms)| format!("{f} {ms}ms")),
            "res": format!("{} started, {} finished", t.res[0], t.res[1]),
            "why": t.crash_why,
        })
    }

    /// Round 5: one short record per tab for `tabs`.
    pub fn tab_short(&self, t: &Tab) -> serde_json::Value {
        let host = t.uri.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("");
        let host = host.strip_prefix("www.").unwrap_or(host);
        let host = if t.uri.starts_with("file:") { "file" } else if t.uri.starts_with("about:") { "about" } else { host };
        let title: String = t.title.chars().take(32).collect();
        let mut v = serde_json::json!({"id": t.id, "state": t.state.name(), "title": title,
            "site": host.chars().take(30).collect::<String>()});
        if self.current.get() == Some(t.id) {
            v["vis"] = true.into();
        }
        if let Some(w) = &t.crash_why {
            v["why"] = w.clone().into();
        }
        v
    }

    /// fix2 (bug 5): `back`. Goes back one page in the shown tab and replies once the
    /// earlier page is there (address changed and not loading, 5 s at most). With no
    /// earlier page, or a tab that is not awake, nothing is done and the reply says why.
    fn back_cmd(&self, target: Option<u32>, tx: std::sync::mpsc::Sender<serde_json::Value>) {
        let Some(id) = target else {
            let _ = tx.send(serde_json::json!({"ok":false,"error":"no tab","next":"litectl tabs # or open a page: litectl open ADDRESS"}));
            return;
        };
        let Some(v) = self.view_of(id).filter(|_| self.with(id, |t| t.state == State::Awake).unwrap_or(false)) else {
            let _ = tx.send(serde_json::json!({"ok":false,"tab":id,"error":format!("tab {id} is not awake; nothing was done"),"next":format!("litectl tab {id}")}));
            return;
        };
        if !v.can_go_back() {
            let _ = tx.send(serde_json::json!({"ok":false,"tab":id,"error":"no earlier page in this tab's history; nothing was done",
                "next":"litectl tabs # an earlier page may be in another tab; or litectl open ADDRESS"}));
            return;
        }
        self.touch(id, "back");
        let before = v.uri().map(|u| u.to_string()).unwrap_or_default();
        v.go_back();
        let t0 = Instant::now();
        // Poll every 100 ms: done when the address has changed and loading has stopped.
        glib::timeout_add_local(Duration::from_millis(100), crate::control::gm("tabs.rs:4570", move || {
            let now = v.uri().map(|u| u.to_string()).unwrap_or_default();
            let done = now != before && !v.is_loading();
            if done || t0.elapsed() > Duration::from_secs(5) {
                let mut o = serde_json::json!({"ok":true,"tab":id,"did":"went back one page","page":"new","untrusted":true,"url":now});
                if !done {
                    o["busy"] = "the earlier page was still loading after 5 s".into();
                }
                let _ = tx.send(o);
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        }));
    }

    pub fn handle(&self, r: Request) {
        let mut r = r;
        // signed.rs: with LITE_AGENT_ONLY a command with no session (or a name that is not one)
        // is an agent's too. An agent's command waits for the block list to be in force.
        if r.session.is_none() && crate::signed::agent_only() {
            r.session = Some("agent".into());
        }
        if r.session.is_some() {
            self.signed_sync();
            let Some(ready) = self.listed_ready(r) else { return };
            r = ready;
        }
        // prod4 (fault 1e): a tab that crashed since the last reply is named in this one
        // (`note: tab N crashed (out of memory); reload N`), once.
        if prod4("LITE_CRASH_NOTE") && !matches!(r.cmd.as_str(), "mem" | "log" | "quit") {
            // prod8 (tester 5 item 3, LITE_CRASH_OWNER): only the note of a tab this
            // request's session owns (no LITE_SESSION: tabs no session owns) is taken, so
            // the owning session is told, once, and not whichever client asks first.
            let own = true;
            let sess = r.session.clone();
            let notes: Vec<String> = self.tabs.borrow_mut().iter_mut()
                .filter(|t| !own || t.owner == sess)
                .filter_map(|t| t.crash_note.take()).collect();
            if !notes.is_empty() {
                let note = notes.join("; ");
                let (tx, rx) = std::sync::mpsc::channel::<serde_json::Value>();
                let orig = std::mem::replace(&mut r.reply, tx);
                std::thread::spawn(move || {
                    if let Ok(mut v) = rx.recv() {
                        if let Some(o) = v.as_object_mut() {
                            let old = o.get("note").and_then(|x| x.as_str()).map(String::from);
                            o.insert("note".into(), match old { Some(n) => format!("{note}; {n}"), None => note }.into());
                        }
                        let _ = orig.send(v);
                    }
                });
            }
        }
        // prod5 (fault 1): internal errors the inbox guard caught go into lite's log.
        let caught: Vec<String> = crate::control::CAUGHT.with(|c| c.borrow_mut().drain(..).collect());
        for e in caught {
            self.note(format!("internal error caught (the browser kept running): {e}"));
        }
        // prod5 (fault 1, tests only): LITE_TEST_PANIC=on adds `test-panic`, which panics
        // inside the handler, to prove the guard turns it into an error reply.
        if r.cmd == "test-panic" && setting("LITE_TEST_PANIC", false) {
            let v: Vec<u32> = vec![];
            let _ = v[r.args.len() + 1];
        }
        if r.cmd != "mem" && r.cmd != "tabs" && r.cmd != "log" {
            self.last_cmd.set(Instant::now());
            self.idle_done.set(false);
            self.quiet_done.set(false);
        }
        // prod6 (sessions): route by the request's session first (sessions.rs): a named
        // session acts on its own tabs only (its pin is set to its current tab here); the
        // default session keeps acting on the shown tab, but not on a session's tab.
        // prod6 (LITE_ADDR_GUARD): an address that is malformed (`htp:/x`) or not a web
        // address (`javascript:...`) is refused, not sent to the search engine as words.
        if matches!(r.cmd.as_str(), "open" | "go" | "look") {
            if let Some(e) = r.args.first().filter(|a| !a.starts_with("--")).and_then(|a| crate::ui::bad_address(a)) {
                let _ = r.reply.send(serde_json::json!({"ok":false,"error":e,
                    "next":"litectl look https://example.org # a whole web address like this, or plain words in quotes to search"}));
                return;
            }
        }
        if matches!(r.cmd.as_str(), "open" | "go") {
            let u = crate::ui::to_url(r.args.first().map(|s| s.as_str()).unwrap_or(""));
            if let Some(v) = self.signed_address(&mut r, &u) {
                let _ = r.reply.send(v);
                return;
            }
        }
        #[cfg(target_os = "linux")]
        if r.cmd == "fetch" {
            return self.fetch_cmd(&r.args, r.reply.clone());
        }
        if r.cmd == "signin" {
            return self.signin(&r);
        }
        if r.cmd == "op" {
            return self.onepass_admin(&r);
        }
        if r.cmd == "confirm" {
            let _ = r.reply.send(crate::signed::confirm_cmd(&r));
            return;
        }
        let Some(r) = self.session_route(r) else { return };
        if let Some(v) = self.signed_gate(&r) {
            let _ = r.reply.send(v);
            return;
        }
        // prod5 (fault 2, LITE_PIN): a request pinned to tab N (a later step of a `look`,
        // `steps` or `form`) acts on tab N or is refused; it never acts on whatever tab
        // another client has since shown. Commands that act through `drive` (page
        // commands), `go` and `back` run on tab N even while it is hidden, if awake. Others
        // are refused unless tab N is still shown.
        if let (Some(n), true) = (r.pin, true) {
            let free = matches!(r.cmd.as_str(), "tabs" | "mem" | "log" | "quit" | "open" | "tab" | "close" | "help" | "history" | "downloads");
            if !free {
                let st = self.with(n, |t| (t.state == State::Awake && t.view.is_some(), held_by_other(t, r.client.as_deref())));
                let shown = self.current.get() == Some(n);
                let hidden_ok = matches!(r.cmd.as_str(), "snapshot" | "read" | "click" | "fill" | "press" | "console" | "net" | "wait" | "find" | "outline" | "look" | "upload" | "scripts" | "query" | "data" | "crawlpage" | "pictures" | "fieldinfo" | "hiddenfield" | "go" | "settle" | "pagestate")
                    // prod6: a session's commands all act on its own tab, shown or not.
                    || (r.session.is_some());
                // prod6 finishing (LITE_MODE_PINNED): `mode` acts on the tab its client
                // was working on (its site's saved mode), shown or hidden, awake or
                // asleep. It was refused when a person had switched tabs meanwhile, which
                // left `noscripts` saved for the site (22% refusals in the sessions test).
                let mode_any = r.cmd == "mode";
                // prod8 (LITE_RELOAD_CRASHED): `reload N` is what a crashed tab's note tells
                // its session to run; it was refused here because a crashed tab is not
                // awake. Reload starts a crashed or sleeping tab again, so it may run.
                let reload_any = r.cmd == "reload";
                // Build 15: a crashed tab's records are lite's own and need no page.
                let record = records(&r.cmd) && self.with(n, |t| t.state == State::Crashed).unwrap_or(false);
                let st = if mode_any || reload_any || record { st.map(|(_, held)| (true, held)) } else { st };
                let hidden_ok = hidden_ok || mode_any || reload_any || record;
                let err = match st {
                    None => Some(format!("tab {n}, where this command was working, has been closed; nothing more was done")),
                    Some((_, true)) => Some(format!("tab {n}, where this command was working, was loaded with another address by another litectl; nothing more was done")),
                    Some((false, _)) => Some(format!("tab {n}, where this command was working, is asleep or frozen now (another command showed another tab); nothing more was done")),
                    Some((true, _)) if !shown && !hidden_ok => Some(format!("tab {n}, where this command was working, is no longer the shown tab; nothing more was done")),
                    _ => None,
                };
                if let Some(e) = err {
                    let _ = r.reply.send(serde_json::json!({"ok":false,"error":e,"tab":n,"next":format!("litectl tab {n} # then the command again")}));
                    return;
                }
                if let Some(c) = r.client.clone() {
                    self.with(n, |t| t.in_use_by = Some(c));
                }
            }
        }
        let reply = |v: serde_json::Value| {
            let _ = r.reply.send(v);
        };
        let arg_id = || r.args.first().and_then(|a| a.trim_start_matches('t').parse::<u32>().ok());
        // prod5 (fault 6, LITE_URL_CHECK): `open`/`go` refuse an address that is not a
        // usable web address (`ht!tp://::`), instead of loading nothing and saying ok.
        if matches!(r.cmd.as_str(), "open" | "go") {
            if let Some(a0) = r.args.first() {
                let u = crate::ui::to_url(a0);
                if let Err(why) = usable_url(&u) {
                    let _ = r.reply.send(serde_json::json!({"ok":false,"error":format!("not a usable address ({why}); nothing was opened"),
                        "next":"litectl look https://example.org # a full address like this, or words to search for"}));
                    return;
                }
            }
        }
        match r.cmd.as_str() {
            "open" => {
                let u = r.args.first().cloned().unwrap_or_else(|| {
                    if r.session.is_none() {
                        crate::home::new_tab_url()
                    } else {
                        "about:blank".into()
                    }
                });
                record_agent_search(&u);
                // prod8: room first, under the default session's cap.
                let room = if r.session.is_none() { self.default_room() } else { None };
                let id = self.open(&crate::ui::to_url(&u));
                if r.session.is_none() {
                    self.default_cmd_tab.set(Some(id));
                    self.with(id, |t| { t.by_ctl = true; t.owner_used = Instant::now(); });
                }
                let mut v = serde_json::json!({"ok":true,"tab":id});
                if let Some(n) = room {
                    v["note"] = n.into();
                }
                reply(v);
            }
            // Round 9 (LITE_OPEN_REUSE, default on): load an address in the shown tab
            // instead of a new one, unless that tab has edited forms, a sent form answer,
            // or is not awake; then it opens a new tab as `open` does. litectl's `steps`
            // and `look` use it for their `open` steps.
            "go" => {
                // prod3 (fault A): end leftover web processes before the next page.
                if !r.args.iter().any(|a| a == "--swept") && self.leftover_count() > 0 && self.pre_sweep_worth() {
                    return self.go_after_sweep(r, Instant::now());
                }
                record_agent_search(r.args.first().map(|s| s.as_str()).unwrap_or(""));
                let u = crate::ui::to_url(r.args.first().map(|s| s.as_str()).unwrap_or("about:blank"));
                // prod6: the default session does not load over a session's tab.
                let reuse = !r.args.iter().any(|a| a == "--new-tab");
                // prod5 (fault 2): a pinned `go` loads in its own tab (checked above); an
                // unpinned one does not load over a tab another running litectl is using.
                let pinned = r.pin.filter(|_| true);
                let me = r.client.clone();
                let mut taken = None;
                let cur = pinned.or(self.current.get()).filter(|id| {
                    self.with(*id, |t| {
                        let other = held_by_other(t, me.as_deref());
                        if other { taken = Some(t.id); }
                        t.state == State::Awake && !t.edited && !t.post && t.view.is_some() && !other
                    }).unwrap_or(false)
                });
                // prod6 (LITE_GO_ASLEEP): the shown tab is asleep (a burst's wake is still
                // settling, or memory pressure slept it): load the address into it as it
                // wakes, instead of opening a new tab each time (tabs piled up to 84 in the
                // burst soak, against 31-39 on prod5).
                let sleepy = (cur.is_none() && reuse)
                    .then(|| pinned.or(self.current.get())).flatten()
                    .filter(|id| self.with(*id, |t| t.state == State::Asleep && t.view.is_none() && !t.edited && !t.post && !t.held_post && !held_by_other(t, me.as_deref())).unwrap_or(false));
                if let Some(id) = sleepy {
                    if prod4("LITE_PROD4_LOADING") {
                        self.with(id, |t| { t.go_wait = Some((Instant::now(), u.clone())); t.go_fail = None; t.last_go = Some(u.clone()); });
                    }
                    self.wake_hidden(id, Some(u.clone()));
                    if self.current.get() == Some(id) {
                        // Shown: not hidden (wake_hidden marks a tab hidden for the budget).
                        self.with(id, |t| t.hidden_since = None);
                        if let Some(page) = self.with(id, |t| t.page.clone()) {
                            self.stack.set_visible_child(&page);
                        }
                        self.refresh_chrome();
                    }
                    if let Some(c) = me.clone().filter(|_| true) {
                        self.with(id, |t| t.in_use_by = Some(c));
                    }
                    reply(serde_json::json!({"ok":true,"tab":id,"reused":"yes (it was asleep; woken with this address)"}));
                    return;
                }
                match (reuse, cur.and_then(|id| self.view_of(id).map(|v| (id, v)))) {
                    (true, Some((id, v))) => {
                        if prod4("LITE_PROD4_LOADING") {
                            self.with(id, |t| { t.go_wait = Some((Instant::now(), u.clone())); t.go_fail = None; t.last_go = Some(u.clone()); });
                        }
                        // prod6 (LITE_MODE_RACE): the right scripts setting before the load
                        // starts, so a new process for the next site is made with it.
                        {
                            self.apply_mode(id, &u);
                        }
                        // prod8: a tab still queued for its first load gets `u` as that load.
                        self.load_in(id, &v, &u);
                        if let Some(c) = me.clone().filter(|_| true) {
                            self.with(id, |t| t.in_use_by = Some(c));
                        }
                        reply(serde_json::json!({"ok":true,"tab":id,"reused":"yes"}));
                    }
                    _ => {
                        // prod3 (fault D2): say why the shown tab was not used.
                        let why = self.current.get().and_then(|c| self.with(c, |t| {
                            if t.edited { Some(format!("opened tab {{}}: tab {c} has text a person typed, which loading there would lose")) }
                            else if t.post { Some(format!("opened tab {{}}: tab {c} shows the answer to a sent form")) }
                            else { None }
                        })).flatten();
                        // prod8: room first, under the default session's cap.
                        let room = if r.session.is_none() { self.default_room() } else { None };
                        let id = self.open(&u);
                        if r.session.is_none() {
                            self.with(id, |t| { t.by_ctl = true; t.owner_used = Instant::now(); });
                        }
                        // prod5 (fault 6): a new tab's asked address is waited for too, so
                        // its failure (dead host, refused port) is reported to reads.
                        if prod4("LITE_PROD4_LOADING") && u != "about:blank" {
                            self.with(id, |t| { t.go_wait = Some((Instant::now(), u.clone())); t.go_fail = None; t.last_go = Some(u.clone()); });
                        }
                        let mut v = serde_json::json!({"ok":true,"tab":id});
                        if let (true, Some(w)) = (reuse, why) {
                            v["note"] = w.replacen("{}", &id.to_string(), 1).into();
                        }
                        if let Some(n) = room {
                            v["note"] = match v["note"].as_str() { Some(o) => format!("{o}; {n}"), None => n }.into();
                        }
                        if let Some(c) = me.clone().filter(|_| true) {
                            self.with(id, |t| t.in_use_by = Some(c));
                            if let Some(o) = taken {
                                v["note"] = format!("opened tab {id}: tab {o} is in use by another litectl command").into();
                            }
                        }
                        reply(v);
                    }
                }
            }
            // Round 9 (LITE_MUTE, default on): mute [N] [on|off]; no on/off flips it.
            "mute" => {
                let id = r.args.iter().find_map(|a| a.trim_start_matches('t').parse::<u32>().ok()).or(self.target_of(&r));
                let want = r.args.iter().find_map(|a| match a.as_str() { "on" => Some(true), "off" => Some(false), _ => None });
                match id.and_then(|id| self.view_of(id).map(|v| (id, v))) {
                    Some((id, v)) => {
                        let m = want.unwrap_or(!v.is_muted());
                        v.set_is_muted(m);
                        self.refresh_label(id);
                        let playing = self.with(id, |t| t.playing).unwrap_or(false);
                        reply(serde_json::json!({"ok":true,"tab":id,"did": if m {"muted"} else {"sound on"},
                            "note": if playing {"this tab is playing sound"} else {"this tab is not playing sound now"}}))
                    }
                    None => reply(serde_json::json!({"ok":false,"error":"no such tab, or it is asleep","next":"litectl tabs"})),
                }
            }
            "downloads" => {
                if !crate::downloads::enabled() {
                    return reply(serde_json::json!({"ok":false,"error":"downloads list is off (LITE_DOWNLOADS=off)"}));
                }
                reply(serde_json::json!({"ok":true,"untrusted":true,"downloads":crate::downloads::list(0),
                    "note":"names and addresses come from the page"}))
            }
            "autofill" => {
                let id = self.target_of(&r);
                let query = r.args.join(" ").trim().to_string();
                self.onepass_autofill(id, query, r.reply);
                return;
            }
            "tabs" => {
                let counts = |s: State| self.tabs.borrow().iter().filter(|t| t.state == s).count();
                let counts = serde_json::json!({
                    "awake":counts(State::Awake),"frozen":counts(State::Frozen),
                    "asleep":counts(State::Asleep),"crashed":counts(State::Crashed)});
                if !self.set.tabs_pages {
                    let v: Vec<_> = self.tabs.borrow().iter().map(|t| self.tab_json(t)).collect();
                    return reply(serde_json::json!({"ok":true,"tabs":v,"counts":counts}));
                }
                // Round 4 (#104): whole records only, in pages that fit the reply cap.
                // The shown tab comes first on every page; `--from ID` starts the rest
                // of the list at that tab.
                let from_arg = r.args.iter().position(|a| a == "--from").map(|i| r.args.get(i + 1).cloned().unwrap_or_default());
                let mut from = from_arg.as_ref().and_then(|a| a.trim_start_matches('t').parse::<u32>().ok());
                // prod4 (minor): `--from N` starts at the first tab numbered N or above
                // (tab 1 may be closed), so `tabs --from 1` lists from the start.
                if prod4("LITE_PROD4_REPLIES") {
                    if let Some(f) = from {
                        from = self.tabs.borrow().iter().map(|t| t.id).filter(|i| *i >= f).min().or(Some(f));
                    }
                }
                let long = !self.set.tabs_short || r.args.iter().any(|a| a == "--long");
                if self.set.tabs_short {
                    if let Some(a) = &from_arg {
                        let known = from.map(|f| self.tabs.borrow().iter().any(|t| t.id == f)).unwrap_or(false);
                        if !known {
                            return reply(serde_json::json!({"ok":false,"error":format!("no tab {a}"),"next":"litectl tabs"}));
                        }
                    }
                }
                let all: Vec<serde_json::Value> = self
                    .tabs
                    .borrow()
                    .iter()
                    .map(|t| if long { self.tab_json(t) } else { self.tab_short(t) })
                    .collect();
                let cur = self.current.get();
                let shown: Option<serde_json::Value> = all.iter().find(|t| cur.is_some() && t["id"].as_u64() == cur.map(|c| c as u64)).cloned();
                let rest: Vec<&serde_json::Value> = all.iter().filter(|t| t["id"].as_u64() != cur.map(|c| c as u64)).collect();
                let start = match from {
                    Some(f) => rest.iter().position(|t| t["id"].as_u64() == Some(f as u64)).unwrap_or(rest.len()),
                    None => 0,
                };
                let mut page: Vec<serde_json::Value> = shown.into_iter().collect();
                let mut used: usize = page.iter().map(|t| t.to_string().chars().count() + 1).sum();
                let mut next = None;
                for t in rest.iter().skip(start) {
                    let n = t.to_string().chars().count() + 1;
                    // Keep the reply well under the 4,000-character cap; at least one
                    // tab besides the shown one goes on each page so paging moves on.
                    if used + n > TABS_PAGE_CHARS && page.len() > usize::from(cur.is_some()) {
                        next = t["id"].as_u64();
                        break;
                    }
                    used += n;
                    page.push((*t).clone());
                }
                let mut v = serde_json::json!({"ok":true,"tabs":page,"counts":counts,"total":all.len()});
                if let Some(n) = next {
                    v["more"] = format!("more tabs: litectl tabs --from {n}").into();
                }
                // prod3 (fault B2): say that tabs came back from the last session.
                // prod4: only while some of those tabs are still asleep and not woken.
                let left = self.tabs.borrow().iter().filter(|t| t.from_session).count();
                if let Some((n, m)) = self.restored.borrow().as_ref() {
                    if !prod4("LITE_PROD4_SESSION") {
                        v["note"] = m.clone().into();
                        v["restored"] = (*n).into();
                    } else if left > 0 {
                        v["note"] = if left == *n { m.clone() } else { format!("{left} of {n} tab(s) reopened asleep from the last session are not loaded yet; `tab N` loads one") }.into();
                        v["restored"] = left.into();
                    }
                }
                reply(v);
            }
            "tab" => match arg_id() {
                Some(id) => self.show(id, Some(r.reply.clone())),
                None => reply(serde_json::json!({"ok":false,"error":"tab needs a number","next":"litectl tabs"})),
            },
            "close" => match arg_id() {
                Some(id) if self.close(id) => reply(serde_json::json!({"ok":true,"closed":id})),
                _ => reply(serde_json::json!({"ok":false,"error":"no such tab","next":"litectl tabs"})),
            },
            "mem" => {
                let mut v = mem_now(self.cg.as_ref(), std::process::id() as i32, self.set.mem_full);
                v["ok"] = true.into();
                // Round 4 (#100): what the window shows and what the budget uses (from the
                // last 2-second reading).
                if self.set.mem_one && v["container_mb"].is_number() {
                    let last = self.latest_mem.borrow();
                    v["pss_mb"] = v["mb"].clone();
                    v["mb"] = v["container_mb"].clone();
                    v["figure"] = "container: memory.current + swap x zram ratio".into();
                    v["budget_mb"] = last["budget_mb"].clone();
                    v["window"] = last["window"].clone();
                    if let Some(o) = v.as_object_mut() {
                        o.remove("container_mb");
                        o.remove("unmapped_shmem_mb");
                    }
                } else if self.set.mem_both {
                    let last = self.latest_mem.borrow();
                    v["lite_mb"] = v["mb"].clone();
                    v["budget_mb"] = last["budget_mb"].clone();
                    v["window"] = last["window"].clone();
                }
                // Round 9 (ledger 192): the container's own charge, held by no group.
                if let Some(cg) = self.cg.as_ref() {
                    let (gap, dying) = cg.top_gap();
                    v["unowned_mb"] = (gap / 1_048_576).into();
                    v["removed_groups_kept"] = dying.into();
                }
                v["tabs"] = self
                    .tabs
                    .borrow()
                    .iter()
                    .map(|t| serde_json::json!({"id":t.id,"state":t.state.name(),
                        "cg_mb": self.cg.as_ref().map(|c| Cg::mem_current(&c.tab_dir(t.id))/1_048_576)}))
                    .collect();
                // Mac: no cgroups, but WebKit names each page's process. `pss_mb` is the
                // footprint there, as `figure` says.
                #[cfg(target_os = "macos")]
                if v["pss_mb"].is_null() {
                    v["pss_mb"] = v["mb"].clone();
                }
                #[cfg(target_os = "macos")]
                for t in self.tabs.borrow().iter() {
                    let Some(pid) = t.view.as_ref().and_then(|w| w.page_pid()) else { continue };
                    if let Some(o) = v["tabs"].as_array_mut().and_then(|l| l.iter_mut().find(|o| o["id"] == t.id)) {
                        o["pid"] = pid.into();
                        o["mb"] = (crate::plat::footprint(pid).unwrap_or(0) / 1_048_576).into();
                    }
                }
                reply(v);
            }
            // Same as the Reload button (crashed tab) or toolbar reload.
            "reload" => match r.args.iter().find_map(|a| a.trim_start_matches('t').parse::<u32>().ok()).or(self.target_of(&r)) {
                Some(id) => {
                    // 2: --confirm allows one re-send of a form answer.
                    let confirm = r.args.iter().any(|a| a == "--confirm");
                    let post = self.with(id, |t| {
                        t.confirm_post = confirm;
                        t.post || t.post_blocked.is_some()
                    });
                    self.reload(id);
                    let mut v = serde_json::json!({"ok":true,"tab":id});
                    if post == Some(true) && !confirm && self.set.post_guard {
                        v["note"] = "this page is the answer to a sent form; it was not sent again. To send it again: litectl reload --confirm".into();
                    }
                    reply(v)
                }
                None => reply(serde_json::json!({"ok":false,"error":"no tab","next":"litectl tabs"})),
            },
            "budget" => {
                self.budget_pass();
                reply(serde_json::json!({"ok":true}));
            }
            "log" => {
                let l = self.log.borrow();
                let last: Vec<&String> = l.iter().rev().take(25).rev().collect();
                reply(serde_json::json!({"ok":true,"log":last}))
            }
            "eval" => {
                // B1/B-e: refused unless lite was started with --debug.
                if !self.debug {
                    return reply(serde_json::json!({"ok":false,"error":"eval is off; start lite with --debug"}));
                }
                let Some(v) = self.target_of(&r).and_then(|i| self.view_of(i)) else {
                    return reply(serde_json::json!({"ok":false,"error":"no awake tab","next":"litectl tabs"}));
                };
                if let Some(id) = self.target_of(&r) {
                    self.touch(id, "eval");
                }
                let js = r.args.join(" ");
                // An agent's: not in a page that has moved to a block-listed address.
                let js = if r.session.is_some() { format!("{{ const b = ({})({}); if (b) throw new Error('on the block list: ' + b); }} {js}", crate::signed::LISTED_JS.trim_end(), crate::signed::js_list()) } else { js };
                let tx = r.reply.clone();
                // Page world on purpose (debugging the page). Wrapped as an async
                // function body so `return await ...` works.
                v.call_async_javascript_function(&js, None, None, None, None::<&gio::Cancellable>, crate::control::gjs("tabs.rs:5003", move |res| {
                    let out = match res {
                        Ok(val) => serde_json::json!({"ok":true,"value": val.to_json(0).map(|s| s.to_string())
                            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                            .unwrap_or(serde_json::Value::Null)}),
                        Err(e) => serde_json::json!({"ok":false,"error":e.to_string()}),
                    };
                    let _ = tx.send(out);
                }));
            }
            // Build 8: an agent that could quit lite could start it again without the switch.
            "quit" if crate::signed::agent_only() => reply(serde_json::json!({"ok":false,
                "error":"lite was started for agents only (LITE_AGENT_ONLY), so no command can quit it: started again without that switch, it would not hold agents to the block list and --confirm; nothing was done",
                "next":"litectl session end # closes your own tabs; whoever started lite stops it (systemctl --user stop, on its unit)"})),
            "quit" => {
                // r9u fix9: lite's PID, so `litectl quit` can wait until lite has gone.
                reply(serde_json::json!({"ok":true,"pid":std::process::id()}));
                if let Some(a) = self.me.upgrade() {
                    glib::idle_add_local_once(crate::control::g0("tabs.rs:5017", move || a.quit_soon()));
                }
            }
            "mode" => self.mode_cmd(&r),
            // Round 3: PNG of the visible part of the shown tab, written to PATH (needed to
            // judge whether a page still works; does not touch the rest of the desktop).
            "shot" => {
                let Some(path) = r.args.first().cloned() else {
                    return reply(serde_json::json!({"ok":false,"error":"shot needs a file path ending in .png"}));
                };
                // Loop 1 (red team 6): only a full path ending in .png, not a symlink, not in a
                // hidden folder, and never over a file that is not a picture (shot ~/.bashrc).
                {
                    let p = std::path::Path::new(&path);
                    let is_link = std::fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false);
                    let parent_private = p.parent()
                        .and_then(|d| std::fs::canonicalize(d).ok())
                        .map(|d| private_path(&d))
                        .unwrap_or(false);
                    let not_png = std::fs::File::open(p).ok().map(|mut f| {
                        let mut b = [0u8; 4];
                        std::io::Read::read(&mut f, &mut b).map(|n| n > 0 && &b != b"\x89PNG").unwrap_or(false)
                    }).unwrap_or(false);
                    if !p.is_absolute() || !path.to_ascii_lowercase().ends_with(".png") || is_link || private_path(p) || parent_private || not_png {
                        return reply(serde_json::json!({"ok":false,"error":"shot takes a full path ending in .png, not a symlink, outside hidden folders, and does not replace a file that is not a PNG picture; nothing was written","next":"litectl shot /tmp/page.png"}));
                    }
                }
                let Some(v) = self.target_of(&r).and_then(|i| self.view_of(i)) else {
                    return reply(serde_json::json!({"ok":false,"error":"no awake tab","next":"litectl tabs"}));
                };
                // Agent mode: a picture of the page shows all of it.
                let tid = self.target_of(&r).unwrap_or(0);
                if self.with(tid, |t| t.way.lean && t.owner.is_some()).unwrap_or(false) {
                    return self.way_full(tid, "shot shows the page in full", false, Box::new(move |a| a.handle(r)));
                }
                let tx = r.reply.clone();
                v.snapshot(webkit6::SnapshotRegion::Visible, webkit6::SnapshotOptions::NONE, None::<&gio::Cancellable>, move |res| {
                    let out = match res.map_err(|e| e.to_string()).and_then(|t| t.save_to_png(&path).map_err(|e| e.to_string())) {
                        Ok(()) => serde_json::json!({"ok":true,"did":"saved"}),
                        Err(e) => serde_json::json!({"ok":false,"error":format!("shot failed: {e}")}),
                    };
                    let _ = tx.send(out);
                });
            }
            // Test only: move the window's switch as a person would (dialog included).
            "ui-mode" if r.session.is_none() && r.args.first().map(|a| a == "trackers").unwrap_or(false) => {
                self.mode_switch.set_selected(crate::ui::BLOCK_ITEM);
                reply(serde_json::json!({"ok":true}))
            }
            // Tests only: the page of a crashed tab in the window.
            "ui-crash" => reply(crate::ui::test_crash(self)),
            "ui-mode" => match r.args.first().and_then(|w| Mode::parse(w)) {
                Some(m) => {
                    self.mode_switch.set_selected(m.index());
                    reply(serde_json::json!({"ok":true}))
                }
                None => reply(serde_json::json!({"ok":false,"error":"unknown mode"})),
            },
            // Round 7 (idea 2): fill a sign-in form from 1Password (LITE_OP_BIN; src/login.rs).
            "login" => self.login_cmd(self.target_of(&r), &r.args, r.reply.clone()),
            // Tests only (round 7): hosts the shown tab requested (`hosts --clear` empties).
            "hosts" => match self.target_of(&r) {
                Some(id) => {
                    let clear = r.args.iter().any(|a| a == "--clear");
                    let h: Vec<String> = self
                        .with(id, |t| {
                            let v = t.hosts.iter().cloned().collect();
                            if clear {
                                t.hosts.clear();
                            }
                            v
                        })
                        .unwrap_or_default();
                    reply(serde_json::json!({"ok":true,"tab":id,"untrusted":true,"hosts":h}))
                }
                None => reply(serde_json::json!({"ok":false,"error":"no tab"})),
            },
            // prod1 (problem 2): the local history; see history.rs.
            "history" => reply(crate::history::command(&r.args)),
            // Tests only (prod3, fault F): a few WebKit settings of the shown tab.
            "tab-settings" => match self.target_of(&r).and_then(|i| self.view_of(i)) {
                Some(v) => {
                    let st = WebViewExt::settings(&v);
                    reply(serde_json::json!({"ok":true,"smooth_scrolling":st.as_ref().map(|s| s.enables_smooth_scrolling()),
                        "media_stream":st.as_ref().map(|s| s.enables_media_stream())}))
                }
                None => reply(serde_json::json!({"ok":false,"error":"no tab"})),
            },
            // Tests only (prod1): the address bar's suggestion list, the history window
            // and the Back/Forward buttons, driven without real keyboard or mouse input.
            "ui-type" => reply(crate::ui::test_type(self, &r.args.join(" "))),
            "ui-key" => reply(crate::ui::test_key(self, r.args.first().map(|s| s.as_str()).unwrap_or(""))),
            "ui-history" => reply(crate::ui::test_history_window(self, r.args.first().map(|s| s.as_str()))),
            "ui-click" => reply(crate::ui::test_click(self, r.args.first().map(|s| s.as_str()).unwrap_or(""))),
            // Tests only (prod9): H1/H2/H3. `ui-addr` gives the address bar's text,
            // selection and focus; `ui-addr-click` acts as one click on the bar (GTK focuses
            // it, places the caret on release, then lite's release handler runs);
            // `ui-wheel DY` scrolls the shown page as DY wheel notches at its centre.
            "ui-addr" => reply(crate::ui::test_addr(self)),
            "ui-incognito" if r.session.is_none() => {
                crate::ui::launch_incognito();
                reply(serde_json::json!({"ok": true, "did": "launched incognito"}))
            }
            "ui-stats" if r.session.is_none() => {
                let st = crate::stats::snapshot();
                let pr = crate::prefs::get();
                let ck = crate::plugins::config().cookie_killer;
                reply(serde_json::json!({
                    "ok": true,
                    "stats": st.to_json(),
                    "prefs": {
                        "new_tab_focus": pr.new_tab_focus,
                        "search_engine": pr.search_engine,
                        "new_tab_page": pr.new_tab_page,
                        "tab_layout": pr.tab_layout,
                        "tab_stacks": pr.tab_stacks,
                    },
                    "cookie_killer": ck,
                }))
            }
            "ui-splits" if r.session.is_none() => {
                let list: Vec<serde_json::Value> = crate::bookmarks::split_presets()
                    .into_iter()
                    .map(|p| serde_json::json!({"id": p.id, "name": p.name, "left": p.left, "right": p.right, "builtin": p.builtin}))
                    .collect();
                reply(serde_json::json!({"ok": true, "presets": list}))
            }
            "ui-reader" if r.session.is_none() => {
                crate::ui::toggle_reader_mode(self);
                reply(serde_json::json!({"ok": true, "did": "toggled reader mode"}))
            }
            "ui-palette" if r.session.is_none() => reply(crate::ui::test_palette(self, &r.args)),
            "ui-chrome" if r.session.is_none() => reply(crate::ui::test_chrome(self)),
            "ui-layout" if r.session.is_none() => reply(crate::ui::test_layout(self, &r.args)),
            "ui-new-tab" if r.session.is_none() => {
                crate::ui::open_new_tab(self);
                let id = self.current.get();
                reply(serde_json::json!({"ok": true, "tab": id}))
            }
            "ui-split-ping" if r.session.is_none() => {
                if let Some(u) = r.args.first().map(|s| s.as_str()) {
                    if u == "close" {
                        if crate::ui::split_web_view().is_some() {
                            crate::ui::toggle_split(self, None);
                        }
                        return reply(serde_json::json!({"ok": true, "open": false}));
                    }
                    crate::ui::toggle_split(self, Some(u));
                    return reply(serde_json::json!({"ok": true, "open": true, "uri": u}));
                }
                let Some(sv) = crate::ui::split_web_view() else {
                    return reply(serde_json::json!({"ok": true, "open": false, "alive": false}));
                };
                let uri = sv.uri().map(|s| s.to_string()).unwrap_or_default();
                let done = Rc::new(Cell::new(false));
                let d2 = done.clone();
                let r_ok = r.reply.clone();
                let uri_ok = uri.clone();
                sv.evaluate_javascript(
                    "1+1",
                    Some(WORLD),
                    None,
                    None::<&gio::Cancellable>,
                    move |res| {
                        if !d2.replace(true) {
                            let alive = res.is_ok();
                            let _ = r_ok.send(serde_json::json!({"ok": true, "open": true, "alive": alive, "uri": uri_ok}));
                        }
                    },
                );
                let r_to = r.reply.clone();
                glib::timeout_add_local_once(Duration::from_millis(1500), move || {
                    if !done.replace(true) {
                        let _ = r_to.send(serde_json::json!({"ok": true, "open": true, "alive": false, "uri": uri, "timeout": true}));
                    }
                });
            }
            // Tests only: what the profile button's menu shows. It opens nothing.
            "ui-profile" if r.session.is_none() || crate::signed::agent_only() => reply(crate::ui::test_profile(self)),
            "ui-shot" if r.session.is_none() && !crate::signed::agent_only() => reply(crate::ui::test_shot(self, r.args.first().map(|s| s.as_str()).unwrap_or(""))),
            "ui-addr-click" if r.session.is_none() && !crate::signed::agent_only() => reply(crate::ui::test_addr_click(self, r.args.first().map(|s| s == "blur").unwrap_or(false))),
            "ui-wheel" if r.session.is_none() && !crate::signed::agent_only() => {
                let dy: f64 = r.args.first().and_then(|s| s.parse().ok()).unwrap_or(1.0);
                match self.current_view() {
                    Some(v) => {
                        let (w, h) = (v.width() as f64, v.height() as f64);
                        crate::ui::wheel_scroll(&v, w / 2.0, h / 2.0, 0.0, dy);
                        reply(serde_json::json!({"ok":true,"wheel":true}))
                    }
                    None => reply(serde_json::json!({"ok":false,"error":"no tab"})),
                }
            }
            // Tests only (round 7): what clicking tab N in the window's tab strip does.
            "ui-tab" if r.session.is_none() && !crate::signed::agent_only() => match arg_id() {
                Some(id) if self.tabs.borrow().iter().any(|t| t.id == id) => {
                    self.show(id, None);
                    reply(serde_json::json!({"ok":true}))
                }
                _ => reply(serde_json::json!({"ok":false,"error":"no such tab"})),
            },
            // fix2 (bug 5): back one page in the shown tab's history. `press Alt+ArrowLeft`
            // with no ref does the same (a key event alone never went back).
            "back" => self.back_cmd(self.target_of(&r), r.reply.clone()),
            "press" if r.args.len() == 1 && r.args[0].eq_ignore_ascii_case("Alt+ArrowLeft") => self.back_cmd(self.target_of(&r), r.reply.clone()),
            // Part B: agent commands, in src/drive.rs.
            "snapshot" | "read" | "click" | "fill" | "press" | "console" | "net" | "wait" | "find" | "outline" | "look" | "upload" | "scripts" | "query" | "data" | "crawlpage" | "pictures" | "fieldinfo" | "hiddenfield" => {
                // prod8 (LITE_RELOAD_NOTE): a read of a page that loaded again after the
                // last action replied (the page reloaded itself after `click Save`) says
                // so, once; any other page command forgets the mark.
                let mut r = r;
                {
                    if let Some(id) = r.pin.or(self.current.get()) {
                        let reading = matches!(r.cmd.as_str(), "look" | "read" | "snapshot" | "find" | "outline");
                        // A read of the same page (look's own read right after the click,
                        // before the page reloads) keeps the mark for 15 s, so the next
                        // read after the reload still says so. An action forgets it.
                        let mark = self.with(id, |t| {
                            let same = t.act_gen.as_ref().map(|(g0, _, at)| *g0 == t.nav_gen && at.elapsed() < Duration::from_secs(15)).unwrap_or(false);
                            // Commands that neither read nor act (wait, console, net,
                            // fieldinfo, ...; look sends some between its steps) leave it.
                            let acting = matches!(r.cmd.as_str(), "click" | "fill" | "press" | "upload");
                            if (same && reading) || (!reading && !acting) { None } else { t.act_gen.take().filter(|(g0, _, _)| *g0 != t.nav_gen) }
                        }).flatten();
                        if let (Some((_, did, _)), true) = (mark, reading) {
                            let note = format!("the page loaded again after the last step ({did}) replied; this is the page as it is now");
                            let (tx, rx) = std::sync::mpsc::channel::<serde_json::Value>();
                            let orig = std::mem::replace(&mut r.reply, tx);
                            std::thread::spawn(move || {
                                if let Ok(mut v) = rx.recv() {
                                    if let Some(o) = v.as_object_mut() {
                                        let old = o.get("note").and_then(|x| x.as_str()).map(String::from);
                                        o.insert("note".into(), match old { Some(n) => format!("{n}; {note}"), None => note }.into());
                                    }
                                    let _ = orig.send(v);
                                }
                            });
                        }
                    }
                }
                self.drive(r)
            }
            // prod5 (fault 4): wait for load and quiet only (litectl look).
            "settle" | "pagestate" => self.drive(r),
            // Round 6 (idea 2): answer a page dialog.
            "dialog" => self.dialog_cmd(self.target_of(&r), &r.args, r.reply.clone()),
            other => reply(serde_json::json!({"ok":false,"error":format!("unknown command {other}"),
                "next": "litectl help # commands: look steps form open tabs tab close reload back snapshot read find outline query click fill press wait upload downloads scripts dialog console net mode mute shot mem log login history quit help"})),
        }
    }
}

/// Round 3: does the page (or a same-origin frame) hold text someone typed? Fields whose
/// value differs from the page's own, changed ticks and choices. Run in lite's world.
const DIRTY_JS: &str = r#"const dirty = (doc) => {
  if (!doc) return false;
  for (const el of doc.querySelectorAll('input, textarea, select')) {
    const t = (el.type || '').toLowerCase();
    if (['hidden', 'submit', 'button', 'reset', 'image', 'file'].includes(t)) continue;
    if (el.tagName === 'SELECT') { if ([...el.options].some((o) => o.selected !== o.defaultSelected)) return true; }
    else if (t === 'checkbox' || t === 'radio') { if (el.checked !== el.defaultChecked) return true; }
    else if (el.value !== el.defaultValue) return true;
  }
  for (const f of doc.querySelectorAll('iframe, frame')) { try { if (dirty(f.contentDocument)) return true; } catch (_) {} }
  return false;
};
return dirty(document);"#;

/// Cloud race 3 (LITE_HIDDEN_TIMERS=on; default off): WebKit slows the timers of a page
/// that is not shown to about one a second, and an agent's session tab is never shown
/// (measured: a 10 ms timer fired 9 times in 2.9 s; with this on, 644 times in 7.7 s).
/// Off by default because it was measured to hurt on real pages: with timers at full
/// speed a page full of adverts never goes quiet, and every read waited out lite's 5 s
/// cap (outline: 5.1 s against 0.1 s; the quiz race took 496 s against 189-240 s).
pub fn hidden_timers(s: &webkit6::Settings) {
    // Web test 17: on by default now (LITE_HIDDEN_TIMERS=off: slowed, as before). A
    // download bar that takes a person 8 s took over 30 s in an agent's tab. The cost that
    // kept it off is gone since reads on busy pages are capped: measured again on the same
    // advert-heavy page, every command took the same time with timers slowed or not.
    let timers = !matches!(std::env::var("LITE_HIDDEN_TIMERS").as_deref(), Ok("off") | Ok("0") | Ok("no"));
    // Loop 1 (LITE_HIDDEN_ANIM, default on): WebKit also stops CSS animations in a page
    // that is not shown. A result card that fades in stayed at opacity 0 for good in an
    // agent's tab: `wait "You got"` ran out and `find` called the text hidden, though a
    // person would see it. Animations run there now; they change no page content.
    let anim = !matches!(std::env::var("LITE_HIDDEN_ANIM").as_deref(), Ok("off") | Ok("0") | Ok("no"));
    if !timers && !anim {
        return;
    }
    #[cfg(target_os = "macos")]
    s.set_hidden_pages_run(timers, anim);
    #[cfg(target_os = "linux")]
    let Some(all) = webkit6::Settings::all_features() else { return };
    #[cfg(target_os = "linux")]
    for i in 0..all.length() {
        let Some(f) = all.get(i) else { continue };
        match f.identifier().as_deref() {
            Some("HiddenPageDOMTimerThrottling") | Some("HiddenPageDOMTimerThrottlingAutoIncreases") if timers => s.set_feature_enabled(&f, false),
            Some("HiddenPageCSSAnimationSuspension") if anim => s.set_feature_enabled(&f, false),
            _ => {}
        }
    }
}

impl App {
    // ------------------------------------------------------------------ script modes (round 3)

    /// A Settings object for one new view, the same as lite's shared one.
    fn tab_settings(&self) -> webkit6::Settings {
        let b = &self.settings;
        let s = webkit6::Settings::new();
        hidden_timers(&s);
        s.set_enable_page_cache(b.enables_page_cache());
        s.set_enable_javascript_markup(b.enables_javascript_markup());
        s.set_enable_developer_extras(b.enables_developer_extras());
        s.set_hardware_acceleration_policy(b.hardware_acceleration_policy());
        // Round 6 (#145): console messages to standard output (LITE_CONSOLE_PIPE).
        s.set_enable_write_console_messages_to_stdout(b.enables_write_console_messages_to_stdout());
        // prod2: camera/microphone access (off unless LITE_PROD2=off, see main.rs).
        s.set_enable_media_stream(b.enables_media_stream());
        // Linux only, like the override in main.rs: the Mac adapter (src/wk.rs) has no
        // user-agent setting and keeps WKWebView's own.
        #[cfg(target_os = "linux")]
        if let Some(ua) = b.user_agent() {
            s.set_user_agent(Some(&ua));
        }
        // prod3 (fault F): smooth scrolling too, so LITE_SMOOTH_SCROLL=off reaches the tabs
        // (before, every tab kept WebKit's default and the setting did nothing).
        {
            s.set_enable_smooth_scrolling(b.enables_smooth_scrolling());
        }
        s
    }

    /// The address tab `id` is about to load (its pending load, else its last address).
    fn pending_uri(&self, id: u32) -> String {
        self.with(id, |t| match &t.pending {
            Some(Load::Uri(u)) => u.clone(),
            _ => t.uri.clone(),
        })
        .unwrap_or_default()
    }

    /// Put `uri`'s site mode into tab `id`'s view: the Light filter in or out, and page
    /// JavaScript on or off. Cheap when nothing changes.
    pub fn apply_mode(&self, id: u32, uri: &str) {
        // prod6: a session's own choice for the site comes first (sessions.rs).
        let m = self.mode_for(id, uri);
        let want_filter = if m == Mode::Light { self.light.borrow().as_ref().map(|(i, f)| (i.clone(), f.clone())) } else { None };
        // Round 7: the tracker filter goes in every mode (remove_all_filters below takes
        // it out too, so it is added again each time).
        let trk = match self.blocking(id, uri) {
            Block::Full => self.trackers.borrow().clone(),
            Block::Frames => self.tracker_frames.borrow().clone(),
            Block::Nothing => None,
        };
        let lean = if self.apply_way(id, uri) { self.lean_filter.borrow().clone() } else { None };
        let listed = self.listed_filter(id);
        let Some((v, had)) = self.with(id, |t| (t.view.clone(), t.filter_id.clone())) else { return };
        if let Some(v) = &v {
            let want_id = match (want_filter.as_ref().map(|(i, _)| i.clone()), trk.as_ref()) {
                (Some(l), Some((t, _))) => Some(format!("{l}+{t}")),
                (Some(l), None) => Some(l),
                (None, Some((t, _))) => Some(t.clone()),
                (None, None) => None,
            };
            let want_id = match &lean {
                Some((l, _)) => Some(format!("{}+{l}", want_id.unwrap_or_default())),
                None => want_id,
            };
            let want_id = match &listed {
                Some((l, _)) => Some(format!("{}+{l}", want_id.unwrap_or_default())),
                None => want_id,
            };
            if had != want_id {
                if let Some(ucm) = v.user_content_manager() {
                    ucm.remove_all_filters();
                    if let Some((_, f)) = &want_filter {
                        ucm.add_filter(f);
                    }
                    for (_, f) in trk.iter().chain(lean.iter()).chain(listed.iter()) {
                        ucm.add_filter(f);
                    }
                }
                self.with(id, |t| t.filter_id = want_id);
            }
            if m == Mode::Light && want_filter.is_none() {
                self.note(format!("tab {id}: Light filter not built yet; outside scripts may load this time"));
            }
            if let Some(st) = WebViewExt::settings(v) {
                let js = self.js_on && m != Mode::NoScripts;
                if st.enables_javascript_markup() != js {
                    st.set_enable_javascript_markup(js);
                }
            }
        }
        let changed = self.with(id, |t| std::mem::replace(&mut t.mode, m) != m).unwrap_or(false);
        if changed && self.current.get() == Some(id) {
            self.refresh_mode_switch();
        }
    }

    /// prod6: apply_mode during a navigation; remembers if the scripts setting flipped.
    fn apply_mode_late(&self, id: u32, uri: &str) {
        let before = self.view_of(id).and_then(|v| WebViewExt::settings(&v)).map(|st| st.enables_javascript_markup());
        self.apply_mode(id, uri);
        let after = self.view_of(id).and_then(|v| WebViewExt::settings(&v)).map(|st| st.enables_javascript_markup());
        if before.is_some() && before != after {
            self.with(id, |t| t.late_flip = true);
        }
    }

    /// At commit the page's mode must match its address (a navigation WebKit started
    /// without a Started event for it, or a change that came too late). If not, put the
    /// right mode in and load the page once more.
    fn check_mode_at_commit(&self, id: u32, v: &WebView, uri: &str) {
        let want = self.mode_for(id, uri);
        let (have, gen, fixed) = self.with(id, |t| (t.mode, t.nav_gen, t.mode_fix_gen)).unwrap_or((want, 0, 0));
        // prod6: the setting changed mid-navigation: this page may have been parsed with
        // the old one (tester 4's false "clicked/saved": pages with no scripts at all
        // while the tab said full). Load it once more, now with the setting in place.
        if self.with(id, |t| std::mem::take(&mut t.late_flip)).unwrap_or(false) && fixed != gen {
            self.with(id, |t| t.mode_fix_gen = gen + 1);
            self.note(format!("tab {id}: scripts setting changed while this page was loading; loading it again"));
            let v = v.clone();
            glib::idle_add_local_once(crate::control::g0("tabs.rs:5263", move || v.reload()));
            return;
        }
        let filter_ok = want != Mode::Light
            || self.with(id, |t| t.filter_id.as_deref().map(|f| f.contains("lite-light")).unwrap_or(false)).unwrap_or(false);
        if have == want && filter_ok {
            return;
        }
        self.apply_mode(id, uri);
        if fixed == gen {
            return; // already reloaded once for this page
        }
        self.with(id, |t| t.mode_fix_gen = gen + 1);
        self.note(format!("tab {id}: mode was {} at commit, wanted {}; loading again", have.name(), want.name()));
        let v = v.clone();
        glib::idle_add_local_once(crate::control::g0("tabs.rs:5278", move || v.reload()));
    }

    /// Round 7 (LITE_TRACKERS=on): build the tracker filter once (async); waiting tabs
    /// are placed when it is ready. If it fails, tabs load without it (noted).
    pub fn build_trackers(&self) {
        if self.trackers_building.get() || self.trackers.borrow().is_some() || self.trackers_failed.get() {
            return;
        }
        let off: Vec<String> = std::env::var("LITE_TRACKERS_OFF").unwrap_or_default().split(',').map(|s| s.trim().to_lowercase()).collect();
        let json = Modes::tracker_json(&off, true);
        let fid = Modes::light_id(&json).replace("lite-light-", "lite-trkf-");
        self.save_filter(fid.clone(), json, move |a, f| {
            *a.tracker_frames.borrow_mut() = f.map(|f| (fid, f));
            a.filters_again();
        });
        let json = Modes::tracker_json(&off, false);
        let fid = Modes::light_id(&json).replace("lite-light-", "lite-trk-");
        self.trackers_building.set(true);
        let me = self.me.clone();
        let t0 = Instant::now();
        let bytes = glib::Bytes::from_owned(json.into_bytes());
        self.filter_store.save(&fid.clone(), &bytes, None::<&gio::Cancellable>, move |r| {
            let Some(a) = me.upgrade() else { return };
            match r {
                Ok(f) => {
                    a.note(format!("tracker filter {fid} ready in {} ms", t0.elapsed().as_millis()));
                    *a.trackers.borrow_mut() = Some((fid, f));
                    // fix2: tabs placed before it was ready get it now.
                    let open: Vec<(u32, String)> = a.tabs.borrow().iter().filter(|t| t.view.is_some()).map(|t| (t.id, t.uri.clone())).collect();
                    for (id, uri) in open {
                        a.apply_mode(id, &uri);
                    }
                }
                Err(e) => a.note(format!("tracker filter failed to build: {e}; trackers not blocked")),
            }
            // Ready (or failed): stop waiting either way.
            a.trackers_building.set(false);
            if a.trackers.borrow().is_none() {
                a.trackers_failed.set(true);
            }
            a.next_placement();
        });
    }

    /// Agent mode: build the filter for lean tabs once; tabs already open get it when ready.
    pub fn build_lean(&self) {
        if !crate::lean::on() {
            return;
        }
        let me = self.me.clone();
        let bytes = glib::Bytes::from_static(crate::lean::FILTER.as_bytes());
        self.filter_store.save("lite-lean-1", &bytes, None::<&gio::Cancellable>, move |r| {
            let Some(a) = me.upgrade() else { return };
            match r {
                Ok(f) => {
                    *a.lean_filter.borrow_mut() = Some(("lite-lean-1".into(), f));
                    let open: Vec<(u32, String)> = a.tabs.borrow().iter().filter(|t| t.view.is_some() && t.owner.is_some()).map(|t| (t.id, t.uri.clone())).collect();
                    for (id, uri) in open {
                        a.apply_mode(id, &uri);
                    }
                }
                Err(e) => a.note(format!("lean filter failed to build: {e}; agents' tabs load fonts and video")),
            }
        });
    }

    /// Build one filter; None: WebKit would not take it.
    pub fn save_filter(&self, name: String, json: String, done: impl FnOnce(&App, Option<UserContentFilter>) + 'static) {
        let me = self.me.clone();
        let bytes = glib::Bytes::from_owned(json.into_bytes());
        self.filter_store.save(&name.clone(), &bytes, None::<&gio::Cancellable>, move |r| {
            let Some(a) = me.upgrade() else { return };
            if let Err(e) = &r {
                a.note(format!("filter {name} failed to build: {e}"));
            }
            done(&a, r.ok());
        });
    }

    /// Put the filters that now stand into every open tab.
    pub fn filters_again(&self) {
        let open: Vec<(u32, String)> = self.tabs.borrow().iter().filter(|t| t.view.is_some()).map(|t| (t.id, t.uri.clone())).collect();
        for (id, uri) in open {
            self.apply_mode(id, &uri);
        }
    }

    pub fn me(&self) -> Weak<App> {
        self.me.clone()
    }

    /// Build (or rebuild) the Light filter if its text has changed. Async; tabs waiting
    /// for it are placed when it is ready.
    pub fn build_light(&self) {
        if self.light_building.get() {
            self.light_again.set(true);
            return;
        }
        let json = self.modes.borrow().light_json();
        let fid = Modes::light_id(&json);
        let old = self.light.borrow().as_ref().map(|(i, _)| i.clone());
        if old.as_deref() == Some(fid.as_str()) {
            return;
        }
        self.light_building.set(true);
        let me = self.me.clone();
        let t0 = Instant::now();
        let bytes = glib::Bytes::from_owned(json.into_bytes());
        let key = fid.clone();
        self.filter_store.save(&key, &bytes, None::<&gio::Cancellable>, move |r| {
            let Some(a) = me.upgrade() else { return };
            a.light_building.set(false);
            match r {
                Ok(f) => {
                    a.note(format!("Light filter {fid} ready in {} ms", t0.elapsed().as_millis()));
                    *a.light.borrow_mut() = Some((fid, f));
                    if let Some(o) = old {
                        a.filter_store.remove(&o, None::<&gio::Cancellable>, |_| {});
                    }
                }
                Err(e) => a.note(format!("Light filter failed to build: {e}")),
            }
            if a.light_again.take() {
                a.build_light();
            }
            let waiting: Vec<u32> = a.light_waiters.borrow_mut().drain(..).collect();
            for id in waiting {
                a.reload_in_mode(id);
            }
            a.next_placement();
        });
    }

    /// 3 s after a Full page finished loading, note which other sites it loaded
    /// scripts from (Light uses them as the site's own, see modes.rs).
    fn learn_later(&self, id: u32) {
        let Some((gen, mode, uri)) = self.with(id, |t| (t.nav_gen, t.mode, t.uri.clone())) else { return };
        let web = uri.starts_with("http://") || uri.starts_with("https://");
        if mode != Mode::Full || !web || !self.modes.borrow().on {
            return;
        }
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_secs(3), crate::control::g0("tabs.rs:5368", move || {
            let Some(a) = me.upgrade() else { return };
            let Some(v) = a.view_of(id) else { return };
            if a.with(id, |t| t.nav_gen != gen || t.mode != Mode::Full).unwrap_or(true) {
                return;
            }
            let page = site(&uri);
            let js = "const n = {}; for (const e of performance.getEntriesByType('resource')) { if (e.initiatorType !== 'script') continue;\
                try { const h = new URL(e.name).hostname; n[h] = (n[h] || 0) + 1; } catch (_) {} } return Object.entries(n).slice(0, 200);";
            let me = a.me.clone();
            a.js(&v, js.to_string(), move |r| {
                let Some(a) = me.upgrade() else { return };
                let hosts: Vec<(String, u32)> = r.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default()
                    .into_iter()
                    .filter_map(|x| Some((x[0].as_str()?.to_lowercase(), x[1].as_u64()? as u32)))
                    .collect();
                if a.modes.borrow_mut().learn(&page, &hosts) {
                    a.build_light();
                }
            });
        }));
    }

    /// Move the window's switch to the shown tab's mode without acting on it.
    pub fn refresh_mode_switch(&self) {
        let m = self.current.get().and_then(|id| self.with(id, |t| t.mode)).unwrap_or(Mode::Full);
        if self.mode_switch.selected() != m.index() {
            self.mode_sync.set(true);
            self.mode_switch.set_selected(m.index());
            self.mode_sync.set(false);
        }
    }

    /// Does tab `id` hold typed text? `done(true)` if so. Uses the trusted-typing mark
    /// too (editors that are not form fields).
    pub fn has_typed_text(&self, id: u32, done: impl FnOnce(&App, bool) + 'static) {
        let edited = self.with(id, |t| t.edited).unwrap_or(false);
        let Some(v) = self.view_of(id) else { return done(self, edited) };
        let me = self.me.clone();
        self.js(&v, DIRTY_JS.to_string(), move |r| {
            if let Some(a) = me.upgrade() {
                let dirty = matches!(r, Ok(serde_json::Value::Bool(true)));
                done(&a, edited || dirty)
            }
        });
    }

    /// Save `mode` for tab `id`'s site and load the page again in it. Err if the tab
    /// shows no web page.
    pub fn set_mode(&self, id: u32, mode: Mode) -> Result<String, String> {
        let uri = self.with(id, |t| t.view.as_ref().and_then(|v| v.uri()).map(|u| u.to_string()).unwrap_or(t.uri.clone())).unwrap_or_default();
        let l = uri.to_ascii_lowercase();
        if !(l.starts_with("http://") || l.starts_with("https://")) {
            return Err("modes are for web pages (http or https) only".into());
        }
        let st = site(&uri);
        if let Err(e) = self.modes.borrow_mut().set(&st, mode) {
            self.note(format!("could not save the mode for {st}: {e}"));
        }
        self.note(format!("tab {id}: mode {} for its site; reloading", mode.name()));
        if mode == Mode::Light {
            self.build_light();
            if self.light.borrow().is_none() || self.light_building.get() {
                // Reload once the filter is ready, so no outside script slips through.
                self.light_waiters.borrow_mut().push(id);
                return Ok(st);
            }
        }
        self.reload_in_mode(id);
        Ok(st)
    }

    /// Put the saved mode into tab `id` and load its page again.
    fn reload_in_mode(&self, id: u32) {
        let uri = self.with(id, |t| t.view.as_ref().and_then(|v| v.uri()).map(|u| u.to_string()).unwrap_or(t.uri.clone())).unwrap_or_default();
        self.apply_mode(id, &uri);
        match self.with(id, |t| (t.state, t.view.clone())) {
            Some((State::Awake, Some(v))) => v.reload(),
            Some((State::Frozen, _)) | Some((State::Crashed, _)) => self.reload(id),
            _ => {} // asleep: the mode applies when it wakes
        }
    }

    /// The window's switch moved to `mode` (by a person). Warns first if the page holds
    /// typed text; Cancel puts the switch back and changes nothing.
    pub fn ui_switch_mode(&self, mode: Mode) {
        let Some(id) = self.current.get() else { return };
        if self.with(id, |t| t.mode) == Some(mode) {
            return;
        }
        self.has_typed_text(id, move |a, typed| {
            if !typed {
                if let Err(e) = a.set_mode(id, mode) {
                    a.note(e);
                    a.refresh_mode_switch();
                }
                return;
            }
            let me = a.me.clone();
            crate::ui::confirm_reload(&a.win, move |go| {
                let Some(a) = me.upgrade() else { return };
                if go && a.current.get() == Some(id) {
                    if let Err(e) = a.set_mode(id, mode) {
                        a.note(e);
                    }
                }
                a.refresh_mode_switch();
            });
        });
    }

    /// litectl mode [full|light|noscripts] [--confirm]
    fn mode_cmd(&self, r: &Request) {
        let tx = r.reply.clone();
        let send = move |v: serde_json::Value| {
            let _ = tx.send(v);
        };
        if r.args.iter().any(|a| a == "--list") {
            let l: Vec<String> = self.modes.borrow().list().into_iter().map(|(s, m)| format!("{s} {}", m.name())).collect();
            return send(serde_json::json!({"ok":true,"saved":l}));
        }
        let Some(id) = self.target_of(r) else {
            return send(serde_json::json!({"ok":false,"error":"no tab","next":"litectl tabs # or open a page: litectl open ADDRESS"}));
        };
        let uri = self.with(id, |t| t.uri.clone()).unwrap_or_default();
        let Some(word) = r.args.iter().find(|a| !a.starts_with("--")) else {
            let m = self.with(id, |t| t.mode).unwrap_or(Mode::Full);
            return send(serde_json::json!({"ok":true,"mode":m.name(),"for_site":site(&uri),
                "note":"modes: full, light (outside scripts blocked, the site's own allowed), noscripts"}));
        };
        let Some(mode) = Mode::parse(word) else {
            return send(serde_json::json!({"ok":false,"error":"unknown mode","next":"litectl mode full # or light, or noscripts"}));
        };
        let confirm = r.args.iter().any(|a| a == "--confirm");
        let word = mode.name();
        // prod6 (sessions): a named session's mode is its own (its tabs on this site),
        // not saved for everyone; another session's work on the site is not changed.
        let sess = r.session.clone().filter(|_| true);
        let rq_any = r.any;
        let rq_session = r.session.clone();
        self.has_typed_text(id, move |a, typed| {
            if typed && !confirm {
                return send(serde_json::json!({"ok":false,
                    "error":"this page holds typed text; switching reloads the page and loses it. Nothing was changed",
                    "next":format!("litectl mode {word} --confirm")}));
            }
            let res = match &sess {
                Some(sname) => {
                    let fake = Request { cmd: "mode".into(), args: vec![], reply: std::sync::mpsc::channel().0, pin: Some(id), client: None, session: rq_session.clone(), any: rq_any };
                    let st = a.session_mode(&fake, id, mode).unwrap_or_default();
                    a.reload_in_mode(id);
                    let _ = sname;
                    Ok(st)
                }
                None => a.set_mode(id, mode),
            };
            let scope = if sess.is_some() { "set for your session's tabs on the site (not saved)" } else { "saved for the site" };
            match res {
                // prod4: wait (up to 15 s) for the reload to end, and say if it failed.
                Ok(st) if prod4("LITE_PROD4_REPLIES") => {
                    let t0 = Instant::now();
                    let me = a.me.clone();
                    glib::timeout_add_local(Duration::from_millis(250), crate::control::gm("tabs.rs:5530", move || {
                        let Some(a) = me.upgrade() else { return glib::ControlFlow::Break };
                        let loading = a.view_of(id).map(|v| v.is_loading()).unwrap_or(false);
                        if loading && t0.elapsed() < Duration::from_secs(15) {
                            return glib::ControlFlow::Continue;
                        }
                        let fail = a.with(id, |t| t.last_fail.clone()).flatten().filter(|(w, _)| *w >= t0);
                        match fail {
                            Some((_, e)) => send(serde_json::json!({"ok":false,"mode":word,"for_site":st,
                                "error":format!("mode saved for the site, but the reload failed: {e}"),"next":"litectl reload"})),
                            None if loading => send(serde_json::json!({"ok":true,"mode":word,"for_site":st,"did":format!("{scope}; the reload is still loading after 15 s")})),
                            None => send(serde_json::json!({"ok":true,"mode":word,"for_site":st,"did":format!("{scope} and reloaded")})),
                        }
                        glib::ControlFlow::Break
                    }));
                }
                Ok(st) => send(serde_json::json!({"ok":true,"mode":word,"for_site":st,"did":"saved for the site and reloaded"})),
                Err(e) => send(serde_json::json!({"ok":false,"error":e})),
            }
        });
    }
}

/// When process `p` started (clock ticks since boot; field 22 of /proc/<pid>/stat).
fn start_time(p: i32) -> u64 {
    let s = std::fs::read_to_string(format!("/proc/{p}/stat")).unwrap_or_default();
    s.rsplit(')').next().and_then(|r| r.split_whitespace().nth(19)).and_then(|x| x.parse().ok()).unwrap_or(u64::MAX)
}

/// WebKitGTK 2.54 makes a small folder, webkit-<lite's pid>-<n>, in
/// $XDG_RUNTIME_DIR/.flatpak for each sandboxed process and never removes it. That
/// storage is memory, shared with the desktop: 44,002 of them filled all 753 MB and lite
/// could not start a page. Removes only folders made by process `maker`, holding nothing
/// but that one file, whose sandbox has ended (`all`: the maker is ending too).
pub fn tidy_sandbox(maker: u32, all: bool) {
    
    let Ok(base) = std::env::var("XDG_RUNTIME_DIR") else { return };
    let Ok(rd) = std::fs::read_dir(std::path::Path::new(&base).join(".flatpak")) else { return };
    let start = format!("webkit-{maker}-");
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let ours = name.strip_prefix(&start).map(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).unwrap_or(false);
        if !ours || !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let info = e.path().join("bwrapinfo.json");
        let child = std::fs::read_to_string(&info)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v["child-pid"].as_i64());
        let ended = match child {
            Some(p) => !crate::plat::alive(p as i64),
            None => false, // still being written
        };
        if ended || all {
            let _ = std::fs::remove_file(&info);
            let _ = std::fs::remove_dir(e.path()); // refuses a folder that holds anything else
        }
    }
}

/// After a crash or a forced stop nobody tidied up: do it for the last lite that used
/// this socket folder, if it has ended, and leave our own number for the next one.
pub fn tidy_last() {
    let f = crate::control::socket_dir().join("ui.pid");
    if let Some(p) = std::fs::read_to_string(&f).ok().and_then(|s| s.trim().parse::<u32>().ok()) {
        if !crate::plat::alive(p as i64) {
            tidy_sandbox(p, true);
        }
    }
    let _ = std::fs::write(&f, std::process::id().to_string());
}

/// How long process `p` has been running, in milliseconds (0 if it cannot be read, so an
/// unreadable process counts as young and is left alone).
/// prod9 (tester 6 item 2, LITE_WEB_OOM_ADJ, default 500; off = leave as is): when the
/// unit hits its memory and swap caps, the kernel kills the process with the highest
/// badness in the unit (memory.oom.group is 0, systemd's OOMPolicy is continue). Every
/// process of the unit started with oom_score_adj 200 (the user manager's), so a UI
/// process holding much swap could be the one chosen, which ends every tab. Web processes
/// are raised to 500 (raising one's own processes needs no privilege; lowering the UI's
/// would), so a page process is always chosen before the UI process.
pub fn raise_web_oom(cg: &Cg) {
    let v = std::env::var("LITE_WEB_OOM_ADJ").unwrap_or_default();
    if v == "off" || !prod9("LITE_WEB_OOM") {
        return;
    }
    let want: i32 = v.parse().unwrap_or(500).clamp(-1000, 1000);
    for p in web_pids(cg) {
        let f = format!("/proc/{p}/oom_score_adj");
        let now: i32 = std::fs::read_to_string(&f).ok().and_then(|x| x.trim().parse().ok()).unwrap_or(want);
        if now < want {
            let _ = std::fs::write(&f, want.to_string());
        }
    }
}

fn age_ms(p: i32) -> u64 {
    let tick = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
    let up = std::fs::read_to_string("/proc/uptime").ok().and_then(|s| s.split_whitespace().next().and_then(|x| x.parse::<f64>().ok())).unwrap_or(0.0);
    let st = start_time(p);
    if st == u64::MAX {
        return 0;
    }
    ((up * 1000.0) as u64).saturating_sub(st * 1000 / tick)
}

/// Processor time used so far by the main thread of process `p`, in nanoseconds.
fn cpu_ns(p: i32) -> u64 {
    std::fs::read_to_string(format!("/proc/{p}/schedstat"))
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|x| x.parse().ok()))
        .unwrap_or(0)
}

/// prod6: why web process `p` must not be ended yet, or None when it may be.
/// A process may be ended when it has run for LITE_KILL_MIN_AGE_MS (5,000 ms; a launch
/// and handshake take well under a second even under load), is not stopped (a stopped
/// process cannot finish its handshake, so it counts as mid-launch however old), and is
/// running at least LITE_KILL_MIN_THREADS (4) threads (a WebKit web process starts its
/// worker threads only after it has connected). A process that is gone needs nothing.
pub(crate) fn pid_unsettled(p: i32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{p}/stat")).ok()?;
    // The state is the first field after the ")" that ends the command name.
    let state = stat.rsplit_once(')').and_then(|(_, r)| r.split_whitespace().next()).unwrap_or("?");
    if state == "T" || state == "t" {
        return Some(format!("pid {p} is stopped"));
    }
    let min_age = env_u64("LITE_KILL_MIN_AGE_MS", 5000);
    let age = age_ms(p);
    // A process that has done real work has long finished connecting (the danger is only
    // the first moments, before it has sent its credentials): LITE_KILL_WORKED_MS of
    // processor time and 1 s of age are taken as proof, instead of 5 s of age. Age alone
    // kept every page an agent had left for about 8 s. 0 = age only, as before.
    let worked = env_u64("LITE_KILL_WORKED_MS", 150);
    let min_age = if worked > 0 && cpu_ns(p) >= worked * 1_000_000 { min_age.min(1000) } else { min_age };
    if age < min_age {
        return Some(format!("pid {p} is {age} ms old"));
    }
    let threads: u64 = std::fs::read_to_string(format!("/proc/{p}/status")).ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("Threads:").map(|x| x.trim().parse().unwrap_or(0))))
        .unwrap_or(0);
    let min_threads = env_u64("LITE_KILL_MIN_THREADS", 4);
    if threads < min_threads {
        return Some(format!("pid {p} runs {threads} threads (still starting)"));
    }
    None
}

/// Commands that read what lite itself recorded, so they work on a crashed tab too.
pub fn records(cmd: &str) -> bool {
    matches!(cmd, "net" | "console" | "scripts")
}

fn is_web(p: i32) -> bool {
    crate::cgroup::comm(p).starts_with("WebKitWebProces")
}

fn web_pids(cg: &Cg) -> Vec<i32> {
    cg.all_procs().into_iter().filter(|p| is_web(*p)).collect()
}

/// All processes lite owns: its cgroup tree if it has one, else its process tree.
fn lite_pids(cg: Option<&Cg>, me: i32) -> Vec<i32> {
    match cg {
        Some(c) => c.all_procs(),
        // Mac: WebKit's processes are not lite's children; WebKit is asked for them.
        #[cfg(target_os = "macos")]
        None => {
            let mut v = crate::wk::pids();
            v.push(me);
            v
        }
        #[cfg(target_os = "linux")]
        None => {
            let mut kids: std::collections::HashMap<i32, Vec<i32>> = Default::default();
            for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
                let Ok(p) = e.file_name().to_string_lossy().parse::<i32>() else { continue };
                let st = std::fs::read_to_string(format!("/proc/{p}/stat")).unwrap_or_default();
                if let Some(pp) = st.rsplit(')').next().and_then(|r| r.split_whitespace().nth(1)).and_then(|x| x.parse().ok()) {
                    kids.entry(pp).or_default().push(p);
                }
            }
            let (mut out, mut st) = (vec![], vec![me]);
            while let Some(x) = st.pop() {
                out.push(x);
                st.extend(kids.get(&x).cloned().unwrap_or_default());
            }
            out
        }
    }
}

/// The memory figures (see mem.rs) for lite as it is now. "mb" is the one shown in the
/// window and used for the budget: with `full` (4, default) Pss + compressed swap +
/// shared memory charged to lite that no process maps (graphics buffers); else Pss only.
pub fn mem_now(cg: Option<&Cg>, me: i32, full: bool) -> serde_json::Value {
    let pids = lite_pids(cg, me);
    let pss = mem::pss_total(&pids);
    let cgv = cg.map(|c| mem::cg_total(&c.root));
    let unmapped = cg.map(|c| mem::unmapped_shmem_mb(&c.root, &pss)).unwrap_or(0.0);
    let p = pss["mb"].as_f64().unwrap_or(0.0);
    let figure = if cfg!(target_os = "macos") {
        "macOS memory footprint of lite and WebKit's processes, compressed memory included; pss_mb and pss hold the same footprint, not a Pss"
    } else if full {
        "pss + compressed swap + unmapped shared memory"
    } else {
        "pss + compressed swap"
    };
    serde_json::json!({
        "mb": if full { (p + unmapped).round() } else { p },
        "figure": figure,
        "unmapped_shmem_mb": unmapped.round(),
        // The container (cgroup) total too, so the two can be compared at a glance.
        "container_mb": cgv.as_ref().and_then(|c| c["mb"].as_f64()),
        "pss": pss,
        "cg": cgv,
        "sys_used_mb": mem::sys_used_mb(),
        "t": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0),
    })
}

#[cfg(test)]
mod tests {
    use super::{popup_allowed, site};
    #[test]
    fn popups() {
        let web = "https://example.com/a";
        for bad in ["file:///etc/passwd", "FILE:///etc/passwd", " file:///x", "data:text/html,hi", "javascript:alert(1)",
            "blob:https://example.com/1234", "about:config", "ftp://x/"] {
            assert!(!popup_allowed(web, bad), "{bad}");
        }
        for good in ["https://example.com/b", "HTTP://example.com/", "about:blank", "ABOUT:BLANK"] {
            assert!(popup_allowed(web, good), "{good}");
        }
        assert!(popup_allowed("file:///home/x/a.html", "file:///home/x/b.html"));
        assert!(!popup_allowed("file:///home/x/a.html", "data:text/html,x"));
    }
    #[test]
    fn sites_ip_prod4() {
        // prod4 (fault 4): each IP address and localhost is its own site; port ignored.
        assert_eq!(site("http://127.0.0.1:8000/x"), "127.0.0.1");
        assert_eq!(site("http://127.1.0.1/"), "127.1.0.1");
        assert_ne!(site("http://192.168.0.1/"), site("http://10.0.0.1/"));
        assert_eq!(site("http://[::1]:8080/a"), "::1");
        assert_eq!(site("https://::1/"), "::1");
        assert_eq!(site("http://[2001:db8::1]/"), "2001:db8::1");
        assert_eq!(site("http://localhost:3000/"), "localhost");
        assert_eq!(site("http://app.localhost/"), "app.localhost");
        assert_eq!(site("http://user@10.0.0.1:81/"), "10.0.0.1");
        assert_eq!(site("https://www.bbc.co.uk/news"), "bbc.co.uk");
        assert_eq!(site("https://en.wikipedia.org/wiki/X"), "wikipedia.org");
    }

    #[test]
    fn sites() {
        assert_eq!(site("https://en.wikipedia.org/wiki/London"), "wikipedia.org");
        assert_eq!(site("https://www.bbc.co.uk/news"), "bbc.co.uk");
        assert_eq!(site("https://news.bbc.co.uk/"), "bbc.co.uk");
        assert_eq!(site("https://github.com/servo"), "github.com");
        assert_eq!(site("http://localhost:8000/a"), "localhost");
        assert_ne!(site("https://wikipedia.com/"), site("https://www.wikipedia.org/"));
    }
}

/// prod4 (fault 1a): how much of the post-connect grace (LITE_WAKE_GRACE_MS, default
/// 600 ms; 0 = none) tab `t`'s process still has, or None when it may be ended now.
fn wake_grace_left(t: &Tab) -> Option<Duration> {
    let grace = Duration::from_millis(env_u64("LITE_WAKE_GRACE_MS", 600));
    let at = t.connected_at?;
    grace.checked_sub(at.elapsed()).filter(|d| !d.is_zero())
}
