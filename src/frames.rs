//! r9t frames: text and controls from every frame of a page, same-site or not.
//!
//! How it works:
//!   - agent.js is injected into every frame (lite's isolated world). In a sub-frame it
//!     only opens a link: it posts {t:"poll"} to the "litef" handler with its path (the
//!     window indexes from the top page, "1" or "1.0"), and lite holds the reply.
//!   - To ask a frame something, lite answers its held poll with the request. The frame
//!     at once posts a new poll, works on the request and posts {t:"res"} with the answer.
//!     Nothing goes through the page's own world, so pages cannot see or fake it, and
//!     frames from other sites are reached the same way as same-site ones.
//!   - A frame starts its agent on its first request; its refs start at k * 100000
//!     (k is given here, once per frame document), so a ref names its frame.
//!   - The list for a tab is emptied when the tab's main frame loads a new page. A frame
//!     that loads a new page itself registers again under the same path; the old entry
//!     goes, and requests still waiting on it are answered {replaced: true}.
//!   - Pages without frames never post anything, so they cost nothing here.
//!
//! Frames a content blocker blocks never load, so they never get an agent either.
//! fix2: frames from the tracker list are blocked by default (LITE_FRAME_BLOCK), and a
//! frame from such a host that loads anyway is told "bye" and never read.

use crate::drive::WaitSpec;
use crate::tabs::App;
use gtk4::glib;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use webkit6::javascriptcore;
use webkit6::ScriptMessageReply;

/// Refs at or above this number belong to a frame: frame k = ref / BASE.
pub const BASE: u32 = 100_000;
/// At most this many frames per tab are linked (ad-heavy pages); more get "bye".
const MAX_FRAMES: usize = 40;

/// One linked frame document.
struct Rec {
    fid: String,
    k: u32,
    path: String,
    url: String,
    /// The frame's waiting poll, answered with the next request.
    held: Option<(ScriptMessageReply, javascriptcore::Context)>,
    /// Requests made while no poll was waiting.
    queue: Vec<String>,
    /// Requests in a row that got no answer; two and the entry is dropped.
    misses: u8,
    /// r9u fix6: the frame's document said it is being left (beforeunload/pagehide):
    /// a new page is on its way into this frame.
    leaving: bool,
}

#[derive(Default)]
struct TabF {
    recs: Vec<Rec>,
    next_k: u32,
    joins: Vec<Weak<RefCell<Join>>>,
}

type Cb = Box<dyn FnOnce(&App, Option<Value>)>;

thread_local! {
    // GTK runs on one thread, so the registry lives in thread-locals (no App fields).
    static REG: RefCell<HashMap<u32, TabF>> = RefCell::new(HashMap::new());
    static PEND: RefCell<HashMap<u64, (u32, String, Cb)>> = RefCell::new(HashMap::new());
    static RID: Cell<u64> = const { Cell::new(0) };
}

/// Answer a held poll (or a result message) with a request string, or null.
fn answer(held: (ScriptMessageReply, javascriptcore::Context), s: Option<&str>) {
    let (reply, ctx) = held;
    let v = match s {
        Some(s) => javascriptcore::Value::new_string(&ctx, Some(s)),
        None => javascriptcore::Value::new_null(&ctx),
    };
    reply.return_value(&v);
}

/// Does tab `tab` have linked frames?
pub fn has_frames(tab: u32) -> bool {
    REG.with(|r| r.borrow().get(&tab).map(|t| !t.recs.is_empty()).unwrap_or(false))
}

/// (fid, path, address) of the frame whose refs start at k * BASE.
pub fn by_k(tab: u32, k: u32) -> Option<(String, String, String)> {
    REG.with(|r| r.borrow().get(&tab)?.recs.iter().find(|x| x.k == k).map(|x| (x.fid.clone(), x.path.clone(), x.url.clone())))
}

/// fid of the frame at `path`.
pub fn by_path(tab: u32, path: &str) -> Option<String> {
    REG.with(|r| r.borrow().get(&tab)?.recs.iter().find(|x| x.path == path).map(|x| x.fid.clone()))
}

fn path_of(tab: u32, fid: &str) -> Option<String> {
    REG.with(|r| r.borrow().get(&tab)?.recs.iter().find(|x| x.fid == fid).map(|x| x.path.clone()))
}

/// The addresses of frame `fid` and of the frames around it.
fn around(tab: u32, fid: &str) -> Vec<String> {
    let Some(p) = path_of(tab, fid) else { return vec![] };
    frame_urls(tab).into_iter().filter(|(q, _)| *q == p || p.starts_with(&format!("{q}."))).map(|(_, u)| u).collect()
}

/// {window index: entry} of the block-listed frames directly under path `under` ("": the page).
pub fn listed_frames(tab: u32, under: &str) -> Value {
    let m: serde_json::Map<String, Value> = frame_urls(tab).into_iter()
        .filter_map(|(p, u)| Some((p.strip_prefix(under).filter(|j| !j.contains('.'))?.to_string(), crate::signed::blocked(&u)?.into()))).collect();
    m.into()
}

/// Short frame name for replies (address without the scheme, 60 characters).
pub fn label(url: &str) -> String {
    url.trim_start_matches("https://").trim_start_matches("http://").chars().take(60).collect()
}

/// Answer every request still waiting on `fids` of `tab` with `v`.
fn fail_pending(a: &App, tab: u32, fids: &[String], v: Option<Value>) {
    let cbs: Vec<Cb> = PEND.with(|p| {
        let mut p = p.borrow_mut();
        let rids: Vec<u64> = p.iter().filter(|(_, (t, f, _))| *t == tab && fids.contains(f)).map(|(r, _)| *r).collect();
        rids.into_iter().filter_map(|r| p.remove(&r)).map(|(_, _, cb)| cb).collect()
    });
    for cb in cbs {
        cb(a, v.clone());
    }
}

/// The main frame of `tab` loaded a new page (or the tab closed): forget its frames.
pub fn reset(a: &App, tab: u32) {
    let gone: Vec<(String, Option<(ScriptMessageReply, javascriptcore::Context)>)> = REG.with(|r| {
        let mut r = r.borrow_mut();
        match r.get_mut(&tab) {
            Some(t) => t.recs.drain(..).map(|mut x| (x.fid.clone(), x.held.take())).collect(),
            None => vec![],
        }
    });
    if gone.is_empty() {
        return;
    }
    let mut fids = vec![];
    for (f, h) in gone {
        if let Some(h) = h {
            answer(h, None); // a frame still alive asks again and is linked anew
        }
        fids.push(f);
    }
    fail_pending(a, tab, &fids, None);
}

/// A message from a frame's link (the "litef" handler). Always keeps the reply.
pub fn on_message(a: &App, tab: u32, value: &javascriptcore::Value, reply: &ScriptMessageReply) -> bool {
    let Some(ctx) = value.context() else {
        reply.return_error_message("no context");
        return true;
    };
    let held = (reply.clone(), ctx);
    let m: Value = serde_json::from_str(value.to_str().as_str()).unwrap_or_default();
    let fid = m["fid"].as_str().unwrap_or("").to_string();
    match m["t"].as_str() {
        Some("res") => {
            answer(held, None);
            REG.with(|r| {
                if let Some(x) = r.borrow_mut().get_mut(&tab).and_then(|t| t.recs.iter_mut().find(|x| x.fid == fid)) {
                    x.misses = 0;
                }
            });
            let cb = m["rid"].as_u64().and_then(|rid| PEND.with(|p| p.borrow_mut().remove(&rid)));
            if let Some((_, _, cb)) = cb {
                cb(a, Some(m["res"].clone()));
            }
        }
        Some("poll") if !fid.is_empty() => {
            let path = m["path"].as_str().unwrap_or("").chars().take(40).collect::<String>();
            let url = m["url"].as_str().unwrap_or("").to_string();
            let claimed = m["k"].as_u64().unwrap_or(0) as u32;
            let mut held = Some(held);
            let (mut give, mut bye, mut is_new, mut replaced) = (None::<String>, false, false, vec![]);
            REG.with(|r| {
                let mut r = r.borrow_mut();
                let t = r.entry(tab).or_default();
                if let Some(x) = t.recs.iter_mut().find(|x| x.fid == fid) {
                    x.url = url.clone();
                    x.path = path.clone();
                    if x.queue.is_empty() {
                        x.held = held.take();
                    } else {
                        give = Some(x.queue.remove(0));
                    }
                } else if t.recs.len() >= MAX_FRAMES || crate::modes::tracker_url(&url) {
                    // fix2 (bug 4): a frame from a tracker host is never linked, so its
                    // text is never read to the agent (if the blocker let it load at all).
                    bye = true;
                } else {
                    // An older document at this path has gone (the frame loaded a new page).
                    replaced = t.recs.iter().filter(|x| x.path == path).map(|x| x.fid.clone()).collect();
                    t.recs.retain(|x| x.path != path);
                    // A frame linked again after being dropped keeps its number (its refs).
                    let k = if claimed > 0 && claimed <= t.next_k && !t.recs.iter().any(|x| x.k == claimed) {
                        claimed
                    } else {
                        t.next_k += 1;
                        t.next_k
                    };
                    t.recs.push(Rec { fid: fid.clone(), k, path, url, held: held.take(), queue: vec![], misses: 0, leaving: false });
                    is_new = true;
                }
            });
            if let Some(h) = held {
                answer(h, Some(if bye { r#"{"op":"bye"}"# } else { give.as_deref().unwrap_or("") }));
            }
            if !replaced.is_empty() {
                fail_pending(a, tab, &replaced, Some(json!({"replaced": true})));
            }
            if is_new {
                join_new_frame(a, tab, &fid);
            }
        }
        Some("leaving") => {
            // r9u fix6: note it; the frame's next document registers anew at its path.
            answer(held, None);
            REG.with(|r| {
                if let Some(x) = r.borrow_mut().get_mut(&tab).and_then(|t| t.recs.iter_mut().find(|x| x.fid == fid)) {
                    x.leaving = true;
                }
            });
        }
        _ => answer(held, None),
    }
    true
}

/// Send request `req` to frame `fid` of `tab`; `cb` gets the answer, or None when the
/// frame did not answer within `ms` (or is not linked).
pub fn request(a: &App, tab: u32, fid: &str, mut req: Value, ms: u64, cb: impl FnOnce(&App, Option<Value>) + 'static) {
    let rid = RID.with(|r| {
        r.set(r.get() + 1);
        r.get()
    });
    req["rid"] = rid.into();
    // A frame that misses a text dump is dropped at once (a removed frame would
    // otherwise slow the next read too); other requests allow two misses.
    let max_miss: u8 = if req["op"] == "dump" { 1 } else { 2 };
    let (found, held) = REG.with(|r| {
        let mut r = r.borrow_mut();
        let Some(x) = r.get_mut(&tab).and_then(|t| t.recs.iter_mut().find(|x| x.fid == fid)) else { return (false, None) };
        req["k"] = x.k.into();
        let s = req.to_string();
        match x.held.take() {
            Some(h) => (true, Some((h, s))),
            None => {
                x.queue.push(s);
                (true, None)
            }
        }
    });
    if !found {
        return cb(a, None);
    }
    PEND.with(|p| p.borrow_mut().insert(rid, (tab, fid.to_string(), Box::new(cb))));
    if let Some((h, s)) = held {
        answer(h, Some(&s));
    }
    let me = a.me.clone();
    glib::timeout_add_local_once(Duration::from_millis(ms), crate::control::g0("frames.rs:259", move || {
        let Some(a) = me.upgrade() else { return };
        let Some((tab, fid, cb)) = PEND.with(|p| p.borrow_mut().remove(&rid)) else { return };
        // No answer: count a miss; a frame that misses too many is dropped (its document
        // has most likely gone). If it is alive, it links again by itself.
        let drop = REG.with(|r| {
            let mut r = r.borrow_mut();
            let t = r.get_mut(&tab)?;
            let i = t.recs.iter().position(|x| x.fid == fid)?;
            t.recs[i].misses += 1;
            if t.recs[i].misses >= max_miss {
                Some(t.recs.remove(i).held)
            } else {
                None
            }
        });
        if let Some(Some(h)) = drop {
            answer(h, None);
        }
        cb(&a, None);
    }));
}

/// Send `req` to every linked frame of `tab`; `done` gets (fid, path, address, answer).
pub fn request_all(a: &App, tab: u32, req: Value, ms: u64, done: impl FnOnce(&App, Vec<(String, String, String, Option<Value>)>) + 'static) {
    let list: Vec<(String, String, String)> =
        REG.with(|r| r.borrow().get(&tab).map(|t| t.recs.iter().map(|x| (x.fid.clone(), x.path.clone(), x.url.clone())).collect()).unwrap_or_default());
    if list.is_empty() {
        return done(a, vec![]);
    }
    type Acc = (Vec<(String, String, String, Option<Value>)>, usize, Option<Box<dyn FnOnce(&App, Vec<(String, String, String, Option<Value>)>)>>);
    let acc: Rc<RefCell<Acc>> = Rc::new(RefCell::new((vec![], list.len(), Some(Box::new(done)))));
    for (fid, path, url) in list {
        let acc = acc.clone();
        let (f2, p2, u2) = (fid.clone(), path, url);
        request(a, tab, &fid, req.clone(), ms, move |a, res| {
            let fin = {
                let mut g = acc.borrow_mut();
                g.0.push((f2, p2, u2, res));
                g.1 -= 1;
                if g.1 == 0 {
                    g.2.take().map(|d| (d, std::mem::take(&mut g.0)))
                } else {
                    None
                }
            };
            if let Some((d, all)) = fin {
                d(a, all);
            }
        });
    }
}

/// Send `req` to every linked frame except `skip`, not waiting for answers.
pub fn broadcast(a: &App, tab: u32, req: Value, skip: Option<&str>) {
    let fids: Vec<String> = REG.with(|r| r.borrow().get(&tab).map(|t| t.recs.iter().map(|x| x.fid.clone()).collect()).unwrap_or_default());
    for f in fids.into_iter().filter(|f| Some(f.as_str()) != skip) {
        request(a, tab, &f, req.clone(), 1500, |_, _| {});
    }
}

/// What every frame of `tab` holds, as a JSON object {path: dump} for agent.js (or
/// "null" with no frames). Frames still loading get up to 1.5 s more.
/// fix2: `ids` asks each frame to put element ids in its control lines (snapshot --ids).
pub fn dumps(a: &App, tab: u32, ids: bool, done: impl FnOnce(&App, String) + 'static) {
    if !has_frames(tab) {
        return done(a, "null".into());
    }
    dumps_try(a, tab, ids, Instant::now(), Box::new(done));
}

fn dumps_try(a: &App, tab: u32, ids: bool, t0: Instant, done: Box<dyn FnOnce(&App, String)>) {
    let req = if ids { json!({"op":"dump","ids":true}) } else { json!({"op":"dump"}) };
    request_all(a, tab, req, 1200, move |a, list| {
        let loading = list.iter().any(|(_, _, _, r)| r.as_ref().map(|v| v["ready"] == "loading").unwrap_or(false));
        if loading && t0.elapsed() < Duration::from_millis(1500) {
            let me = a.me.clone();
            glib::timeout_add_local_once(Duration::from_millis(150), crate::control::g0("frames.rs:336", move || {
                if let Some(a) = me.upgrade() {
                    dumps_try(&a, tab, ids, t0, done);
                }
            }));
            return;
        }
        let mut obj = serde_json::Map::new();
        for (_, path, _, r) in list {
            if let Some(v) = r.filter(|v| v.get("blocks").is_some()) {
                obj.insert(path, v);
            }
        }
        done(a, if obj.is_empty() { "null".into() } else { Value::Object(obj).to_string() })
    });
}

// ---------------------------------------------------------------- waiting for text

/// One `wait TEXT` (or action --wait) spread over the top page and its frames. Text
/// that appears in any of them ends it; `--gone` ends when it is gone from all of them.
pub struct Join {
    tab: u32,
    text: String,
    gone: bool,
    exact: bool,
    /// Mode for frames linked when the wait starts ("after" or "now").
    mode: &'static str,
    ms: u64,
    t0: Instant,
    done: Option<Box<dyn FnOnce(&App, Value)>>,
    top_ok: bool,
    /// Frames (fid) the text must still be gone from (--gone only).
    pending: Vec<String>,
    asked: bool,
}

/// Wrap `done` for a wait on tab `tab`; the top page's answer goes to `join_top`.
pub fn join_new(tab: u32, spec: &WaitSpec, t0: Instant, done: Box<dyn FnOnce(&App, Value)>) -> Rc<RefCell<Join>> {
    Rc::new(RefCell::new(Join {
        tab,
        text: spec.text.clone(),
        gone: spec.gone,
        exact: spec.exact,
        mode: if spec.mode == "now" || spec.mode == "new" { "now" } else { "after" },
        ms: spec.ms,
        t0,
        done: Some(done),
        top_ok: false,
        pending: vec![],
        asked: false,
    }))
}

/// Start the wait in every linked frame, and in frames linked while it runs.
pub fn join_start(a: &App, j: &Rc<RefCell<Join>>) {
    let tab = j.borrow().tab;
    let fids: Vec<String> = REG.with(|r| {
        let mut r = r.borrow_mut();
        let t = r.entry(tab).or_default();
        t.joins.retain(|w| w.upgrade().map(|j| j.borrow().done.is_some()).unwrap_or(false));
        t.joins.push(Rc::downgrade(j));
        t.recs.iter().map(|x| x.fid.clone()).collect()
    });
    let mode = j.borrow().mode;
    for f in fids {
        join_send(a, j, &f, mode);
    }
}

fn join_send(a: &App, j: &Rc<RefCell<Join>>, fid: &str, mode: &str) {
    let req = {
        let mut g = j.borrow_mut();
        let left = g.ms.saturating_sub(g.t0.elapsed().as_millis() as u64);
        if left == 0 || g.done.is_none() {
            return;
        }
        if g.gone {
            g.pending.push(fid.to_string());
        }
        g.asked = true;
        (json!({"op":"wait","text":g.text,"gone":g.gone,"mode":mode,"ms":left,"exact":g.exact}), left)
    };
    let (j2, f2) = (j.clone(), fid.to_string());
    request(a, j.borrow().tab, fid, req.0, req.1 + 1500, move |a, res| join_frame(a, &j2, &f2, res));
}

/// A frame linked while waits run on its tab: they start there too (any copy counts).
fn join_new_frame(a: &App, tab: u32, fid: &str) {
    let js: Vec<Rc<RefCell<Join>>> =
        REG.with(|r| r.borrow().get(&tab).map(|t| t.joins.iter().filter_map(|w| w.upgrade()).collect()).unwrap_or_default());
    for j in js {
        if j.borrow().done.is_some() {
            join_send(a, &j, fid, "new");
        }
    }
}

fn join_frame(a: &App, j: &Rc<RefCell<Join>>, fid: &str, res: Option<Value>) {
    let (gone, ms) = {
        let g = j.borrow();
        if g.done.is_none() {
            return;
        }
        (g.gone, g.t0.elapsed().as_millis() as u64)
    };
    let ok = res.as_ref().map(|v| v["ok"] == true).unwrap_or(false);
    if !gone {
        if ok {
            join_finish(a, j, json!({"ok":true,"ms":ms}));
        }
        return;
    }
    if ok || res.is_none() || res.as_ref().map(|v| v.get("replaced").is_some()).unwrap_or(false) {
        // Gone from this frame (or the frame itself went).
        let fin = {
            let mut g = j.borrow_mut();
            g.pending.retain(|f| f != fid);
            g.top_ok && g.pending.is_empty()
        };
        if fin {
            join_finish(a, j, json!({"ok":true,"ms":ms}));
        }
    } else {
        join_finish(a, j, json!({"ok":false,"timeout":true,"ms":ms,"seen":[]}));
    }
}

/// The top page's answer (the old wait machinery calls this once).
pub fn join_top(a: &App, j: &Rc<RefCell<Join>>, v: Value) {
    if v["ok"] == true && j.borrow().gone {
        let fin = {
            let mut g = j.borrow_mut();
            g.top_ok = true;
            g.pending.is_empty()
        };
        if fin {
            join_finish(a, j, v);
        }
        return;
    }
    join_finish(a, j, v);
}

fn join_finish(a: &App, j: &Rc<RefCell<Join>>, v: Value) {
    let (d, asked, tab) = {
        let mut g = j.borrow_mut();
        (g.done.take(), g.asked, g.tab)
    };
    let Some(d) = d else { return };
    d(a, v);
    // Stop the watches still running in frames.
    if asked {
        broadcast(a, tab, json!({"op":"unwait"}), None);
    }
}

// ---------------------------------------------------------------- acting in a frame

/// click/fill/press on ref `n` (or press with no ref) inside frame `fid` of `tab`.
/// The frame acts, waits until it is quiet (or for --wait TEXT inside it) and replies
/// with what changed there, like an action on the top page.
#[allow(clippy::too_many_arguments)]
/// r9u fix6: (path, address) of every linked frame of `tab`, to see whether an action
/// in one frame loaded a new page into another (a picker frame that fills a card frame).
pub fn frame_urls(tab: u32) -> Vec<(String, String)> {
    REG.with(|r| r.borrow().get(&tab).map(|t| t.recs.iter().map(|x| (x.path.clone(), x.url.clone())).collect()).unwrap_or_default())
}

/// r9u fix6 (loop 3): frames of `tab` whose document is being left (a new page is coming).
fn leaving(tab: u32) -> Vec<String> {
    REG.with(|r| r.borrow().get(&tab).map(|t| t.recs.iter().filter(|x| x.leaving).map(|x| x.fid.clone()).collect()).unwrap_or_default())
}

/// r9u fix6 (LITE_FIX6): an action whose reply says "nothing" is checked against the
/// page's frames: a frame that now has a new address replaces "nothing" with
/// `frame_loaded` and the new address(es). Loop 3: it waits (every 50 ms, `tries` times)
/// only while a frame that was not being left before the action is being left now (its
/// document sent "leaving" on beforeunload); otherwise it replies at once, so a click that
/// really does nothing on a page with frames costs no extra time.
pub fn note_other_frames(me: Weak<App>, tab: u32, before: Vec<(String, String)>, o: serde_json::Map<String, Value>, tries: u32, send: Rc<dyn Fn(Value)>) {
    let was = before_leaving(&before);
    note_frames_loop(me, tab, before, was, o, tries, send);
}

/// The "leaving" fids known when `before` was taken are carried in it as ("\u{1}", fid).
fn before_leaving(before: &[(String, String)]) -> Vec<String> {
    before.iter().filter(|(p, _)| p == "\u{1}").map(|(_, f)| f.clone()).collect()
}

/// `frame_urls` plus the frames being left at this moment (for note_other_frames).
pub fn frame_state(tab: u32) -> Vec<(String, String)> {
    let mut v = frame_urls(tab);
    v.extend(leaving(tab).into_iter().map(|f| ("\u{1}".to_string(), f)));
    v
}

fn note_frames_loop(me: Weak<App>, tab: u32, before: Vec<(String, String)>, was: Vec<String>, mut o: serde_json::Map<String, Value>, tries: u32, send: Rc<dyn Fn(Value)>) {
    let now = frame_urls(tab);
    let new: Vec<String> = now.iter().filter(|x| !before.contains(x)).map(|(_, u)| label(u)).collect();
    let coming = leaving(tab).iter().any(|f| !was.contains(f));
    if !new.is_empty() {
        o.remove("nothing");
        o.insert("frame_loaded".into(), "a frame on this page loads a new address: litectl read (or snapshot) shows its text".into());
        o.insert("frame_now".into(), new.into_iter().take(3).collect::<Vec<_>>().into());
        return send(Value::Object(o));
    }
    if !coming || tries == 0 || me.upgrade().is_none() {
        return send(Value::Object(o));
    }
    glib::timeout_add_local_once(Duration::from_millis(50), crate::control::g0("frames.rs:546", move || note_frames_loop(me, tab, before, was, o, tries - 1, send)));
}

thread_local! {
    /// The click options of the action being sent (hover, drag target, point, right,
    /// double, hold): set by drive.rs just before `act`, taken by it.
    pub static ACT_OPTS: RefCell<Option<Value>> = const { RefCell::new(None) };
}

pub fn act(a: &App, tab: u32, fid: String, n: Option<u32>, kind: String, arg: String, wait: Option<WaitSpec>, send: Rc<dyn Fn(Value)>) {
    let opts = ACT_OPTS.with(|o| o.borrow_mut().take()).unwrap_or(Value::Null);
    // A frame that shows a site on the block list (a payment form in a shop): signed.rs.
    if opts["judge"].as_u64().unwrap_or(0) > 0 {
        // A blank frame has no address of its own: all it sits inside count.
        let mut at = around(tab, &fid);
        if !opts["listed"].is_null() {
            at.push(a.uri_now(tab));
        }
        if let Some(v) = crate::signed::listed_refusal(&at) {
            return send(v);
        }
    }
    let mut opts = opts;
    if !opts["listed"].is_null() {
        opts["listedFrames"] = listed_frames(tab, &format!("{}.", path_of(tab, &fid).unwrap_or_default()));
    }
    let hovering = opts["hover"] == true;
    let dragging = !opts["dragTo"].is_null();
    let urls_before = frame_state(tab);
    // Text that is already in the other frames does not count for a later wait.
    broadcast(a, tab, json!({"op":"mark"}), Some(&fid));
    let w = wait.as_ref().map(|w| json!({"text":w.text,"gone":w.gone,"ms":w.ms,"exact":w.exact}));
    let req = json!({"op":"act","kind":kind,"n":n,"arg":arg,"w":w,"opts":opts.clone()});
    let t0 = Instant::now();
    let ms = wait.as_ref().map(|w| w.ms).unwrap_or(3000) + 3000;
    let did = match n {
        Some(n) => format!("{} [{n}]", if hovering { "moved the pointer over" } else if dragging { "dragged" } else if kind == "click" { "clicked" } else if kind == "fill" { "filled" } else { "pressed a key on" }),
        None => format!("pressed {arg}"),
    };
    let path = path_of(tab, &fid).unwrap_or_default();
    request(a, tab, &fid, req, ms, move |a, res| {
        let mut o = match res {
            Some(Value::Object(o)) => o,
            _ => {
                return send(json!({"ok":false,"tab":tab,"error":"the frame did not answer; it may be loading a new page",
                    "next":"litectl snapshot"}))
            }
        };
        if o.get("replaced").is_some() {
            // The action loaded a new page in the frame: its refs are void.
            let mut out = json!({"ok":true,"tab":tab,"did":did,"page":"new page in the frame; its old refs are void","next":"litectl snapshot"});
            if let Some(w) = wait {
                let left = w.ms.saturating_sub(t0.elapsed().as_millis() as u64).max(100);
                let (gone, wms) = (w.gone, w.ms);
                let spec = WaitSpec { mode: "now", ms: left, ..w };
                return a.wait_text(tab, spec, Box::new(move |_a, r| {
                    if r["ok"] != true {
                        return send(crate::drive::wait_failed(&r, gone, wms, Some(&did)));
                    }
                    out["waited"] = format!("{} ms", t0.elapsed().as_millis()).into();
                    send(out)
                }));
            }
            return send(out);
        }
        if let Some(route) = o.get("route").and_then(|r| r.as_array()).and_then(|r| r.first()).and_then(|j| j.as_u64()) {
            // The key goes on to a frame inside this one (it has the focus).
            return match by_path(tab, &format!("{path}.{route}")) {
                Some(f) => {
                    ACT_OPTS.with(|o| *o.borrow_mut() = Some(opts));
                    act(a, tab, f, None, kind, arg, wait, send)
                }
                None => send(json!({"ok":false,"tab":tab,"error":"the focus is in a frame lite cannot reach","next":"litectl snapshot # then press the key with a ref"})),
            };
        }
        o.insert("tab".into(), tab.into());
        if o.get("ok") != Some(&Value::Bool(true)) {
            return send(Value::Object(o));
        }
        if let Some(wr) = o.remove("waited") {
            if wr["ok"] != true {
                let w = wait.as_ref().unwrap();
                return send(crate::drive::wait_failed(&json!({"timeout":true,"seen":wr.get("seen").cloned().unwrap_or(json!([]))}), w.gone, w.ms, Some(&did)));
            }
            o.insert("waited".into(), format!("{} ms", t0.elapsed().as_millis()).into());
        }
        o.insert("untrusted".into(), true.into());
        if o.contains_key("nothing") {
            return note_other_frames(a.me.clone(), tab, urls_before, o, 20, send);
        }
        send(Value::Object(o))
    });
}
