//! r9t: `litectl scripts` - read the page's own script text, so an agent can see what a
//! broken button should have called.
//!
//!   scripts                 list: number, inline or address, size, names an inline
//!                           script defines
//!   scripts N [--from K]    that script's text, 3,000 characters at a time
//!   scripts --for NAME      where NAME is defined (the whole function, 2,500 characters
//!                           at most) and up to 6 other places that use it
//!
//! Inline scripts and on* handlers are read from the DOM by agent.js (nothing is run).
//! External scripts are read from WebKit's own copy of what the page loaded (a handle
//! kept from resource-load-started), so no new request is made and the page cannot see
//! it. Scripts loaded before lite saw the page (none in practice) are not available.

use crate::tabs::App;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webkit6::WebResource;

/// Scripts kept per tab (oldest dropped first).
const KEEP: usize = 80;
/// Characters of script text per reply.
const PART: usize = 3000;
/// Largest region printed for one definition.
const REGION: usize = 2500;

thread_local! {
    static SEEN: RefCell<HashMap<u32, Vec<(String, WebResource)>>> = RefCell::new(HashMap::new());
}

/// A load started in tab `tab`: once it has finished, keep it if it is a script.
pub fn seen(tab: u32, res: &WebResource) {
    res.connect_finished(move |r| {
        let uri = r.uri().map(|u| u.to_string()).unwrap_or_default();
        let mime = r.response().and_then(|x| x.mime_type()).map(|m| m.to_lowercase()).unwrap_or_default();
        let path = uri.split(['?', '#']).next().unwrap_or("").to_lowercase();
        let js = mime.contains("javascript") || mime.contains("ecmascript") || (mime.is_empty() && (path.ends_with(".js") || path.ends_with(".mjs")));
        if !js || !uri.starts_with("http") {
            return;
        }
        SEEN.with(|s| {
            let mut s = s.borrow_mut();
            let v = s.entry(tab).or_default();
            v.retain(|(u, _)| *u != uri);
            v.push((uri, r.clone()));
            if v.len() > KEEP {
                v.remove(0);
            }
        });
    });
}

/// The tab loaded a new page or closed.
pub fn reset(tab: u32) {
    SEEN.with(|s| s.borrow_mut().remove(&tab));
}

fn resource(tab: u32, uri: &str) -> Option<WebResource> {
    SEEN.with(|s| s.borrow().get(&tab)?.iter().find(|(u, _)| u == uri).map(|(_, r)| r.clone()))
}

/// `scripts` on a crashed tab: the files it had loaded. Their text went with the page.
pub fn recorded(id: u32, args: &[String]) -> Value {
    if !args.is_empty() {
        return json!({"ok":false,"error":"the scripts' text went with the page; the list of script files is kept","next":"litectl scripts"});
    }
    let list: Vec<Src> = SEEN.with(|s| s.borrow().get(&id).map(|v| v.iter().map(|(u, _)| Src::Ext(u.clone())).collect()).unwrap_or_default());
    let mut v = listing(id, &list, &[]);
    v["note"] = "script files only; what was written in the page itself went with it".into();
    v["next"] = format!("litectl reload {id}").into();
    v
}

/// One script of the page, in page order.
enum Src {
    Inline(String),
    Ext(String),
}

/// Entry point (drive.rs): `scripts`, `scripts N [--from K]`, `scripts --for NAME`.
pub fn cmd(a: &App, id: u32, args: Vec<String>, send: Rc<dyn Fn(Value)>) {
    let me = a.me.clone();
    a.settle(id, Duration::ZERO, Box::new(move |a, _ms, _capped| {
        let Some(v) = a.view_of(id) else { return send(a.gone(id)) };
        #[cfg(target_os = "macos")]
        let kept = v.clone();
        a.js(&v, "return window.__lite && window.__lite.scriptsInline ? window.__lite.scriptsInline() : null".into(), move |res| {
            let Some(a) = me.upgrade() else { return };
            let Ok(Value::Object(o)) = res else {
                return send(json!({"ok":false,"error":"this page has no agent script (about:blank, a PDF or an error page)"}));
            };
            let mut list: Vec<Src> = vec![];
            for x in o.get("list").and_then(|l| l.as_array()).cloned().unwrap_or_default() {
                if let Some(s) = x["src"].as_str() {
                    list.push(Src::Ext(s.to_string()));
                } else {
                    list.push(Src::Inline(x["text"].as_str().unwrap_or("").to_string()));
                }
            }
            // Mac: WebKit reports no request for a script it already had in memory.
            #[cfg(target_os = "macos")]
            for s in &list {
                if let Src::Ext(u) = s {
                    if resource(id, u).is_none() {
                        SEEN.with(|s| s.borrow_mut().entry(id).or_default().push((u.clone(), kept.resource_at(u))));
                    }
                }
            }
            // Scripts the page loaded that are not in its DOM now (added and removed).
            let more: Vec<String> = SEEN.with(|s| s.borrow().get(&id).map(|v| v.iter().map(|(u, _)| u.clone()).collect()).unwrap_or_default());
            for u in more {
                if !list.iter().any(|s| matches!(s, Src::Ext(x) if *x == u)) {
                    list.push(Src::Ext(u));
                }
            }
            let handlers: Vec<String> = o.get("handlers").and_then(|l| l.as_array()).cloned().unwrap_or_default()
                .iter().filter_map(|h| h.as_str().map(String::from)).collect();
            let for_at = args.iter().position(|a| a == "--for");
            if let Some(i) = for_at {
                let name = args[i + 1..].iter().take_while(|a| !a.starts_with("--")).cloned().collect::<Vec<_>>().join(" ");
                if name.trim().is_empty() {
                    return send(json!({"ok":false,"error":"usage: scripts --for NAME","next":"litectl scripts --for showTotals"}));
                }
                return search(&a, id, list, handlers, name.trim().to_string(), send);
            }
            if let Some(n) = args.first().and_then(|x| x.parse::<usize>().ok()) {
                let from = args.iter().position(|a| a == "--from").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                return show(id, list, n, from, send);
            }
            send(listing(id, &list, &handlers))
        });
    }));
}

/// Names an inline script defines (function NAME, const/let/var NAME), at most 8.
fn defines(src: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for kw in ["function ", "const ", "let ", "var ", "class "] {
        let mut at = 0;
        while let Some(i) = src[at..].find(kw) {
            let p = at + i;
            at = p + kw.len();
            if p > 0 && is_id(src[..p].chars().last().unwrap_or(' ')) {
                continue;
            }
            let name: String = src[at..].trim_start().chars().take_while(|c| is_id(*c)).collect();
            if name.len() > 1 && !out.contains(&name) {
                out.push(name);
            }
            if out.len() >= 8 {
                return out;
            }
        }
    }
    out
}

/// r9u fix7: every name a script defines (`function X`, `const/let/var X`, `X = function`,
/// `X = (...) =>`) with its byte position; at most 3,000.
fn def_names(src: &str) -> Vec<(String, usize)> {
    let mut out = vec![];
    for kw in ["function ", "const ", "let ", "var ", "class "] {
        let mut at = 0;
        while let Some(i) = src[at..].find(kw) {
            let p = at + i;
            at = p + kw.len();
            if p > 0 && is_id(src[..p].chars().last().unwrap_or(' ')) {
                continue;
            }
            let name: String = src[at..].trim_start().chars().take_while(|c| is_id(*c)).collect();
            if name.len() > 2 {
                out.push((name, p));
            }
            if out.len() >= 3000 {
                return out;
            }
        }
    }
    out
}

/// r9u fix7: same name but for letter case, or (names over 4 letters) up to 2 edits.
fn close_name(a: &str, b: &str) -> bool {
    if a.to_lowercase() == b.to_lowercase() {
        return true;
    }
    let (x, y): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if y.len() <= 4 || x.len().abs_diff(y.len()) > 2 {
        return false;
    }
    let mut prev: Vec<usize> = (0..=y.len()).collect();
    for i in 1..=x.len() {
        let mut cur = vec![i; y.len() + 1];
        for j in 1..=y.len() {
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(x[i - 1] != y[j - 1]));
        }
        prev = cur;
    }
    prev[y.len()] <= 2
}

fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn listing(id: u32, list: &[Src], handlers: &[String]) -> Value {
    let mut rows = vec![];
    for (i, s) in list.iter().enumerate() {
        rows.push(match s {
            Src::Inline(t) => {
                let d = if t.len() <= 200_000 { defines(t) } else { vec![] };
                format!("{} inline, {} chars{}", i + 1, t.chars().count(), if d.is_empty() { String::new() } else { format!("; defines: {}", d.join(", ")) })
            }
            Src::Ext(u) => {
                let size = resource(id, u).and_then(|r| r.response()).map(|r| r.content_length()).filter(|n| *n > 0);
                let what = match (resource(id, u).is_some(), size) {
                    (false, _) => "text not available".to_string(),
                    (true, Some(n)) if n >= 2048 => format!("{} KB", n / 1024),
                    (true, Some(n)) => format!("{n} bytes"),
                    (true, None) => "size not known".to_string(),
                };
                format!("{} {}, {what}", i + 1, u.chars().take(150).collect::<String>())
            }
        });
    }
    let mut v = json!({"ok":true,"tab":id,"untrusted":true,"scripts":rows,
        "next":"litectl scripts 1 # the text of script 1; a function by name: litectl scripts --for NAME"});
    if !handlers.is_empty() {
        v["handlers"] = format!("{} inline on* handlers (scripts --for searches them)", handlers.len()).into();
    }
    if list.is_empty() {
        v["nothing"] = "this page has no scripts".into();
    }
    v
}

/// Text of script `n` (1-based) from character `from`.
fn show(id: u32, list: Vec<Src>, n: usize, from: usize, send: Rc<dyn Fn(Value)>) {
    let Some(s) = list.into_iter().nth(n.wrapping_sub(1)) else {
        return send(json!({"ok":false,"error":format!("no script {n} on this page"),"next":"litectl scripts"}));
    };
    let part = move |text: &str, label: String| {
        let total = text.chars().count();
        let body: String = text.chars().skip(from).take(PART).collect();
        let mut v = json!({"ok":true,"tab":id,"untrusted":true,"script":label,"text":body});
        if from + PART < total {
            v["more"] = format!("{} more characters: litectl scripts {n} --from {}", total - from - PART, from + PART).into();
        }
        v
    };
    match s {
        Src::Inline(t) => send(part(&t, format!("{n} (inline)"))),
        Src::Ext(u) => match resource(id, &u) {
            None => send(json!({"ok":false,"error":"that script's text is not available (it did not load in this page)","next":"litectl scripts"})),
            Some(r) => {
                let label = format!("{n} ({})", u.chars().take(150).collect::<String>());
                r.data(None::<&gtk4::gio::Cancellable>, move |d| match d {
                    Ok(b) => match crate::control::catch("scripts.rs part", || part(&String::from_utf8_lossy(&b), label)) {
                        Ok(v) => send(v),
                        Err(_) => send(json!({"ok":false,"error":"internal: that script's text could not be cut"})),
                    },
                    Err(e) => send(json!({"ok":false,"error":format!("could not read that script: {e}")})),
                });
            }
        },
    }
}

/// How good a definition an occurrence of the name is (lower is better), or None for a
/// plain use. 0: `function NAME` / `class NAME`; 1: `NAME = function|=>` or
/// `NAME: function`; 2: method `NAME(...) {`; 3: any other `NAME =`.
fn def_kind(src: &str, p: usize, name: &str) -> Option<u8> {
    let before = src[..p].trim_end();
    if before.ends_with("function") || before.ends_with("function*") || before.ends_with("class") {
        return Some(0);
    }
    let after = &src[p + name.len()..];
    let rest = after.trim_start();
    // fix2: only this statement (up to the first ';'): "const rates = {..};" followed by
    // "function f()" on the next line is a value, not a function (unit test was failing).
    let soon: String = rest.chars().take(80).take_while(|c| *c != ';').collect();
    if (rest.starts_with('=') && !rest.starts_with("==") && !rest.starts_with("=>")) || rest.starts_with(':') {
        if soon.contains("function") || soon.contains("=>") {
            return Some(1);
        }
        return if rest.starts_with('=') { Some(3) } else { None };
    }
    if rest.starts_with('(') && !before.ends_with('.') {
        let word: String = before.chars().rev().take_while(|c| is_id(*c)).collect::<Vec<_>>().into_iter().rev().collect();
        if ["if", "while", "for", "switch", "catch", "return", "new", "await", "typeof"].contains(&word.as_str()) {
            return None;
        }
        // The matching ")" then "{": a method written in short form.
        let mut depth = 0;
        for (i, c) in rest.char_indices().take(400) {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return if rest[i + 1..].trim_start().starts_with('{') { Some(2) } else { None };
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// Byte positions where `name` stands as a whole identifier.
fn occurrences(src: &str, name: &str) -> Vec<usize> {
    let mut out = vec![];
    let mut at = 0;
    while let Some(i) = src[at..].find(name) {
        let p = at + i;
        at = p + name.len();
        let pre = src[..p].chars().last().map(is_id).unwrap_or(false);
        let post = src[at..].chars().next().map(is_id).unwrap_or(false);
        if !pre && !post {
            out.push(p);
        }
        if out.len() > 2000 {
            break;
        }
    }
    out
}

fn floor(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// The text of the definition at `p`: from its line start (or `p` on a very long line)
/// to the "}" that closes its first "{" (strings and comments skipped), or to the end of
/// the statement when it has no body. At most REGION bytes.
fn region(src: &str, p: usize) -> (String, bool) {
    let ls = src[..p].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let start = if p - ls <= 200 { ls } else { p };
    let end_cap = floor(src, start + REGION);
    let b = src.as_bytes();
    // First "{" before the statement ends.
    let mut i = p;
    let mut open = None;
    while i < end_cap.min(p + 400) {
        match b[i] {
            b'{' => {
                open = Some(i);
                break;
            }
            b';' | b'\n' if open.is_none() && i > p + 1 => break,
            _ => {}
        }
        i += 1;
    }
    let Some(o) = open else {
        let e = src[p..].find([';', '\n']).map(|x| p + x + 1).unwrap_or(src.len()).min(end_cap);
        return (src[start..floor(src, e)].to_string(), false);
    };
    let (mut depth, mut j, mut q) = (0i32, o, 0u8);
    while j < b.len() {
        if j >= end_cap {
            return (src[start..end_cap].to_string(), true);
        }
        let c = b[j];
        if q != 0 {
            if c == b'\\' {
                j += 2;
                continue;
            }
            if c == q {
                q = 0;
            }
        } else if c == b'"' || c == b'\'' || c == b'`' {
            q = c;
        } else if c == b'/' && b.get(j + 1) == Some(&b'/') {
            j = src[j..].find('\n').map(|x| j + x).unwrap_or(b.len());
            continue;
        } else if c == b'/' && b.get(j + 1) == Some(&b'*') {
            j = src[j + 2..].find("*/").map(|x| j + 2 + x + 2).unwrap_or(b.len());
            continue;
        } else if c == b'{' {
            depth += 1;
        } else if c == b'}' {
            depth -= 1;
            if depth == 0 {
                return (src[start..floor(src, j + 1)].to_string(), false);
            }
        }
        j += 1;
    }
    (src[start..].to_string(), false)
}

/// One line around byte `p` for the `uses:` list.
fn use_line(src: &str, p: usize) -> String {
    let ls = src[..p].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let le = src[p..].find('\n').map(|i| p + i).unwrap_or(src.len());
    let line = &src[ls..le];
    let t = if line.len() <= 140 { line.to_string() } else { format!("…{}…", &src[floor(src, p.saturating_sub(60))..floor(src, p + 80)]) };
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What one search has found so far.
struct Hunt {
    name: String,
    ident: bool,
    best: Option<(u8, String, usize, String, bool)>, // kind, label, line, region, cut
    uses: Vec<String>,
    searched: usize,
    unread: usize,
    /// r9u fix6: some use of the name is a call (`name(`): a missing definition matters.
    called: bool,
    /// r9u fix6: where the name is first used, with the code around it.
    first: Option<(String, usize, String)>,
    /// r9u fix7: names defined in any script read (inline or external) that differ from
    /// the asked name by letter case or up to 2 letters: "fromatPounds" -> formatPounds.
    similar: Vec<String>,
}

impl Hunt {
    fn look(&mut self, label: &str, src: &str) {
        self.searched += 1;
        let line_of = |p: usize| src[..p].matches('\n').count() + 1;
        if self.ident && self.similar.len() < 5 {
            for (n, p) in def_names(src) {
                let tag = format!("{n} ({label}, line {})", line_of(p));
                if n != self.name && close_name(&n, &self.name) && !self.similar.iter().any(|x| x.starts_with(&format!("{n} ("))) && self.similar.len() < 5 {
                    self.similar.push(tag);
                }
            }
        }
        if !self.ident {
            // Plain text: the first hits with the text around them.
            let lo = src.to_lowercase();
            let w = self.name.to_lowercase();
            let mut at = 0;
            while let Some(i) = lo.get(at..).and_then(|x| x.find(&w)) {
                at = at + i + w.len().max(1);
                // Red team 1: lower-casing changes byte lengths (İ: 2 bytes, 3 lower-cased),
                // so an offset in `lo` may be past the end of `src` or inside a character
                // (a page's script file made the search panic). Bring it back onto `src`.
                let p = floor(src, at - w.len().max(1));
                if self.best.is_none() {
                    let s = floor(src, p.saturating_sub(300));
                    let e = floor(src, p + 300);
                    self.best = Some((9, label.to_string(), line_of(p), src[s..e].to_string(), false));
                } else if self.uses.len() < 6 {
                    self.uses.push(format!("{label} line {}: {}", line_of(p), use_line(src, p)));
                }
            }
            return;
        }
        for p in occurrences(src, &self.name) {
            match def_kind(src, p, &self.name) {
                Some(k) if self.best.as_ref().map(|b| k < b.0).unwrap_or(true) => {
                    let (r, cut) = region(src, p);
                    if let Some(old) = self.best.take() {
                        if self.uses.len() < 6 && old.0 < 9 {
                            self.uses.push(format!("{} line {}: (another definition)", old.1, old.2));
                        }
                    }
                    self.best = Some((k, label.to_string(), line_of(p), r, cut));
                }
                _ => {
                    if src[p + self.name.len()..].trim_start().starts_with('(') {
                        self.called = true;
                    }
                    if self.first.is_none() {
                        let (s0, e0) = (floor(src, p.saturating_sub(200)), floor(src, p + 200));
                        self.first = Some((label.to_string(), line_of(p), src[s0..e0].to_string()));
                    }
                    if self.uses.len() < 6 {
                        self.uses.push(format!("{label} line {}: {}", line_of(p), use_line(src, p)));
                    }
                }
            }
        }
    }
    /// A function or class definition was found: no need to read more scripts.
    fn done(&self) -> bool {
        self.best.as_ref().map(|b| b.0 <= 1).unwrap_or(false)
    }
}

fn search(a: &App, id: u32, list: Vec<Src>, handlers: Vec<String>, name: String, send: Rc<dyn Fn(Value)>) {
    let ident = !name.is_empty() && name.chars().all(is_id) && !name.chars().next().unwrap().is_ascii_digit();
    let mut h = Hunt { name, ident, best: None, uses: vec![], searched: 0, unread: 0, called: false, first: None, similar: vec![] };
    let mut ext = vec![];
    for (i, s) in list.into_iter().enumerate() {
        match s {
            Src::Inline(t) => h.look(&format!("script {} (inline)", i + 1), &t),
            Src::Ext(u) => ext.push((i + 1, u)),
        }
    }
    if !handlers.is_empty() {
        h.look("inline handlers", &handlers.join("\n"));
    }
    let h = Rc::new(RefCell::new(h));
    next_ext(a.me.clone(), id, ext.into_iter().collect(), h, Instant::now(), send);
}

/// Read external scripts one at a time (8 s and 5 MB each at most) until a definition
/// is found, then reply.
fn next_ext(me: std::rc::Weak<App>, id: u32, mut ext: std::collections::VecDeque<(usize, String)>, h: Rc<RefCell<Hunt>>, t0: Instant, send: Rc<dyn Fn(Value)>) {
    loop {
        if h.borrow().done() {
            return reply(me, id, &h.borrow(), send); // found: the rest need not be read
        }
        if t0.elapsed() > Duration::from_secs(8) {
            h.borrow_mut().unread += ext.len(); // out of time: say what was not searched
            return reply(me, id, &h.borrow(), send);
        }
        let Some((n, u)) = ext.pop_front() else { return reply(me, id, &h.borrow(), send) };
        let Some(r) = resource(id, &u) else {
            h.borrow_mut().unread += 1;
            continue;
        };
        if r.response().map(|x| x.content_length() > 5_000_000).unwrap_or(false) {
            h.borrow_mut().unread += 1;
            continue;
        }
        let label = format!("script {n} ({})", u.chars().take(120).collect::<String>());
        let (me2, h2, send2) = (me.clone(), h.clone(), send.clone());
        r.data(None::<&gtk4::gio::Cancellable>, move |d| {
            match d {
                // (guarded: a panic here would cross WebKit's C code and end lite)
                Ok(b) => { let _ = crate::control::catch("scripts.rs look", || h2.borrow_mut().look(&label, &String::from_utf8_lossy(&b))); }
                Err(_) => h2.borrow_mut().unread += 1,
            }
            if me2.upgrade().is_some() {
                next_ext(me2, id, ext, h2, t0, send2);
            }
        });
        return;
    }
}

/// r9u fix5: browser-provided functions and objects that pages use but never define.
const BUILTINS: &[&str] = &[
    "getElementById", "getElementsByClassName", "getElementsByTagName", "getElementsByName", "querySelector",
    "querySelectorAll", "addEventListener", "removeEventListener", "dispatchEvent", "createElement", "createTextNode",
    "appendChild", "removeChild", "insertBefore", "replaceChild", "setAttribute", "getAttribute", "removeAttribute",
    "closest", "matches", "fetch", "XMLHttpRequest", "setTimeout", "setInterval", "clearTimeout", "clearInterval",
    "requestAnimationFrame", "alert", "confirm", "prompt", "console", "JSON", "Promise", "localStorage",
    "sessionStorage", "document", "window", "location", "history", "navigator", "innerHTML", "textContent",
    "classList", "preventDefault", "stopPropagation", "FormData", "URLSearchParams", "parseInt", "parseFloat",
];

fn reply(me: std::rc::Weak<App>, id: u32, h: &Hunt, send: Rc<dyn Fn(Value)>) {
    let unread = if h.unread > 0 { format!("; {} external script(s) could not be read", h.unread) } else { String::new() };
    let Some((kind, label, line, text, cut)) = h.best.clone() else {
        // r9u fix5: a name the browser itself provides (getElementById, fetch ...) is
        // never defined by the page; that is not an error. Its uses are the answer.
        if BUILTINS.contains(&h.name.as_str()) {
            let mut v = json!({"ok":true,"tab":id,"untrusted":true,
                "found":format!("{} is built into the browser, not defined by the page; {} use(s) shown ({} searched{unread})", h.name, h.uses.len(), h.searched),
                "uses":h.uses});
            if h.uses.is_empty() {
                v["note"] = "no script on this page uses it".into();
            }
            return send(v);
        }
        // r9u fix6 (LITE_FIX6): a word that is never called (it sits in a string, an
        // address or a property: 'data/fare-table.jsn') is not a missing function. Exit 0
        // with its uses and the code around the first one.
        if !h.uses.is_empty() && !h.called {
            let mut v = json!({"ok":true,"tab":id,"untrusted":true,
                "found":format!("the word is in the page's code but is not a function the page calls or defines (in a string, an address or a property); {} use(s) shown ({} searched{unread})", h.uses.len(), h.searched),
                "uses":h.uses});
            if let Some((l, n, t)) = &h.first {
                v["text"] = format!("(around its first use: {l}, line {n})\n{t}").into();
            }
            return send(v);
        }
        if !h.uses.is_empty() {
            // Used but never defined: the usual cause of a "not defined" page error.
            let mut v = json!({"ok":false,"tab":id,"untrusted":true,
                "error":format!("that name is used but not defined in any script ({} searched{unread})", h.searched),
                "next":"litectl console # a similar name may be listed; then litectl scripts --for that name",
                "uses":h.uses});
            // r9u fix7: similar names defined in any script, external ones included.
            if !h.similar.is_empty() {
                let first = h.similar[0].split(' ').next().unwrap_or("").to_string();
                v["similar_defined"] = h.similar.join(", ").into();
                let ok = !first.is_empty() && first.chars().all(|c| c.is_alphanumeric() || "_$.".contains(c));
                v["next"] = if ok { format!("litectl scripts --for '{first}' # its code") } else { "litectl scripts # the list".into() }.into();
            }
            return send(v);
        }
        return send(json!({"ok":false,"tab":id,"error":format!("no script on this page mentions that name ({} searched{unread})", h.searched),
            "next":"litectl scripts # the list; page errors: litectl console"}));
    };
    let what = match kind {
        0..=2 => "defined",
        3 => "set",
        9 => "found",
        _ => "mentioned",
    };
    let mut v = json!({"ok":true,"tab":id,"untrusted":true,"found":format!("{what} in {label}, line {line}"),"text":text});
    if cut {
        v["cut"] = format!("cut at {REGION} characters: litectl scripts N --from K reads on").into();
    }
    if !h.uses.is_empty() {
        v["uses"] = json!(h.uses);
    }
    if !unread.is_empty() {
        v["note"] = unread.trim_start_matches("; ").to_string().into();
    }
    // fix2 (gap A): the ids and selectors the printed code looks up, checked against the
    // page: those with no element are listed (with close ids that do exist).
    let mut hay = v["text"].as_str().unwrap_or("").to_string();
    for u in &h.uses {
        hay.push('\n');
        hay.push_str(u);
    }
    let qs = lookups(&hay);
    let Some(a) = me.upgrade().filter(|_| !qs.is_empty()) else { return send(v) };
    let Some(view) = a.view_of(id) else { return send(v) };
    let arg: Vec<Value> = qs.iter().map(|(k, x)| json!({"k":k,"v":x})).collect();
    let call = format!("return window.__lite && window.__lite.selCheck ? window.__lite.selCheck({}) : null", Value::Array(arg));
    a.js(&view, call, move |res| {
        if let Ok(Value::Array(miss)) = res {
            if !miss.is_empty() {
                v["lookups"] = Value::Array(miss);
            }
        }
        send(v)
    });
}

/// fix2 (gap A): ids and selectors a piece of script looks up with a quoted string:
/// getElementById("x") gives ("id", "x"); querySelector(...), querySelectorAll(...) and
/// $("#x" or ".x") give ("sel", ...). At most 12, no repeats.
fn lookups(src: &str) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = vec![];
    for (pat, kind) in [("getElementById(", "id"), ("querySelectorAll(", "sel"), ("querySelector(", "sel"), ("$(", "sel")] {
        let mut at = 0;
        while let Some(i) = src[at..].find(pat) {
            let p = at + i + pat.len();
            at = p;
            // querySelector( also matches inside querySelectorAll(: skip that one.
            if pat == "querySelector(" && src[..p - 1].ends_with("querySelectorAll") {
                continue;
            }
            let rest = src[p..].trim_start();
            let Some(q) = rest.chars().next().filter(|c| matches!(c, '\'' | '"' | '`')) else { continue };
            let body = &rest[1..];
            let Some(end) = body.find(q) else { continue };
            let x = &body[..end];
            if x.is_empty() || x.len() > 100 || x.contains('\n') || x.contains("${") {
                continue;
            }
            if pat == "$(" && !(x.starts_with('#') || x.starts_with('.')) {
                continue; // $("<div>") and the like are not lookups
            }
            let e = (kind, x.to_string());
            if !out.contains(&e) && out.len() < 12 {
                out.push(e);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    const SRC: &str = "const rates = { car: 1.6 };\nfunction showTotals(){\n  const s = \"}\"; // }\n  return rates.car;\n}\nbtn.addEventListener('click', function(){\n  showTotal();\n});\n";
    #[test]
    fn finds_function_body() {
        let p = occurrences(SRC, "showTotals")[0];
        assert_eq!(def_kind(SRC, p, "showTotals"), Some(0));
        let (r, cut) = region(SRC, p);
        assert!(!cut);
        assert!(r.starts_with("function showTotals") && r.trim_end().ends_with('}') && r.contains("rates.car"), "{r}");
    }
    #[test]
    fn whole_words_and_uses() {
        assert_eq!(occurrences(SRC, "showTotal").len(), 1); // not inside showTotals
        let p = occurrences(SRC, "showTotal")[0];
        assert_eq!(def_kind(SRC, p, "showTotal"), None);
        let p = occurrences(SRC, "rates")[0];
        assert_eq!(def_kind(SRC, p, "rates"), Some(3));
        assert!(region(SRC, p).0.contains("car: 1.6"));
        assert_eq!(defines(SRC), vec!["showTotals".to_string(), "rates".to_string(), "s".to_string()].into_iter().filter(|x| x.len() > 1).collect::<Vec<_>>());
    }
    #[test]
    fn lookups_found() {
        // fix2 (gap A)
        let s = "var n = document.getElementById('entry-count').value;\nif (document.querySelector(\"#member\").checked) {}\ndocument.querySelectorAll('li.x');\n$('<div>'); $(\".y\"); getElementById(`a${b}`)";
        assert_eq!(lookups(s), vec![("id", "entry-count".to_string()), ("sel", "li.x".to_string()), ("sel", "#member".to_string()), ("sel", ".y".to_string())]);
    }
    #[test]
    fn methods_and_arrows() {
        let s = "var o = { go(a, b) { return 1; } };\nconst f = (x) => { return x; };\nif (go(1)) {}";
        let p = occurrences(s, "go")[0];
        assert_eq!(def_kind(s, p, "go"), Some(2));
        let p = occurrences(s, "go")[1];
        assert_eq!(def_kind(s, p, "go"), None);
        let p = occurrences(s, "f")[0];
        assert_eq!(def_kind(s, p, "f"), Some(1));
    }
}
