//! Agent mode: how an agent's tab loads a page (a person's tab always loads everything).
//!
//!   lean  - pictures wait (WebKit's own "load images automatically" is off), and a small
//!           content filter blocks web fonts, video and sound. Scripts and styles run.
//!   full  - everything, as in a person's tab.
//!
//! An agent's tab starts lean. It goes to full when the command asks (`--pictures`,
//! `shot`), or by itself when the lean page is empty, is mostly a picture or a canvas, has
//! controls that are only pictures, or asks for pictures or scripts. A bot check is never
//! answered by loading more: it is a stop. What happened is said in the reply (`mode:`).
//!
//! Site notes: `<profile>/site-notes.json`, owner-only, remembers for each site which step
//! worked last, so the next visit starts there. Advice only: 30 days, then forgotten, and
//! a page that turns out not to need the full load sets the note back.
//!
//! LITE_LEAN=off: agents' tabs load everything. LITE_SITE_NOTES=off: no notes.

use crate::tabs::{setting, site, App};
use gtk4::glib;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webkit6::prelude::*;

/// Fonts, video and sound (pictures are held back by a WebKit setting instead, so that
/// they can be loaded later without loading the page again).
pub const FILTER: &str = r#"[{"trigger":{"url-filter":".*","resource-type":["font","media"]},"action":{"type":"block"}}]"#;

pub fn on() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // Mac: the stand-in (wk.rs) keeps the pictures setting but cannot act on it yet, so a
    // tab there would say lean and load everything. Off as it comes.
    *F.get_or_init(|| setting("LITE_LEAN", cfg!(target_os = "linux")))
}

fn today() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86400).unwrap_or(0)
}

/// site -> (step, why, day number)
pub struct Notes {
    file: Option<PathBuf>,
    sites: BTreeMap<String, (String, String, u64)>,
    /// Sites whose page ran out of memory with tracker blocking on: site -> day number.
    /// An agent's tab opens them with blocking off (30 days). Never changes the block list.
    unblocked: BTreeMap<String, u64>,
}

impl Notes {
    pub fn load(profile: Option<&std::path::Path>) -> Notes {
        let file = profile.map(|p| p.join("site-notes.json")).filter(|_| setting("LITE_SITE_NOTES", true));
        let v: Value = file.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let mut sites = BTreeMap::new();
        for (k, x) in v["sites"].as_object().into_iter().flatten() {
            let s = |n: &str| x[n].as_str().unwrap_or("").chars().take(120).collect::<String>();
            if matches!(s("step").as_str(), "lean" | "full") {
                sites.insert(k.clone(), (s("step"), s("why"), x["day"].as_u64().unwrap_or(0)));
            }
        }
        let unblocked = v["blocking_off"].as_object().into_iter().flatten().filter_map(|(k, d)| Some((k.clone(), d.as_u64()?))).collect();
        Notes { file, sites, unblocked }
    }

    /// Does a note of the last 30 days say this site runs out of memory with trackers blocked?
    pub fn unblocked(&self, site: &str) -> bool {
        self.unblocked.get(site).map(|d| today().saturating_sub(*d) <= 30).unwrap_or(false)
    }

    /// Make that note, or (`on` false: it ran out of memory without blocking too) drop it.
    pub fn set_unblocked(&mut self, site: &str, on: bool) {
        if self.file.is_none() || site.is_empty() {
            return;
        }
        if on {
            self.unblocked.insert(site.to_string(), today());
            while self.unblocked.len() > 500 {
                let Some(k) = self.unblocked.iter().min_by_key(|(_, d)| **d).map(|(k, _)| k.clone()) else { break };
                self.unblocked.remove(&k);
            }
        } else if self.unblocked.remove(site).is_none() {
            return;
        }
        self.save();
    }

    /// Why this site needs the full load, if a note of the last 30 days says so.
    pub fn full(&self, site: &str) -> Option<String> {
        self.sites.get(site).filter(|(s, _, d)| s == "full" && today().saturating_sub(*d) <= 30).map(|(_, w, _)| w.clone())
    }

    pub fn set(&mut self, site: &str, step: &str, why: &str) {
        if self.file.is_none() || site.is_empty() {
            return;
        }
        let new = (step.to_string(), why.to_string(), today());
        if self.sites.get(site) == Some(&new) {
            return;
        }
        self.sites.insert(site.to_string(), new);
        // At most 500 sites: the oldest notes go.
        while self.sites.len() > 500 {
            let Some(k) = self.sites.iter().min_by_key(|(_, v)| v.2).map(|(k, _)| k.clone()) else { break };
            self.sites.remove(&k);
        }
        self.save();
    }

    fn save(&self) {
        let o: serde_json::Map<String, Value> = self.sites.iter().map(|(k, (s, w, d))| (k.clone(), json!({"step": s, "why": w, "day": d}))).collect();
        if let Some(f) = &self.file {
            let _ = crate::modes::write_private(f, &json!({"version": 1, "about": "advice for agents' tabs: which way of loading worked last on each site; safe to delete", "sites": o, "blocking_off": self.unblocked}).to_string());
        }
    }
}

/// What a tab knows about its own way of loading.
#[derive(Clone, Default)]
pub struct Way {
    /// Lean now (false: full).
    pub lean: bool,
    /// Why it is full (fixed words of lite's own, never page text).
    pub why: String,
    /// The command asked for pictures: full until the tab is sent somewhere else.
    pub asked: bool,
    /// This address was found to need the full load: (address, why).
    pub page: Option<(String, String)>,
    /// The page (nav_gen) already looked at by `check`.
    pub checked: Option<u64>,
    /// The page (nav_gen) an agent last acted on: never loaded again by itself.
    pub acted: Option<u64>,
    /// The next reply says how the page was loaded.
    pub tell: bool,
    /// The page is a bot check.
    pub stop: bool,
}

type Then = Box<dyn FnOnce(&App)>;

impl App {
    /// `js`, whose answer is handled with the App in hand (nothing happens if lite is closing).
    fn js_app(&self, v: &webkit6::WebView, body: String, cb: impl FnOnce(&App, Result<Value, String>) + 'static) {
        let me = self.me();
        self.js(v, body, move |r| {
            if let Some(a) = me.upgrade() {
                cb(&a, r)
            }
        });
    }

    /// How tab `id` should load `uri`: (lean, why it is not).
    fn way_for(&self, id: u32, uri: &str) -> (bool, String) {
        let Some((owned, way)) = self.with(id, |t| (t.owner.is_some(), t.way.clone())) else { return (false, String::new()) };
        let web = uri.starts_with("http://") || uri.starts_with("https://");
        if !on() || !owned || !web {
            return (false, String::new());
        }
        if way.asked {
            return (false, "asked for".into());
        }
        if let Some((_, w)) = way.page.filter(|(a, _)| crate::tabs::same_addr(a, uri)) {
            return (false, w);
        }
        match self.site_notes.borrow().full(&site(uri)) {
            Some(w) => (false, format!("this site needed it last time ({w})")),
            None => (true, String::new()),
        }
    }

    /// Set the picture setting of tab `id` for `uri`; says whether the font and media
    /// filter belongs in the tab too. Called by `apply_mode`.
    pub fn apply_way(&self, id: u32, uri: &str) -> bool {
        let (lean, why) = self.way_for(id, uri);
        self.with(id, |t| {
            t.way.lean = lean;
            t.way.why = why;
        });
        if let Some(st) = self.view_of(id).and_then(|v| WebViewExt::settings(&v)) {
            if st.is_auto_load_images() == lean {
                st.set_auto_load_images(!lean);
            }
        }
        lean
    }

    /// A new address was asked for in tab `id`, with or without `--pictures`.
    pub fn way_asked(&self, id: u32, pictures: bool) {
        self.with(id, |t| {
            t.way.asked = pictures;
            t.way.page = None;
            t.way.checked = None;
        });
    }

    /// The `mode:` line for a reply about tab `id` ("" for a person's tab).
    pub fn way_line(&self, id: u32) -> String {
        if !on() || self.owner_of(id).is_none() {
            return String::new();
        }
        self.with(id, |t| {
            if t.way.stop {
                "stopped: this is a bot check. lite cannot pass one and must not try: report it".into()
            } else if t.way.lean {
                "lean".into()
            } else if t.way.why.is_empty() {
                String::new()
            } else {
                format!("full, because {}", t.way.why)
            }
        }).unwrap_or_default()
    }

    /// Does this page still have to be looked at before a page command runs on it?
    pub fn way_unchecked(&self, id: u32) -> bool {
        on() && self.with(id, |t| t.owner.is_some() && t.view.is_some() && t.way.checked != Some(t.nav_gen) && t.uri.starts_with("http")).unwrap_or(false)
    }

    /// Once for each page of an agent's tab, when it has settled: is the lean page enough?
    /// If not, load the rest (and the page again where that is what it takes), then `then`.
    pub fn way_check(&self, id: u32, then: Then) {
        let Some(v) = self.view_of(id) else { return then(self) };
        self.js_app(&v, "return window.__lite && window.__lite.needs && document.readyState !== 'loading' ? window.__lite.needs() : null".into(), move |a, r| {
            let Ok(Value::Object(o)) = r else { return then(a) };
            let uri = a.view_of(id).and_then(|v| v.uri()).map(|u| u.to_string()).unwrap_or_default();
            let s = |k: &str| o.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let (kind, stop) = (s("kind"), o.get("stop").is_some());
            let lean = a.with(id, |t| {
                t.way.checked = Some(t.nav_gen);
                t.way.stop = stop;
                t.way.lean
            }).unwrap_or(false);
            if stop {
                return then(a);
            }
            let why = match kind.as_str() {
                "picture" => "the page is mostly a picture",
                "canvas" => "the page is mostly a canvas or chart",
                "buttons" => "some of its controls are only pictures",
                "empty" => "the lean page was empty",
                "asks" => "the page asks for pictures or scripts",
                _ => "",
            };
            let host = site(&uri);
            if !lean {
                // Loaded in full because of a note, and nothing here calls for it: next time
                // starts lean again. (An empty page cannot be judged once it is full.)
                let old = a.site_notes.borrow().full(&host).unwrap_or_default();
                if !old.is_empty() && why.is_empty() && !old.contains("empty") && !old.contains("asks") {
                    a.site_notes.borrow_mut().set(&host, "lean", "");
                }
                return then(a);
            }
            if why.is_empty() {
                a.site_notes.borrow_mut().set(&host, "lean", "");
                return then(a);
            }
            let again = matches!(kind.as_str(), "canvas" | "empty" | "asks");
            let (me, why) = (host, why.to_string());
            a.way_full(id, &why.clone(), again, Box::new(move |a| {
                a.site_notes.borrow_mut().set(&me, "full", &why);
                then(a)
            }));
        });
    }

    /// Make tab `id` full now. `again`: load the page once more (its scripts drew without
    /// pictures); never when something was typed or done on it, or it answers a form.
    pub fn way_full(&self, id: u32, why: &str, again: bool, then: Then) {
        let Some(v) = self.view_of(id) else { return then(self) };
        let uri = v.uri().map(|u| u.to_string()).unwrap_or_default();
        let fresh = self.with(id, |t| {
            t.way.page = Some((uri.clone(), why.to_string()));
            t.way.tell = true;
            !t.edited && !t.agent_edit && !t.post && t.way.acted != Some(t.nav_gen)
        }).unwrap_or(false);
        self.apply_mode(id, &uri);
        self.note(format!("tab {id}: agent mode: full load ({why})"));
        let t0 = Instant::now();
        if again && fresh {
            let gen = self.with(id, |t| t.nav_gen);
            v.reload();
            return self.way_wait(id, gen, t0, then);
        }
        // Fonts and films were refused, not held back: ask for them again by naming each
        // style sheet and player once more.
        self.js_app(&v, "return window.__lite && window.__lite.refetch ? window.__lite.refetch() : null".into(), move |a, _| a.way_wait(id, None, t0, then));
    }

    /// Wait (10 s at most) for a reload to arrive, if one was asked for, then for the
    /// pictures in view.
    fn way_wait(&self, id: u32, old: Option<u64>, t0: Instant, then: Then) {
        let (me, slow) = (self.me(), t0.elapsed() > Duration::from_secs(10));
        let Some(v) = self.view_of(id) else { return then(self) };
        if slow {
            return then(self);
        }
        let arrived = old.is_none() || (self.with(id, |t| t.nav_gen) != old && !v.is_loading());
        let again = move |then: Then| {
            glib::timeout_add_local_once(Duration::from_millis(60), crate::control::g0("lean.rs wait", move || {
                if let Some(a) = me.upgrade() {
                    a.way_wait(id, old, t0, then)
                }
            }));
        };
        if !arrived {
            return again(then);
        }
        self.js_app(&v, "return window.__lite && window.__lite.picturesDue ? window.__lite.picturesDue() : 0".into(), move |a, r| {
            if r.ok().and_then(|n| n.as_f64()).unwrap_or(0.0) > 0.0 {
                return again(then);
            }
            a.with(id, |t| t.way.checked = Some(t.nav_gen));
            then(a)
        });
    }

    /// `pictures`: every picture of the page with its description and address;
    /// `pictures REF`: fetch that one into the downloads folder.
    pub fn pictures_cmd(&self, id: u32, args: &[String], send: Rc<dyn Fn(Value)>) {
        let Some(v) = self.view_of(id) else { return send(self.gone(id)) };
        let one = args.first().and_then(|a| a.trim_matches(|c| c == '[' || c == ']').parse::<u32>().ok());
        let from = args.iter().position(|a| a == "--from").and_then(|i| args.get(i + 1)).and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).max(1);
        let call = match one {
            Some(n) => format!("return window.__lite.pictureUrl({n})"),
            None if args.is_empty() || args[0] == "--from" => "return window.__lite.pictures()".to_string(),
            None => return send(json!({"ok":false,"error":"usage: pictures [REF] [--from N]","next":"litectl pictures # each picture with its ref"})),
        };
        self.js_app(&v, call, move |a, r| {
            let v = match r {
                Ok(v) if !v.is_null() => v,
                _ => return send(json!({"ok":false,"error":"this page has no agent script"})),
            };
            if one.is_none() {
                let all = v.as_array().cloned().unwrap_or_default();
                let part: Vec<Value> = all.iter().skip(from - 1).take(40).cloned().collect();
                let to = from - 1 + part.len();
                let mut o = json!({"ok":true,"tab":id,"untrusted":true,"count":all.len(),"found":part,"note":"litectl pictures and a ref saves that one to a file"});
                if to < all.len() {
                    o["more"] = format!("{} more: litectl pictures --from {}", all.len() - to, to + 1).into();
                }
                return send(o);
            }
            let Some(u) = v.as_str().filter(|u| u.starts_with("http://") || u.starts_with("https://")) else {
                return send(json!({"ok":false,"error":"that ref is not a picture with a web address","next":"litectl pictures"}));
            };
            // A download asks no filter: never with the sign-in to a block-listed address.
            if a.with(id, |t| t.signed).unwrap_or(false) {
                if let Some(no) = crate::signed::listed_refusal(&[u.to_string()]) {
                    return send(no);
                }
            }
            let before = crate::downloads::count();
            let Some(w) = a.view_of(id) else { return send(a.gone(id)) };
            #[cfg(target_os = "linux")]
            w.download_uri(u);
            #[cfg(not(target_os = "linux"))]
            let _ = (&w, u);
            let t0 = Instant::now();
            glib::timeout_add_local(Duration::from_millis(60), move || {
                let d = crate::downloads::list(before).into_iter().next();
                let st = d.as_ref().and_then(|d| d["state"].as_str()).unwrap_or("").to_string();
                let path = d.as_ref().and_then(|d| d["saved_to"].as_str()).unwrap_or("").to_string();
                if st.starts_with("done") || st.starts_with("finished") {
                    send(json!({"ok":true,"tab":id,"untrusted":true,"saved_to":path}));
                    return glib::ControlFlow::Break;
                }
                if st.contains("fail") || st.contains("cancel") || t0.elapsed() > Duration::from_secs(20) {
                    send(json!({"ok":false,"tab":id,"error":"the picture could not be fetched","next":"litectl shot /tmp/page.png # shows the page in full"}));
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notes_are_kept_and_expire() {
        let d = std::env::temp_dir().join(format!("lite-notes-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let mut n = Notes::load(Some(&d));
        n.set("a.org", "full", "x");
        n.set("b.org", "lean", "");
        let m = Notes::load(Some(&d));
        assert_eq!(m.full("a.org").as_deref(), Some("x"));
        assert_eq!(m.full("b.org"), None);
        let mut m = m;
        m.sites.get_mut("a.org").unwrap().2 = 1;
        assert_eq!(m.full("a.org"), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
