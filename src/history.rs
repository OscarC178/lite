//! prod1 (problem 2): a local history of the pages visited and the words searched for.
//!
//! - Kept only in the profile folder, in `history.json`, readable by the owner only
//!   (mode 0600). Nothing is sent anywhere. With `--ephemeral` it lives in memory only.
//! - Bounded: at most MAX_ENTRIES pages and MAX_ENTRIES searches; anything not visited
//!   for MAX_AGE_DAYS days is dropped, and above the limit the oldest go first.
//! - Recorded: top-level http(s) pages that finished loading without failing, at the
//!   address they ended on (so the in-between addresses of a redirect are never seen),
//!   and the words typed into the address bar when they became a search.
//!   Not recorded: lite's own pages, file:, about:, data: and other non-web addresses,
//!   failed loads, and a page reloaded or woken from sleep in the same tab (that is
//!   the same visit, not a new one).
//! - LITE_HISTORY=off (or LITE_PROD1=off): nothing is read, recorded, suggested or
//!   written, so pages loaded then leave no trace.
//!
//! All of this runs on the GTK main thread, so the store is a thread-local.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gtk4::glib;
use serde_json::{json, Value};

/// Most pages (and, separately, most searches) kept.
pub const MAX_ENTRIES: usize = 5000;
/// Entries not visited for this many days are dropped.
pub const MAX_AGE_DAYS: u64 = 90;

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub url: String,
    pub title: String,
    pub first: u64,
    pub last: u64,
    pub visits: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Search {
    pub words: String,
    pub first: u64,
    pub last: u64,
    pub count: u32,
}

/// One line of the address bar's suggestion list.
#[derive(Clone, Debug, PartialEq)]
pub enum Suggestion {
    Page { url: String, title: String },
    Search { words: String },
}

#[derive(Default)]
struct Store {
    pages: Vec<Page>,
    searches: Vec<Search>,
    /// None: in memory only (`--ephemeral`).
    path: Option<PathBuf>,
    /// A save is already scheduled.
    saving: bool,
}

thread_local! {
    /// None when history is off.
    static H: RefCell<Option<Store>> = const { RefCell::new(None) };
    /// Per tab: the address last recorded, so a reload or a wake is not a new visit.
    static LAST: RefCell<HashMap<u32, String>> = RefCell::new(HashMap::new());
    /// Per tab: the address whose load failed. WebKit then shows its own error page at
    /// that same address, which also "finishes"; that must not be recorded either.
    static FAILED: RefCell<HashMap<u32, String>> = RefCell::new(HashMap::new());
}

static FORCE_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turn history off for this process (used by --incognito windows).
pub fn force_off() {
    FORCE_OFF.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// History is on unless LITE_HISTORY=off, LITE_PROD1=off, or --incognito is set.
pub fn enabled() -> bool {
    !FORCE_OFF.load(std::sync::atomic::Ordering::Relaxed) && crate::tabs::setting("LITE_HISTORY", true)
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Load the history from the profile folder (or start an in-memory one). Called once
/// at start; does nothing when history is off.
pub fn init(profile: Option<&Path>) {
    if !enabled() {
        return;
    }
    let path = profile.map(|p| p.join("history.json"));
    let mut st = Store { path: path.clone(), ..Default::default() };
    if let Some(p) = &path {
        if let Ok(text) = std::fs::read_to_string(p) {
            let v: Value = serde_json::from_str(&text).unwrap_or_default();
            st.pages = v["pages"].as_array().map(|a| a.iter().filter_map(page_from).collect()).unwrap_or_default();
            st.searches = v["searches"].as_array().map(|a| a.iter().filter_map(search_from).collect()).unwrap_or_default();
            // An older file with looser permissions is made owner-only.
            owner_only(p);
        }
    }
    prune(&mut st.pages, &mut st.searches, now());
    H.with(|h| *h.borrow_mut() = Some(st));
}

fn page_from(v: &Value) -> Option<Page> {
    Some(Page {
        url: v["url"].as_str()?.to_string(),
        title: v["title"].as_str().unwrap_or("").to_string(),
        first: v["first"].as_u64().unwrap_or(0),
        last: v["last"].as_u64()?,
        visits: v["visits"].as_u64().unwrap_or(1) as u32,
    })
}

fn search_from(v: &Value) -> Option<Search> {
    Some(Search {
        words: v["words"].as_str()?.to_string(),
        first: v["first"].as_u64().unwrap_or(0),
        last: v["last"].as_u64()?,
        count: v["count"].as_u64().unwrap_or(1) as u32,
    })
}

fn owner_only(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
}

/// Drop entries older than MAX_AGE_DAYS, then keep the MAX_ENTRIES most recent of each.
pub fn prune(pages: &mut Vec<Page>, searches: &mut Vec<Search>, now: u64) {
    let cut = now.saturating_sub(MAX_AGE_DAYS * 86_400);
    pages.retain(|p| p.last >= cut);
    searches.retain(|s| s.last >= cut);
    if pages.len() > MAX_ENTRIES {
        pages.sort_by(|a, b| b.last.cmp(&a.last));
        pages.truncate(MAX_ENTRIES);
    }
    if searches.len() > MAX_ENTRIES {
        searches.sort_by(|a, b| b.last.cmp(&a.last));
        searches.truncate(MAX_ENTRIES);
    }
}

/// Is this an address that may go into the history? Only web pages (http/https).
pub fn recordable(url: &str) -> bool {
    if crate::localmedia::is_media_url(url) {
        return false;
    }
    let l = url.to_ascii_lowercase();
    (l.starts_with("http://") || l.starts_with("https://")) && url.len() < 8192
}

/// A load of `url` started in tab `id`: forget an earlier failure of another address
/// (the error page for the failed address starts a load of that same address).
pub fn tab_started(id: u32, url: &str) {
    FAILED.with(|f| {
        let mut f = f.borrow_mut();
        if f.get(&id).map(|u| u != url).unwrap_or(false) {
            f.remove(&id);
        }
    });
}

/// The load of `url` in tab `id` failed: it is not recorded.
pub fn tab_failed(id: u32, url: &str) {
    FAILED.with(|f| f.borrow_mut().insert(id, url.to_string()));
}

/// Tab `id` was closed.
pub fn tab_closed(id: u32) {
    LAST.with(|l| l.borrow_mut().remove(&id));
    FAILED.with(|f| f.borrow_mut().remove(&id));
}

/// prod5 (fault 6): as `tab_finished`, but `visit` says whether this load is a visit
/// (a load lite did not make itself to wake a tab), so a page loaded twice counts 2.
pub fn tab_finished2(id: u32, url: &str, title: &str, visit_it: bool) {
    if !enabled() || !recordable(url) || FAILED.with(|f| f.borrow().get(&id).map(|u| u == url).unwrap_or(false)) {
        return;
    }
    let same = LAST.with(|l| l.borrow().get(&id).map(|u| u == url).unwrap_or(false));
    LAST.with(|l| l.borrow_mut().insert(id, url.to_string()));
    if same && !visit_it {
        set_title(url, title);
    } else {
        visit(url, title, now());
    }
}

/// The shown page's title changed: keep the newest non-empty title for its address.
pub fn title_changed(id: u32, url: &str, title: &str) {
    let ours = LAST.with(|l| l.borrow().get(&id).map(|u| u == url).unwrap_or(false));
    if ours {
        set_title(url, title);
    }
}

fn set_title(url: &str, title: &str) {
    if title.trim().is_empty() {
        return;
    }
    let changed = with_store(|st| {
        if let Some(p) = st.pages.iter_mut().find(|p| p.url == url) {
            if p.title != title {
                p.title = title.to_string();
                return true;
            }
        }
        false
    })
    .unwrap_or(false);
    if changed {
        save_soon();
    }
}

/// Record one visit to `url` at time `at`.
pub fn visit(url: &str, title: &str, at: u64) {
    let done = with_store(|st| {
        match st.pages.iter_mut().find(|p| p.url == url) {
            Some(p) => {
                p.visits = p.visits.saturating_add(1);
                p.last = at;
                if !title.trim().is_empty() {
                    p.title = title.to_string();
                }
            }
            None => st.pages.push(Page { url: url.into(), title: title.into(), first: at, last: at, visits: 1 }),
        }
        let (mut p, mut s) = (std::mem::take(&mut st.pages), std::mem::take(&mut st.searches));
        prune(&mut p, &mut s, at);
        st.pages = p;
        st.searches = s;
    });
    if done.is_some() {
        save_soon();
    }
}

/// Record words typed into the address bar that became a search.
pub fn search(words: &str) {
    search_at(words, now())
}

pub fn search_at(words: &str, at: u64) {
    let w = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if w.is_empty() || w.len() > 1000 {
        return;
    }
    let done = with_store(|st| {
        match st.searches.iter_mut().find(|s| s.words.eq_ignore_ascii_case(&w)) {
            Some(s) => {
                s.count = s.count.saturating_add(1);
                s.last = at;
            }
            None => st.searches.push(Search { words: w.clone(), first: at, last: at, count: 1 }),
        }
        let (mut p, mut s) = (std::mem::take(&mut st.pages), std::mem::take(&mut st.searches));
        prune(&mut p, &mut s, at);
        st.pages = p;
        st.searches = s;
    });
    if done.is_some() {
        save_soon();
    }
}

fn with_store<R>(f: impl FnOnce(&mut Store) -> R) -> Option<R> {
    H.with(|h| h.borrow_mut().as_mut().map(f))
}

/// Write the file 2 s after the first change (several changes, one write).
fn save_soon() {
    let first = with_store(|st| !std::mem::replace(&mut st.saving, true)).unwrap_or(false);
    if first {
        glib::timeout_add_local_once(Duration::from_secs(2), save_now);
    }
}

/// Write the file now (also called when lite quits).
pub fn save_now() {
    let job = with_store(|st| {
        st.saving = false;
        st.path.clone().map(|p| (p, to_json(st)))
    })
    .flatten();
    if let Some((p, v)) = job {
        let _ = write_owner_only(&p, &v.to_string());
    }
}

fn to_json(st: &Store) -> Value {
    json!({
        "version": 1,
        "note": "lite's local history (prod1). Owner-only file; never sent anywhere.",
        "pages": st.pages.iter().map(|p| json!({"url":p.url,"title":p.title,"first":p.first,"last":p.last,"visits":p.visits})).collect::<Vec<_>>(),
        "searches": st.searches.iter().map(|s| json!({"words":s.words,"first":s.first,"last":s.last,"count":s.count})).collect::<Vec<_>>(),
    })
}

/// Write `text` to `p` through a temporary file made with mode 0600, then rename it.
fn write_owner_only(p: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = p.with_file_name(".history.json.tmp");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    owner_only(&tmp);
    std::fs::rename(&tmp, p)?;
    owner_only(p);
    Ok(())
}

/// Forget everything (pages and searches) and write the empty file at once.
pub fn clear() -> bool {
    let done = with_store(|st| {
        st.pages.clear();
        st.searches.clear();
    });
    LAST.with(|l| l.borrow_mut().clear());
    save_now();
    done.is_some()
}

/// Forget one page (by address) or one search (by its words). Returns how many went.
pub fn remove(what: &str) -> usize {
    let n = with_store(|st| {
        let before = st.pages.len() + st.searches.len();
        st.pages.retain(|p| p.url != what);
        st.searches.retain(|s| !s.words.eq_ignore_ascii_case(what));
        before - st.pages.len() - st.searches.len()
    })
    .unwrap_or(0);
    if n > 0 {
        LAST.with(|l| l.borrow_mut().retain(|_, u| u != what));
        save_now();
    }
    n
}

/// Pages, newest first, optionally only those whose address or title holds every word
/// of `find` (any case).
pub fn pages(n: usize, find: &str) -> Vec<Page> {
    let words = lower_words(find);
    let mut v: Vec<Page> = with_store(|st| st.pages.iter().filter(|p| all_in(&words, &[&p.url, &p.title])).cloned().collect()).unwrap_or_default();
    v.sort_by(|a, b| b.last.cmp(&a.last));
    v.truncate(n);
    v
}

/// Searches, newest first, filtered the same way.
pub fn searches(n: usize, find: &str) -> Vec<Search> {
    let words = lower_words(find);
    let mut v: Vec<Search> = with_store(|st| st.searches.iter().filter(|s| all_in(&words, &[&s.words])).cloned().collect()).unwrap_or_default();
    v.sort_by(|a, b| b.last.cmp(&a.last));
    v.truncate(n);
    v
}

fn lower_words(s: &str) -> Vec<String> {
    s.split_whitespace().map(|w| w.to_lowercase()).collect()
}

fn all_in(words: &[String], hay: &[&str]) -> bool {
    let h: Vec<String> = hay.iter().map(|x| x.to_lowercase()).collect();
    words.iter().all(|w| h.iter().any(|x| x.contains(w.as_str())))
}

/// Address-bar suggestions for `typed`: at most `n`, best first (see `rank`).
pub fn suggest(typed: &str, n: usize) -> Vec<Suggestion> {
    if !enabled() || typed.trim().is_empty() {
        return vec![];
    }
    with_store(|st| rank(&st.pages, &st.searches, typed, now(), n)).unwrap_or_default()
}

/// How much a past use counts, by age: recent use counts more (days: 1, 4, 14, 31, 90).
pub fn age_weight(age_secs: u64) -> f64 {
    let d = age_secs / 86_400;
    match d {
        0 => 100.0,
        1..=3 => 80.0,
        4..=13 => 60.0,
        14..=30 => 40.0,
        _ => 20.0,
    }
}

/// The ranking used for suggestions (pure, so it can be unit-tested).
///
/// An entry matches when every typed word appears in its address, title or search words
/// (any case). Its score is uses x age weight ("most used and most recent first"), times
/// 2 when the typed text starts the site name or the search words (what a person usually
/// types). Ties go to the more recent. Pages and searches share one list; the same words
/// never appear twice.
pub fn rank(pages: &[Page], searches: &[Search], typed: &str, now: u64, n: usize) -> Vec<Suggestion> {
    let words = lower_words(typed);
    if words.is_empty() {
        return vec![];
    }
    let t = typed.trim().to_lowercase();
    let mut scored: Vec<(f64, u64, Suggestion)> = Vec::new();
    for p in pages {
        if !all_in(&words, &[&p.url, &p.title]) {
            continue;
        }
        let host = strip_host(&p.url);
        let bonus = if host.starts_with(&t) { 2.0 } else { 1.0 };
        let s = p.visits.max(1) as f64 * age_weight(now.saturating_sub(p.last)) * bonus;
        scored.push((s, p.last, Suggestion::Page { url: p.url.clone(), title: p.title.clone() }));
    }
    for q in searches {
        if !all_in(&words, &[&q.words]) {
            continue;
        }
        let bonus = if q.words.to_lowercase().starts_with(&t) { 2.0 } else { 1.0 };
        let s = q.count.max(1) as f64 * age_weight(now.saturating_sub(q.last)) * bonus;
        scored.push((s, q.last, Suggestion::Search { words: q.words.clone() }));
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(b.1.cmp(&a.1)));
    scored.into_iter().take(n).map(|x| x.2).collect()
}

/// "https://www.bbc.co.uk/news" -> "bbc.co.uk/news" (for the starts-with bonus).
fn strip_host(url: &str) -> String {
    let l = url.to_lowercase();
    let l = l.split_once("://").map(|x| x.1.to_string()).unwrap_or(l);
    l.strip_prefix("www.").map(|s| s.to_string()).unwrap_or(l)
}

/// The `history` control command: `history [N] [--find WORDS] [--clear] [--remove X]`.
pub fn command(args: &[String]) -> Value {
    if !enabled() {
        return json!({"ok":false,"error":"history is off (LITE_HISTORY=off or LITE_PROD1=off)"});
    }
    if crate::tabs::prod4("LITE_PROD4_HISTORY") {
        return command4(args);
    }
    let mut n = 20usize;
    let mut find = String::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--clear" => {
                clear();
                return json!({"ok":true,"did":"history cleared (pages and searches)"});
            }
            "--remove" => {
                let what = args[i + 1..].join(" ");
                let gone = remove(&what);
                return json!({"ok": gone > 0, "did": format!("removed {gone}"), "count": gone});
            }
            "--find" => {
                find = args[i + 1..].iter().take_while(|a| !a.starts_with("--")).cloned().collect::<Vec<_>>().join(" ");
                i += find.split_whitespace().count();
            }
            a => {
                if let Ok(k) = a.parse::<usize>() {
                    n = k.clamp(1, MAX_ENTRIES);
                }
            }
        }
        i += 1;
    }
    let ps = pages(n, &find);
    let ss = searches(n, &find);
    let (np, ns) = (ps.len(), ss.len());
    // Pages and searches together, newest first, as one line each.
    let mut all: Vec<(u64, String)> = ps
        .iter()
        .map(|p| (p.last, format!("{} | {}x | {} | {}", when(p.last), p.visits, p.title.replace('\n', " ").trim(), p.url)))
        .collect();
    all.extend(ss.iter().map(|s| (s.last, format!("{} | {}x | search | {}", when(s.last), s.count, s.words))));
    all.sort_by(|a, b| b.0.cmp(&a.0));
    all.truncate(n);
    // Replies are capped at 4,000 characters (control.rs): give whole lines that fit.
    let mut lines: Vec<String> = Vec::new();
    let mut used = 0;
    for (_, l) in &all {
        let c = l.chars().count() + 8;
        if used + c > 3000 {
            break;
        }
        used += c;
        lines.push(l.clone());
    }
    let mut v = json!({"ok":true,"total": all.len(),"matches": format!("{np} pages, {ns} searches"),"count": lines.len(),
        "untrusted": true, "lines": lines,
        "note":"newest first: time | visits | title | address (titles and addresses come from the pages)"});
    if lines.len() < all.len() {
        v["more"] = format!("{} more not shown; narrow it with --find WORDS", all.len() - lines.len()).into();
    }
    v
}

/// prod4 (fault 5Q): the words of a search-engine results address for the common
/// engines (DuckDuckGo, Google, Bing, Brave, Ecosia, Kagi, Perplexity, Startpage, Yahoo,
/// Wikipedia's search: every engine Home can be set to, prefs.rs), else None. Used for addresses an agent opens (`open`, `look`, `steps`).
pub fn search_words_of(url: &str) -> Option<String> {
    let u = glib::Uri::parse(url, glib::UriFlags::ENCODED_QUERY).ok()?;
    let host = u.host()?.to_lowercase();
    let host = host.trim_start_matches("www.").trim_start_matches("html.").trim_start_matches("lite.");
    let path = u.path().to_string();
    let key = if host == "duckduckgo.com" {
        "q"
    } else if (host.starts_with("google.") || host == "bing.com" || host == "search.brave.com" || host == "ecosia.org" || host == "kagi.com" || host == "perplexity.ai") && path.starts_with("/search") {
        "q"
    } else if host.ends_with("startpage.com") {
        "query"
    } else if host.ends_with("search.yahoo.com") {
        "p"
    } else if host.ends_with("wikipedia.org") && (path.contains("Special:Search") || path.ends_with("/index.php")) {
        "search"
    } else {
        return None;
    };
    let q = u.query()?.to_string();
    for part in q.split('&') {
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        if k == key {
            let v = v.replace('+', " ");
            let w = glib::Uri::unescape_string(&v, None::<&str>).map(|x| x.to_string()).unwrap_or(v);
            let w = w.split_whitespace().collect::<Vec<_>>().join(" ");
            return if w.is_empty() { None } else { Some(w) };
        }
    }
    None
}

/// prod4 (faults 5O, 5P): `history [N] [--from K] [--find WORDS] [--remove X] [--clear]`.
/// Counts are true (`total:` every page and search matching, `matches:` split), the reply
/// gives N lines (default 20) from line K (default 1) that fit in it, and `more:` names
/// the next `--from` whenever lines are left. `--remove` takes an exact address or
/// search, or words that match exactly one entry; else it lists the matches and refuses.
fn command4(args: &[String]) -> Value {
    let mut n = 20usize;
    let mut from = 1usize;
    let mut find = String::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--clear" => {
                clear();
                return json!({"ok":true,"did":"history cleared (pages and searches)"});
            }
            "--remove" => return remove_cmd(&args[i + 1..].join(" ")),
            "--from" => {
                from = args.get(i + 1).and_then(|a| a.parse().ok()).unwrap_or(1).max(1);
                i += 1;
            }
            "--find" => {
                find = args[i + 1..].iter().take_while(|a| !a.starts_with("--")).cloned().collect::<Vec<_>>().join(" ");
                i += find.split_whitespace().count();
            }
            a => {
                if let Ok(k) = a.parse::<usize>() {
                    n = k.clamp(1, MAX_ENTRIES);
                }
            }
        }
        i += 1;
    }
    let ps = pages(usize::MAX, &find);
    let ss = searches(usize::MAX, &find);
    let (np, ns) = (ps.len(), ss.len());
    let mut all: Vec<(u64, String)> = ps
        .iter()
        .map(|p| (p.last, format!("{} | {}x | {} | {}", when(p.last), p.visits, p.title.replace('\n', " ").trim(), p.url)))
        .collect();
    all.extend(ss.iter().map(|s| (s.last, format!("{} | {}x | search | {}", when(s.last), s.count, s.words))));
    all.sort_by(|a, b| b.0.cmp(&a.0));
    let total = all.len();
    let mut lines: Vec<String> = Vec::new();
    let mut used = 0;
    for (_, l) in all.iter().skip(from - 1).take(n) {
        let c = l.chars().count() + 8;
        if used + c > 3000 && !lines.is_empty() {
            break;
        }
        used += c;
        lines.push(l.clone());
    }
    let shown_to = from - 1 + lines.len();
    let mut v = json!({"ok":true,"total": total,"matches": format!("{np} pages, {ns} searches"),"count": lines.len(),
        "shown": format!("lines {}-{} of {total}", if lines.is_empty() { 0 } else { from }, shown_to),
        "untrusted": true, "lines": lines,
        "note":"newest first: time | visits | title | address (titles and addresses come from the pages)"});
    if shown_to < total {
        let left = total - shown_to;
        v["more"] = format!("{left} more: litectl history {n} --from {}{}", shown_to + 1,
            if find.is_empty() { String::new() } else { format!(" --find {find}") }).into();
    }
    v
}

/// prod4 (fault 5P): remove by exact address or search words, or by words matching one
/// entry (address, title or search). The reply's first line agrees with its exit code.
fn remove_cmd(what: &str) -> Value {
    let what = what.trim();
    if what.is_empty() {
        return json!({"ok":false,"error":"history --remove needs an address, a search, or words that match one entry","next":"litectl history # then --remove with an address from it, exactly"});
    }
    let n = remove(what);
    if n > 0 {
        return json!({"ok":true,"did":format!("removed {n} entr{} for {what}", if n == 1 { "y" } else { "ies" })});
    }
    let ps = pages(usize::MAX, what);
    let ss = searches(usize::MAX, what);
    match (ps.len(), ss.len()) {
        (1, 0) => {
            let u = ps[0].url.clone();
            let k = remove(&u);
            json!({"ok":true,"did":format!("removed the one page matching \"{what}\" ({k})"),"untrusted":true,"removed":u})
        }
        (0, 1) => {
            let w = ss[0].words.clone();
            let k = remove(&w);
            json!({"ok":true,"did":format!("removed the one search matching \"{what}\" ({k})"),"untrusted":true,"removed":w})
        }
        (0, 0) => json!({"ok":false,"error":format!("no history entry matches \"{what}\"; nothing was removed"),"next":"litectl history # then --remove with an address from it, exactly"}),
        (a, b) => {
            let mut lines: Vec<String> = ps.iter().take(10).map(|p| p.url.clone()).collect();
            lines.extend(ss.iter().take(10).map(|s| format!("search: {}", s.words)));
            json!({"ok":false,"error":format!("{} entries match \"{what}\" ({a} pages, {b} searches); nothing was removed", a + b),
                "next":"litectl history # then --remove with one of those below, exactly","untrusted":true,"lines":lines})
        }
    }
}

/// Seconds since 1970 as "YYYY-MM-DD HH:MM" in local time (GLib does the calendar).
pub fn when(t: u64) -> String {
    glib::DateTime::from_unix_local(t as i64)
        .ok()
        .and_then(|d| d.format("%F %R").ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400;
    const NOW: u64 = 1_800_000_000;

    fn page(url: &str, title: &str, visits: u32, days_ago: u64) -> Page {
        Page { url: url.into(), title: title.into(), first: NOW - days_ago * DAY, last: NOW - days_ago * DAY, visits }
    }

    fn urls(v: &[Suggestion]) -> Vec<String> {
        v.iter()
            .map(|s| match s {
                Suggestion::Page { url, .. } => url.clone(),
                Suggestion::Search { words } => format!("search:{words}"),
            })
            .collect()
    }

    #[test]
    fn more_visits_rank_first() {
        let p = vec![page("https://a.example/news", "News A", 2, 0), page("https://b.example/news", "News B", 9, 0)];
        assert_eq!(urls(&rank(&p, &[], "news", NOW, 5)), vec!["https://b.example/news", "https://a.example/news"]);
    }

    #[test]
    fn same_visits_more_recent_first() {
        let p = vec![page("https://old.example/x", "kettle old", 3, 20), page("https://new.example/x", "kettle new", 3, 0)];
        assert_eq!(urls(&rank(&p, &[], "kettle", NOW, 5)), vec!["https://new.example/x", "https://old.example/x"]);
    }

    #[test]
    fn recent_light_use_can_beat_old_heavy_use() {
        // 10 visits two months ago (10 x 20 = 200) against 3 today (3 x 100 = 300).
        let p = vec![page("https://heavy.example/", "tea", 10, 60), page("https://light.example/", "tea", 3, 0)];
        assert_eq!(urls(&rank(&p, &[], "tea", NOW, 5))[0], "https://light.example/");
    }

    #[test]
    fn search_words_from_engine_addresses() {
        // prod4 (fault 5Q).
        assert_eq!(search_words_of("https://duckduckgo.com/html/?q=weather+leeds%20tomorrow").as_deref(), Some("weather leeds tomorrow"));
        assert_eq!(search_words_of("https://www.google.com/search?q=rust&hl=en").as_deref(), Some("rust"));
        assert_eq!(search_words_of("https://www.bing.com/search?q=premier+league+table").as_deref(), Some("premier league table"));
        assert_eq!(search_words_of("https://en.wikipedia.org/w/index.php?search=London+bridge&title=Special:Search").as_deref(), Some("London bridge"));
        // The two other engines Home can be set to (prefs.rs).
        assert_eq!(search_words_of("https://kagi.com/search?q=quiet+keyboards").as_deref(), Some("quiet keyboards"));
        assert_eq!(search_words_of("https://www.perplexity.ai/search?q=low%20memory%20browser").as_deref(), Some("low memory browser"));
        assert_eq!(search_words_of("https://kagi.com/settings?q=x"), None);
        assert_eq!(search_words_of("https://www.bbc.co.uk/news?q=x"), None);
        assert_eq!(search_words_of("https://duckduckgo.com/"), None);
    }

    #[test]
    fn site_name_start_doubles() {
        // Typing "bbc" should put bbc.co.uk above a page that only mentions BBC.
        let p = vec![page("https://www.bbc.co.uk/news", "BBC News", 1, 0), page("https://other.example/about-bbc", "about BBC", 1, 0)];
        assert_eq!(urls(&rank(&p, &[], "bbc", NOW, 5))[0], "https://www.bbc.co.uk/news");
    }

    #[test]
    fn every_word_must_match_any_case() {
        let p = vec![page("https://shop.example/kettle", "Steel Kettle", 1, 0), page("https://shop.example/toaster", "Toaster", 1, 0)];
        assert_eq!(urls(&rank(&p, &[], "STEEL kettle", NOW, 5)), vec!["https://shop.example/kettle"]);
        assert!(rank(&p, &[], "   ", NOW, 5).is_empty());
    }

    #[test]
    fn searches_mix_with_pages() {
        let p = vec![page("https://x.example/", "weather", 1, 0)];
        let s = vec![Search { words: "weather london".into(), first: NOW, last: NOW, count: 4 }];
        assert_eq!(urls(&rank(&p, &s, "weather", NOW, 5)), vec!["search:weather london", "https://x.example/"]);
    }

    #[test]
    fn limit_is_kept() {
        let p: Vec<Page> = (0..30).map(|i| page(&format!("https://e{i}.example/"), "same", 1, 0)).collect();
        assert_eq!(rank(&p, &[], "same", NOW, 8).len(), 8);
    }

    #[test]
    fn prune_drops_old_and_keeps_newest() {
        let mut p: Vec<Page> = (0..(MAX_ENTRIES as u64 + 10)).map(|i| Page { url: format!("https://e{i}/"), title: String::new(), first: NOW - i, last: NOW - i, visits: 1 }).collect();
        p.push(page("https://ancient.example/", "", 50, MAX_AGE_DAYS + 1));
        let mut s = vec![Search { words: "old".into(), first: 0, last: NOW - (MAX_AGE_DAYS + 1) * DAY, count: 1 }];
        prune(&mut p, &mut s, NOW);
        assert_eq!(p.len(), MAX_ENTRIES);
        assert!(p.iter().all(|x| x.url != "https://ancient.example/"));
        // The newest are the ones kept.
        assert!(p.iter().any(|x| x.url == "https://e0/"));
        assert!(!p.iter().any(|x| x.url == format!("https://e{}/", MAX_ENTRIES + 5)));
        assert!(s.is_empty());
    }

    #[test]
    fn only_web_addresses_are_recordable() {
        assert!(recordable("https://example.com/"));
        assert!(recordable("http://127.0.0.1:8000/x"));
        assert!(!recordable("about:blank"));
        assert!(!recordable("file:///run/user/1000/lite/home.html"));
        assert!(!recordable("data:text/html,hi"));
        assert!(!recordable("webkit://gpu"));
    }

    #[test]
    fn age_weights_fall_with_age() {
        assert!(age_weight(0) > age_weight(2 * DAY));
        assert!(age_weight(2 * DAY) > age_weight(10 * DAY));
        assert!(age_weight(10 * DAY) > age_weight(20 * DAY));
        assert!(age_weight(20 * DAY) > age_weight(60 * DAY));
    }

    #[test]
    fn search_words_preserve_encoded_plus_and_ampersand() {
        assert_eq!(search_words_of("https://kagi.com/search?q=C%2B%2B+%26+Rust").as_deref(), Some("C++ & Rust"));
        assert_eq!(search_words_of("https://www.perplexity.ai/search?q=a%26b").as_deref(), Some("a&b"));
    }
}
