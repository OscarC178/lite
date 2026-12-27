//! prod6 (priority 2): agent sessions sharing one browser.
//!
//! The model. An agent sets `LITE_SESSION=NAME` once; litectl sends it with every
//! request. A session owns the tabs it opened (`Tab::owner`). Every command from a
//! session acts on that session's own "current tab" (its last `open`/`look`/`tab N`),
//! never on the tab the window shows, and a command naming another session's tab is
//! refused unless `--any-session` is given. The window is not changed by a session: its
//! tabs open behind, `tab N` chooses the session's current tab without showing it. A
//! session's current tab is kept awake while hidden (`Tab::session_keep`); if it was put
//! to sleep anyway (memory), the next command wakes it hidden and runs once it has loaded.
//!
//! Requests without a session (a person's own litectl, old agents) are the "default"
//! session and behave as before (they act on the shown tab), except that they do not act
//! on or load over a tab a named session owns.
//!
//! Hygiene: at most LITE_SESSION_TABS (8) tabs per session (the least recently used one
//! is closed to make room, or the open is refused); a session idle for
//! LITE_SESSION_IDLE_MIN (30) minutes has its tabs closed; `session end` / `close
//! --mine` close them at once. `tabs` lists the session's own tabs (`--all`: every tab).
//!
//! Modes: `mode X` from a named session applies to that session's tabs on the site and is
//! not saved; from the default session (or the window's switch) it is saved for the site
//! as before. See DEVELOPING.md "Sessions (prod6)".
//!
//! Off switch: LITE_SESSIONS=off (or LITE_PROD6=off): the session field is ignored.
use crate::control::Request;
use crate::modes::Mode;
use crate::tabs::{App, State};
use gtk4::glib;
use webkit6::prelude::*;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// One agent session's state.
pub struct Sess {
    /// The tab this session's commands act on (None until it opens or chooses one).
    pub current: Option<u32>,
    /// When the session last sent a command.
    pub last: Instant,
    /// Site modes set by this session (`mode X`): site -> mode, for its own tabs only.
    pub modes: HashMap<String, Mode>,
}

/// prod6: LITE_PROD6=off turns every prod6 change off (prod5 behaviour); each change has
/// its own switch too.
pub fn prod6(k: &str) -> bool {
    let on = |k: &str| !matches!(crate::control::sw(k).as_deref(), Ok("off") | Ok("0") | Ok("no"));
    on("LITE_PROD6") && on(k)
}

/// A session name: 1-40 characters, letters, digits, `-`, `_`, `.` (it is shown in the
/// tab strip and in replies).
pub fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn cap() -> usize {
    std::env::var("LITE_SESSION_TABS").ok().and_then(|v| v.parse().ok()).unwrap_or(8).max(1)
}

fn idle_limit() -> Option<Duration> {
    let m: u64 = std::env::var("LITE_SESSION_IDLE_MIN").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
    (m > 0).then(|| Duration::from_secs(m * 60))
}

/// How long a session's `tab N` waits before waking an asleep tab, so a burst of `tab N`
/// wakes only the last one chosen (priority 1; LITE_WAKE_SETTLE_MS, shared with switches).
pub fn settle_ms() -> u64 {
    if !prod6("LITE_WAKE_SETTLE") {
        return 0;
    }
    std::env::var("LITE_WAKE_SETTLE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(250)
}

/// Commands that name no tab and change nothing on one: run as before for any session.
fn free(cmd: &str) -> bool {
    matches!(cmd, "mem" | "log" | "help" | "history" | "downloads" | "quit" | "budget" | "ui-type" | "ui-key" | "ui-history" | "ui-click" | "ui-tab" | "ui-mode" | "test-panic")
}

/// The first argument as a tab number (`3` or `t3`).
fn arg_tab(r: &Request) -> Option<u32> {
    r.args.first().and_then(|a| a.trim_start_matches('t').parse::<u32>().ok())
}

impl App {
    /// Who owns tab `id` (None: not a session's tab, or no such tab).
    pub fn owner_of(&self, id: u32) -> Option<String> {
        self.with(id, |t| t.owner.clone()).flatten()
    }

    /// The tab a request acts on: its pin (a later step of a multi-step command, or set
    /// here for a session), else the window's shown tab.
    pub fn target_of(&self, r: &Request) -> Option<u32> {
        r.pin.or(self.current.get())
    }

    /// Make `id` session `s`'s current tab (kept awake while hidden); the old current
    /// tab is no longer kept.
    fn set_current(&self, s: &str, id: u32) {
        let old = self.sessions.borrow_mut().entry(s.to_string()).or_insert_with(|| Sess { current: None, last: Instant::now(), modes: HashMap::new() }).current.replace(id);
        if let Some(o) = old.filter(|o| *o != id) {
            self.with(o, |t| t.session_keep = false);
        }
        self.with(id, |t| {
            t.session_keep = true;
            t.owner_used = Instant::now();
        });
    }

    /// Tabs session `s` owns, least recently used first.
    fn owned(&self, s: &str) -> Vec<u32> {
        let mut v: Vec<(Instant, u32)> = self.tabs.borrow().iter().filter(|t| t.owner.as_deref() == Some(s)).map(|t| (t.owner_used, t.id)).collect();
        v.sort();
        v.into_iter().map(|(_, i)| i).collect()
    }

    /// Room for one more tab of session `s`: if it is at the cap, close its least
    /// recently used tab that is not its current one, no litectl run is using, and holds
    /// no typing. Ok(note) or Err(error) when nothing can be closed.
    fn make_room(&self, s: &str) -> Result<Option<String>, String> {
        let mine = self.owned(s);
        if mine.len() < cap() {
            return Ok(None);
        }
        let cur = self.sessions.borrow().get(s).and_then(|x| x.current);
        let pick = mine.iter().copied().find(|id| {
            Some(*id) != cur && self.with(*id, |t| !t.edited && !crate::tabs::held_by_other(t, None)).unwrap_or(false)
        });
        match pick {
            Some(id) => {
                self.close(id);
                self.note(format!("session {s}: at its limit of {} tabs; closed its least recently used tab {id}", cap()));
                Ok(Some(format!("closed your least recently used tab {id} (at most {} tabs per session: LITE_SESSION_TABS)", cap())))
            }
            None => Err(format!("your session has {} tabs open, the limit, and none can be closed for you", mine.len())),
        }
    }

    /// prod8 (LITE_RESTORE_OWNER): a tab reopened from the session file goes back to the
    /// agent session that owned it; it becomes that session's current tab.
    pub fn restore_owner(&self, id: u32, s: &str) {
        self.with(id, |t| t.owner = Some(s.to_string()));
        self.set_current(s, id);
        self.refresh_label(id);
    }

    /// A new tab for session `s`, opened behind (the window is not changed).
    fn session_open(&self, s: &str, url: &str) -> Result<(u32, Option<String>), String> {
        let note = self.make_room(s)?;
        *self.next_owner.borrow_mut() = Some(s.to_string());
        let id = self.open_tab(url, false);
        self.set_current(s, id);
        self.refresh_label(id);
        Ok((id, note))
    }

    /// Wake tab `id` without showing it (a session's tab). `url`: load this address
    /// instead of the page it slept with. Frozen tabs are thawed.
    pub fn wake_hidden(&self, id: u32, url: Option<String>) {
        let Some((state, has_view, held)) = self.with(id, |t| (t.state, t.view.is_some(), t.held_post && t.session.is_none())) else { return };
        match state {
            State::Frozen => self.thaw_pub(id),
            State::Asleep if !has_view => {
                if held && url.is_none() {
                    return; // a form result: never loaded again by itself
                }
                self.with(id, |t| {
                    t.from_session = false;
                    t.wake_due = None;
                    if t.hidden_since.is_none() {
                        t.hidden_since = Some(Instant::now());
                    }
                });
                self.note(format!("tab {id}: woken hidden for its session"));
                self.spawn_load(id, url);
            }
            _ => {}
        }
    }

    /// Put a note into the reply `r` will get (kept with any note already there).
    fn add_note(r: &mut Request, note: String) {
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

    fn refuse(r: &Request, err: String, next: String) {
        let _ = r.reply.send(serde_json::json!({"ok":false,"error":err,"next":next}));
    }

    /// Route one request by its session. Returns the request (possibly pinned to the
    /// session's tab) for normal handling, or None when it was answered here.
    pub fn session_route(&self, mut r: Request) -> Option<Request> {
        if free(&r.cmd) {
            return Some(r);
        }
        let Some(s) = r.session.clone() else {
            return self.default_route(r);
        };
        let now = Instant::now();
        self.sessions.borrow_mut().entry(s.clone()).or_insert_with(|| Sess { current: None, last: now, modes: HashMap::new() }).last = now;
        let cur = self.sessions.borrow().get(&s).and_then(|x| x.current).filter(|c| self.with(*c, |_| ()).is_some());
        let cmd = r.cmd.clone();
        // Agent mode: `--pictures` on an address loads that page in full (lean.rs).
        if matches!(cmd.as_str(), "open" | "go") {
            let n = r.args.len();
            r.args.retain(|a| a != "--pictures");
            let want = r.args.len() < n;
            if let Some(id) = r.pin.or(cur).filter(|_| cmd == "go") {
                self.way_asked(id, want);
            }
            self.next_pictures.set(want);
        }
        match cmd.as_str() {
            "session" => {
                let end = r.args.first().map(|a| a == "end").unwrap_or(false);
                let mine = self.owned(&s);
                if end {
                    for id in &mine {
                        self.close(*id);
                    }
                    self.sessions.borrow_mut().remove(&s);
                    let _ = r.reply.send(serde_json::json!({"ok":true,"session":s,"closed":mine,"did":format!("session ended; {} tab(s) closed", mine.len())}));
                } else {
                    let _ = r.reply.send(serde_json::json!({"ok":true,"session":s,"tabs":mine,"current":cur,
                        "note":"`litectl session end` closes every tab of this session"}));
                }
                None
            }
            "close" if r.args.iter().any(|a| a == "--mine") => {
                let mine = self.owned(&s);
                for id in &mine {
                    self.close(*id);
                }
                let _ = r.reply.send(serde_json::json!({"ok":true,"closed":mine,"did":format!("{} tab(s) of session {s} closed", mine.len())}));
                None
            }
            "tabs" if !r.args.iter().any(|a| a == "--all") => {
                let mine = self.owned(&s);
                let list: Vec<serde_json::Value> = self.tabs.borrow().iter().filter(|t| mine.contains(&t.id)).map(|t| {
                    let mut v = self.tab_short(t);
                    if let Some(o) = v.as_object_mut() {
                        o.remove("vis");
                    }
                    if Some(t.id) == cur {
                        v["current"] = true.into();
                    }
                    v
                }).collect();
                let _ = r.reply.send(serde_json::json!({"ok":true,"tabs":list,"total":list.len(),"session":s,
                    "note":format!("tabs of session {s} only (litectl tabs --all: every tab)")}));
                None
            }
            // prod8 (tester 5 item 7): `tabs --all` lists every tab, also from a session
            // with no tab yet (it was refused: "session S has no tab yet").
            "tabs" => Some(r),
            "open" => {
                let u = crate::ui::to_url(r.args.first().map(|x| x.as_str()).unwrap_or("about:blank"));
                if let Err(why) = crate::tabs::usable_url(&u) {
                    Self::refuse(&r, format!("not a usable address ({why}); nothing was opened"), "litectl look https://example.org # a full address like this, or words to search for".into());
                    return None;
                }
                match self.session_open(&s, &u) {
                    Ok((id, note)) => {
                        let mut v = serde_json::json!({"ok":true,"tab":id});
                        if let Some(n) = note {
                            v["note"] = n.into();
                        }
                        let _ = r.reply.send(v);
                    }
                    Err(e) => Self::refuse(&r, e, "litectl tabs # then litectl close and a number, or litectl close --mine".into()),
                }
                None
            }
            "tab" => {
                let Some(id) = arg_tab(&r) else { return Some(r) };
                let Some(owner) = self.with(id, |t| t.owner.clone()) else {
                    Self::refuse(&r, format!("no tab {id}"), "litectl tabs".into());
                    return None;
                };
                if owner.as_deref() != Some(s.as_str()) && !r.any {
                    Self::refuse(&r, self.not_yours(id, owner.as_deref()), "litectl tabs # your tabs; or litectl open ADDRESS".into());
                    return None;
                }
                if owner.is_none() {
                    // --any-session on a person's tab: the session may now act on it.
                    self.note(format!("tab {id}: chosen by session {s} with --any-session"));
                }
                self.set_current(&s, id);
                let state = self.with(id, |t| t.state).unwrap_or(State::Asleep);
                let mut v = serde_json::json!({"ok":true,"tab":id,"state":state.name(),
                    "did":format!("tab {id} is now the current tab of session {s} (the window is not changed)")});
                match state {
                    State::Asleep | State::Frozen => {
                        // Settle first: a burst of `tab N` wakes only the last tab chosen.
                        let ms = settle_ms();
                        let me = self.me.clone();
                        let s2 = s.clone();
                        glib::timeout_add_local_once(Duration::from_millis(ms), crate::control::g0("sessions.rs:303", move || {
                            let Some(a) = me.upgrade() else { return };
                            if a.sessions.borrow().get(&s2).and_then(|x| x.current) == Some(id) {
                                a.wake_hidden(id, None);
                            }
                        }));
                        v["note"] = format!("tab {id} was {}; it is waking (your next command waits for it). Its page is loaded again from its address: what was done on it since it loaded (clicks, typing, things that appeared) is gone", state.name()).into();
                    }
                    State::Crashed => v["note"] = format!("tab {id} crashed; litectl reload {id}").into(),
                    State::Awake => {}
                }
                let _ = r.reply.send(v);
                None
            }
            "close" => {
                let Some(id) = arg_tab(&r) else { return Some(r) };
                let owner = self.owner_of(id);
                if owner.as_deref() != Some(s.as_str()) && !r.any && self.with(id, |_| ()).is_some() {
                    Self::refuse(&r, self.not_yours(id, owner.as_deref()), "litectl tabs # your tabs".into());
                    return None;
                }
                Some(r)
            }
            "go" => {
                let u = crate::ui::to_url(r.args.first().map(|x| x.as_str()).unwrap_or("about:blank"));
                if let Err(why) = crate::tabs::usable_url(&u) {
                    Self::refuse(&r, format!("not a usable address ({why}); nothing was opened"), "litectl look https://example.org # a full address like this, or words to search for".into());
                    return None;
                }
                // Reuse the session's current tab when it is free to load in.
                let usable = cur.and_then(|c| self.with(c, |t| (t.state, t.edited, t.post, t.view.is_some(), crate::tabs::held_by_other(t, r.client.as_deref()))).map(|x| (c, x)));
                match usable {
                    Some((c, (State::Awake, false, false, true, false))) if !self.wrong_store(c, &u) => {
                        r.pin = Some(c);
                        self.with(c, |t| t.owner_used = Instant::now());
                        Some(r)
                    }
                    Some((c, (State::Frozen, false, false, _, false))) => {
                        self.thaw_pub(c);
                        r.pin = Some(c);
                        Some(r)
                    }
                    Some((c, (State::Asleep, false, _, false, false))) | Some((c, (State::Crashed, false, _, _, false))) => {
                        // Load the address in it straight away (no old page to restore).
                        if self.with(c, |t| t.state == State::Crashed).unwrap_or(false) {
                            self.with(c, |t| { t.state = State::Asleep; t.view = None; });
                        }
                        self.with(c, |t| { t.go_wait = Some((Instant::now(), u.clone())); t.go_fail = None; t.last_go = Some(u.clone()); t.owner_used = Instant::now(); });
                        self.wake_hidden(c, Some(u));
                        if let Some(cl) = r.client.clone() {
                            self.with(c, |t| t.in_use_by = Some(cl));
                        }
                        let _ = r.reply.send(serde_json::json!({"ok":true,"tab":c,"reused":"yes"}));
                        None
                    }
                    _ => {
                        match self.session_open(&s, &u) {
                            Ok((id, note)) => {
                                self.with(id, |t| { t.go_wait = Some((Instant::now(), u.clone())); t.go_fail = None; t.last_go = Some(u.clone()); });
                                if let Some(cl) = r.client.clone() {
                                    self.with(id, |t| t.in_use_by = Some(cl));
                                }
                                let mut v = serde_json::json!({"ok":true,"tab":id});
                                if let Some(n) = note {
                                    v["note"] = n.into();
                                }
                                let _ = r.reply.send(v);
                            }
                            Err(e) => Self::refuse(&r, e, "litectl tabs # then litectl close and a number, or litectl close --mine".into()),
                        }
                        None
                    }
                }
            }
            _ => {
                // A command on a tab: the one it names (reload N, mute N), its pin, else
                // the session's current tab.
                let named = if matches!(cmd.as_str(), "reload" | "mute") { r.args.iter().find_map(|a| a.trim_start_matches('t').parse::<u32>().ok()) } else { None };
                let Some(id) = named.or(r.pin).or(cur) else {
                    // prod8 (tester 5 item 7): its current tab was closed but it has others:
                    // say which, rather than "no tab yet" (not acted on: choosing one for
                    // the agent could land its action on a page it did not mean).
                    let others = self.owned(&s);
                    if !others.is_empty() {
                        let list: Vec<String> = others.iter().rev().map(|i| i.to_string()).collect();
                        Self::refuse(&r, format!("session {s}'s current tab was closed; nothing was done; its tabs are {} (most recent first)", list.join(", ")),
                            format!("litectl tab {} # then the command again", list[0]));
                        return None;
                    }
                    Self::refuse(&r, format!("session {s} has no tab yet; this command acts on your session's own tab"), "litectl look https://example.org # with your own address".into());
                    return None;
                };
                let Some((owner, state)) = self.with(id, |t| (t.owner.clone(), t.state)) else {
                    Self::refuse(&r, format!("tab {id}, your session's tab, has been closed; nothing was done"), "litectl tabs # or litectl look ADDRESS".into());
                    return None;
                };
                if owner.as_deref() != Some(s.as_str()) && !r.any {
                    Self::refuse(&r, self.not_yours(id, owner.as_deref()), "litectl tabs # your tabs; or litectl look ADDRESS".into());
                    return None;
                }
                if owner.as_deref() != Some(s.as_str()) {
                    // Acting on another's tab with --any-session: its owner is told.
                    self.with(id, |t| if t.owner.is_some() { t.foreign_nav.get_or_insert(format!("session {s} (with --any-session)")); });
                }
                r.pin = Some(id);
                self.with(id, |t| t.owner_used = Instant::now());
                // Someone else navigated this tab since this session's last command.
                if owner.as_deref() == Some(s.as_str()) {
                    if let Some(who) = self.with(id, |t| t.foreign_nav.take()).flatten() {
                        Self::add_note(&mut r, format!("tab {id} was navigated by {who} since your last command"));
                    }
                }
                match state {
                    State::Awake => Some(r),
                    // Build 15: about to be loaded again by itself: the command waits for it.
                    State::Crashed if self.with(id, |t| t.reloading).unwrap_or(false) => {
                        self.after_wake(id, r, Instant::now());
                        None
                    }
                    State::Crashed if cmd != "reload" && !crate::tabs::records(&cmd) => {
                        Self::refuse(&r, format!("tab {id} crashed; nothing was done"), format!("litectl reload {id}"));
                        None
                    }
                    State::Crashed => Some(r),
                    State::Frozen => {
                        self.thaw_pub(id);
                        Some(r)
                    }
                    State::Asleep => {
                        if self.with(id, |t| t.held_post && t.session.is_none()).unwrap_or(false) && cmd != "reload" {
                            Self::refuse(&r, format!("tab {id} showed the answer to a sent form and was not reloaded"), format!("litectl reload {id}"));
                            return None;
                        }
                        // Wake it hidden and run the command once its page is back.
                        if self.with(id, |t| t.view.is_none()).unwrap_or(false) {
                            self.wake_hidden(id, None);
                        }
                        self.after_wake(id, r, Instant::now());
                        None
                    }
                }
            }
        }
    }

    /// Run request `r` once tab `id` (woken hidden) has its page back (15 s at most).
    fn after_wake(&self, id: u32, r: Request, t0: Instant) {
        let me = self.me.clone();
        let mut r = Some(r);
        glib::timeout_add_local(Duration::from_millis(100), crate::control::gm("sessions.rs:447", move || {
            let Some(a) = me.upgrade() else { return glib::ControlFlow::Break };
            // (A tab that has crashed for good is told of at once.)
            let ready = a.with(id, |t| (t.state == State::Crashed && !t.reloading) || t.state == State::Awake && t.connected && t.view.as_ref().map(|v| !v.is_loading()).unwrap_or(false));
            match ready {
                None => {
                    if let Some(r) = r.take() {
                        Self::refuse(&r, format!("tab {id}, your session's tab, has been closed; nothing was done"), "litectl tabs".into());
                    }
                    glib::ControlFlow::Break
                }
                Some(true) => {
                    if let Some(r) = r.take() {
                        a.handle(r);
                    }
                    glib::ControlFlow::Break
                }
                Some(false) if t0.elapsed() > Duration::from_secs(15) => {
                    if let Some(r) = r.take() {
                        Self::refuse(&r, format!("tab {id} is still waking after 15 s; nothing was done"), "litectl tabs # then the command again".into());
                    }
                    glib::ControlFlow::Break
                }
                Some(false) => glib::ControlFlow::Continue,
            }
        }));
    }

    fn not_yours(&self, id: u32, owner: Option<&str>) -> String {
        match owner {
            Some(o) => format!("tab {id} belongs to another agent session ({o}); nothing was done"),
            None => format!("tab {id} is not one of your session's tabs (a person's or the default session's); nothing was done"),
        }
    }

    /// The default session (no LITE_SESSION): as before, but a tab a named session owns
    /// is not acted on, loaded over or closed without `--any-session`.
    fn default_route(&self, mut r: Request) -> Option<Request> {
        let cmd = r.cmd.as_str();
        if matches!(cmd, "tabs" | "open" | "tab" | "session" | "mute") {
            return Some(r);
        }
        if cmd == "go" {
            if self.target_of(&r).and_then(|c| self.with(c, |t| t.signin.is_some())).unwrap_or(false) {
                r.pin = None;
                r.args.push("--new-tab".into());
                return Some(r);
            }
            // Load over the shown tab only if no session owns it; else open a new tab.
            if !r.any && self.target_of(&r).and_then(|c| self.owner_of(c)).is_some() {
                r.args.push("--new-tab".into());
            }
            return Some(r);
        }
        // prod6 finishing (LITE_MODE_PINNED): the default session's `mode` (no pin from
        // an earlier step of the same run) acts on the tab its last command acted on or
        // opened, if no agent session owns it, and not on whatever tab the window shows
        // now (a person switching tabs made `mode full` land on another site, or be
        // refused, which left `noscripts` saved for the first).
        if cmd == "mode" && r.pin.is_none() {
            if let Some(l) = self.default_cmd_tab.get().filter(|l| self.with(*l, |t| t.owner.is_none()).unwrap_or(false)) {
                r.pin = Some(l);
            }
        }
        let id = if cmd == "close" || cmd == "reload" { r.args.iter().find_map(|a| a.trim_start_matches('t').parse::<u32>().ok()).or(self.target_of(&r)) } else { self.target_of(&r) };
        let mut id = id;
        if let (Some(i), false) = (id, r.any) {
            if self.owner_of(i).is_none() && !matches!(cmd, "mem" | "log" | "help" | "history" | "downloads" | "quit") {
                // prod8: last use, for the default session's tab cap.
                self.with(i, |t| t.owner_used = Instant::now());
                self.default_cmd_tab.set(Some(i));
            }
        }
        if let (Some(i), false) = (id, r.any) {
            if self.owner_of(i).is_none() {
                // The default session's last own tab, for when the window moves to an
                // agent's tab before its next command.
                self.default_last.set(Some(i));
            } else if cmd != "close" && cmd != "reload" || !r.args.iter().any(|a| a.trim_start_matches('t').parse::<u32>().is_ok()) {
                // prod6: the window shows an agent session's tab (a person switched to
                // it): act on the default session's own last tab instead of refusing.
                let back = self.default_last.get().filter(|l| self.with(*l, |t| t.owner.is_none()).unwrap_or(false));
                if let Some(l) = back {
                    r.pin = Some(l);
                    id = Some(l);
                    // Hidden, it may have been frozen or slept for memory: bring it back
                    // (hidden) and run the command then, as for a named session.
                    match self.with(l, |t| t.state) {
                        Some(State::Frozen) => self.thaw_pub(l),
                        Some(State::Asleep) if !matches!(cmd, "close") => {
                            if self.with(l, |t| t.view.is_none()).unwrap_or(false) {
                                self.wake_hidden(l, None);
                            }
                            self.after_wake(l, r, Instant::now());
                            return None;
                        }
                        _ => {}
                    }
                }
            }
        }
        if let (Some(id), false) = (id, r.any) {
            if let Some(o) = self.owner_of(id) {
                Self::refuse(&r, format!("tab {id} belongs to agent session {o}; nothing was done"),
                    "litectl look https://example.org # with your own address: a tab of your own; --any-session acts on this one anyway".into());
                return None;
            }
        }
        if r.any {
            if let Some(id) = id {
                self.with(id, |t| if t.owner.is_some() { t.foreign_nav.get_or_insert("the default session (with --any-session)".into()); });
            }
        }
        Some(r)
    }

    /// Every 2 s (budget pass): end sessions idle past LITE_SESSION_IDLE_MIN (their tabs
    /// are closed), and forget sessions whose tabs are all gone.
    pub fn session_tick(&self) {
        
        let Some(lim) = idle_limit() else { return };
        let idle: Vec<String> = self.sessions.borrow().iter().filter(|(_, x)| x.last.elapsed() > lim).map(|(k, _)| k.clone()).collect();
        for s in idle {
            let mine = self.owned(&s);
            for id in &mine {
                self.close(*id);
            }
            self.sessions.borrow_mut().remove(&s);
            self.note(format!("session {s}: idle for over {} min; its {} tab(s) closed", lim.as_secs() / 60, mine.len()));
        }
    }

    /// The mode for `uri` in tab `id`: the owner session's own choice for that site if it
    /// made one, else the saved site mode.
    pub fn mode_for(&self, id: u32, uri: &str) -> Mode {
        {
            if let Some(o) = self.owner_of(id) {
                let site = crate::tabs::site(uri);
                if let Some(m) = self.sessions.borrow().get(&o).and_then(|x| x.modes.get(&site).copied()) {
                    return m;
                }
                // prod6 (LITE_SESSION_MODE_SNAPSHOT): while a session's tab stays on a
                // site, it keeps the site's saved mode as it was when the tab came to the
                // site. A mode saved meanwhile by someone else (a person, the default
                // session) applies from the tab's next site, not half way through its work.
                let saved = self.modes.borrow().for_uri(uri);
                if !site.is_empty() {
                    return self.with(id, |t| match &t.mode_snap {
                        Some((s0, m)) if *s0 == site => *m,
                        _ => { t.mode_snap = Some((site.clone(), saved)); saved }
                    }).unwrap_or(saved);
                }
                return saved;
            }
        }
        self.modes.borrow().for_uri(uri)
    }

    /// `mode X` from a named session: for that session's tabs on the site, not saved.
    /// Returns the site, or None when the request is not a session's.
    pub fn session_mode(&self, r: &Request, id: u32, mode: Mode) -> Option<String> {
        let s = r.session.clone().filter(|_| true)?;
        let uri = self.with(id, |t| t.view.as_ref().and_then(|v| v.uri()).map(|u| u.to_string()).unwrap_or(t.uri.clone())).unwrap_or_default();
        let site = crate::tabs::site(&uri);
        self.sessions.borrow_mut().entry(s.clone()).or_insert_with(|| Sess { current: None, last: Instant::now(), modes: HashMap::new() }).modes.insert(site.clone(), mode);
        self.note(format!("tab {id}: mode {} for session {s} on {site} (not saved)", mode.name()));
        Some(site)
    }

    /// A person navigated tab `id` from the window (address bar, Back, Forward, Reload):
    /// its owner session is told in its next reply.
    pub fn person_nav(&self, id: u32, how: &str) {
        self.with(id, |t| if t.owner.is_some() { t.foreign_nav = Some(format!("a person ({how})")); });
    }
}

impl App {
    /// prod6 (LITE_PLAIN_ERRORS): why lite could not reach a page's content, in plain
    /// words, with the next command to try. Replaces "this page has no agent script".
    pub fn no_script_reason(&self, id: u32) -> (String, String) {
        let v = self.view_of(id);
        let loading = v.as_ref().map(|v| v.is_loading()).unwrap_or(false);
        let uri = self.with(id, |t| t.uri.clone()).unwrap_or_default();
        if loading && !uri.starts_with("about:") {
            return (format!("tab {id} is still loading its page; nothing was done"),
                    "litectl sleep 3 # then the command again".into());
        }
        if uri.is_empty() || uri.starts_with("about:") {
            return (format!("tab {id} has no web page yet ({})", if uri.is_empty() { "empty" } else { uri.as_str() }),
                    "litectl look https://example.org # with your own address".into());
        }
        // prod8 (tester 5 item 7, LITE_HTML_STARTING): an HTML page whose agent script is
        // not there yet (a tab just woken or opened among many, under load) is a page still
        // starting, not "this kind of page" (7 such replies on plain local pages).
        {
            let mime = v.as_ref().and_then(|v| v.main_resource()).and_then(|r| r.response()).and_then(|r| r.mime_type()).map(|m| m.to_string()).unwrap_or_default();
            let state = self.with(id, |t| t.state);
            if mime.is_empty() || mime.contains("html") || state != Some(crate::tabs::State::Awake) {
                return (format!("tab {id} is still starting its page (waking or just loaded; its page script is not ready yet); nothing was done"),
                        "litectl sleep 3 # then the command again".into());
            }
        }
        (format!("lite cannot read or act on this kind of page in tab {id} (a PDF, an image, a file listing or an error page); nothing was done"),
         "litectl reload # if it should be a web page; to see it: litectl shot /tmp/page.png".into())
    }
}
