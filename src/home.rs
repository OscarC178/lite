//! New-tab home page (`src/home.html`, one self-contained file with a strict
//! content security policy and zero network use).
//!
//! Enabled by default for human non-agent, non-incognito windows (`LITE_HOME=off` disables it).
//! Agent sessions and Incognito windows stay on `about:blank`.

use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use webkit6::prelude::*;

const HTML: &str = include_str!("home.html");

pub fn enabled() -> bool {
    static E: OnceLock<bool> = OnceLock::new();
    *E.get_or_init(|| {
        if crate::signed::agent_only() || crate::ui::is_incognito() {
            return false;
        }
        // Keep agent CLI runs (which set LITE_SESSION) on about:blank unless explicitly asked on.
        if std::env::var_os("LITE_SESSION").is_some() {
            return crate::tabs::setting("LITE_HOME", false);
        }
        crate::tabs::setting("LITE_HOME", true)
    })
}

/// The home page's address, writing the file the first time. None if it cannot be
/// written (new tabs then use about:blank).
pub fn url() -> Option<&'static str> {
    static U: OnceLock<Option<String>> = OnceLock::new();
    U.get_or_init(|| {
        let p: PathBuf = crate::control::socket_dir().join("home.html");
        std::fs::create_dir_all(p.parent()?).ok()?;
        std::fs::write(&p, HTML).ok()?;
        Some(format!("file://{}", p.display()))
    })
    .as_deref()
}

/// What a new tab opens.
pub fn new_tab_url() -> String {
    if crate::prefs::new_tab_page() == "blank" {
        return "about:blank".into();
    }
    match (enabled(), url()) {
        (true, Some(u)) => u.to_string(),
        _ => "about:blank".into(),
    }
}

/// True when `u` points at this window's home page.
pub fn is_home_url(u: &str) -> bool {
    if let Some(h) = url() {
        return u.starts_with(h);
    }
    u.starts_with("file:") && u.ends_with("/home.html")
}

fn split_presets_json() -> Vec<serde_json::Value> {
    crate::bookmarks::split_presets()
        .into_iter()
        .map(|p| json!({ "id": p.id, "name": p.name, "left": p.left, "right": p.right, "builtin": p.builtin }))
        .collect()
}

fn searches_json() -> Vec<String> {
    crate::history::searches(40, "")
        .into_iter()
        .map(|s| s.words)
        .collect()
}

fn history_json() -> Vec<serde_json::Value> {
    crate::history::pages(200, "")
        .into_iter()
        .map(|p| json!({"title": if p.title.is_empty() { p.url.clone() } else { p.title }, "url": p.url, "visits": p.visits}))
        .collect()
}

/// The user script that hands initial data to the page.
pub fn data_script() -> String {
    let bm: Vec<serde_json::Value> = crate::bookmarks::list()
        .into_iter()
        .map(|b| json!({"title": b.title, "url": b.url}))
        .collect();
    let hist = history_json();
    let total_hist = crate::history::pages(5000, "").len();
    let split = crate::bookmarks::split_preset();
    let prefs = crate::prefs::get();
    let payload = json!({
        "bookmarks": bm,
        "history": hist,
        "historyCount": total_hist,
        "searches": searches_json(),
        "split": split,
        "splitPresets": split_presets_json(),
        "home": std::env::var("HOME").unwrap_or_default(),
        "stats": crate::stats::snapshot().to_json(),
        "searchEngine": prefs.search_engine,
        "searchEngineLabel": crate::prefs::search_engine_label(&prefs.search_engine),
        "searchUrlTemplate": crate::prefs::search_url_template(&prefs.search_engine),
        "focusMainSearch": prefs.new_tab_focus == "search",
    });
    format!("window.__LITE_HOME__ = {payload};")
}

/// Script that updates the live memory figure, tab counts, bookmarks, stats, and prefs on a shown home page.
pub fn memory_js(mb: u64, tabs: usize, awake: usize) -> String {
    let at = glib_time();
    let bm: Vec<serde_json::Value> = crate::bookmarks::list()
        .into_iter()
        .map(|b| json!({"title": b.title, "url": b.url}))
        .collect();
    let prefs = crate::prefs::get();
    let payload = json!({
        "mb": mb,
        "tabs": tabs,
        "awake": awake,
        "at": at,
        "bookmarks": bm,
        "history": history_json(),
        "historyCount": crate::history::pages(5000, "").len(),
        "searches": searches_json(),
        "splitPresets": split_presets_json(),
        "stats": crate::stats::snapshot().to_json(),
        "searchEngine": prefs.search_engine,
        "searchEngineLabel": crate::prefs::search_engine_label(&prefs.search_engine),
        "searchUrlTemplate": crate::prefs::search_url_template(&prefs.search_engine),
        "focusMainSearch": prefs.new_tab_focus == "search",
    });
    format!("window.liteHome && window.liteHome.update({payload});")
}

/// Parse DuckDuckGo's OpenSearch autocomplete JSON (`[query, [suggestions...]]`).
pub(crate) fn parse_ddg_ac_json(body: &[u8], query: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(body) else {
        return vec![];
    };
    let Some(arr) = val.get(1).and_then(|v| v.as_array()) else {
        return vec![];
    };
    let ql = query.trim().to_ascii_lowercase();
    let mut out = Vec::new();
    for item in arr {
        let Some(s) = item.as_str() else { continue };
        let t = s.trim();
        if t.is_empty() || t.to_ascii_lowercase() == ql {
            continue;
        }
        if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
        if out.len() >= 6 {
            break;
        }
    }
    out
}

/// Fetch live search autocomplete suggestions off-thread while keeping home.html CSP locked down.
pub fn fetch_suggestions_async(wv: &webkit6::WebView, query: String) {
    let q = query.trim().to_string();
    if crate::ui::is_incognito()
        || q.chars().count() < 2
        || std::env::var("LITE_OFFLINE_SUGGEST").as_deref() == Ok("1")
    {
        return;
    }
    static SUGGEST_GEN: AtomicU64 = AtomicU64::new(0);
    let gen = SUGGEST_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let (tx, rx) = std::sync::mpsc::channel::<Vec<String>>();
    let q_bg = q.clone();
    std::thread::spawn(move || {
        let out = std::process::Command::new("curl")
            .args([
                "-sS",
                "--max-time",
                "2",
                "--get",
                "--data-urlencode",
                &format!("q={q_bg}"),
                "--data-urlencode",
                "type=list",
                "https://duckduckgo.com/ac/",
            ])
            .output();
        let items = match out {
            Ok(o) if o.status.success() => parse_ddg_ac_json(&o.stdout, &q_bg),
            _ => vec![],
        };
        let _ = tx.send(items);
    });
    let wv_weak = wv.downgrade();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
        if SUGGEST_GEN.load(Ordering::SeqCst) != gen {
            return gtk4::glib::ControlFlow::Break;
        }
        match rx.try_recv() {
            Ok(items) => {
                if let Some(wv) = wv_weak.upgrade() {
                    let uri = wv.uri().map(|s| s.to_string()).unwrap_or_default();
                    if is_home_url(&uri) {
                        let q_js = serde_json::to_string(&q).unwrap_or_else(|_| "\"\"".into());
                        let items_js = serde_json::to_string(&items).unwrap_or_else(|_| "[]".into());
                        let script = format!("window.liteHome && window.liteHome.setSuggestions({q_js}, {items_js});");
                        wv.evaluate_javascript(&script, None, None, None::<&gtk4::gio::Cancellable>, |_| {});
                    }
                }
                gtk4::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk4::glib::ControlFlow::Break,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::parse_ddg_ac_json;

    #[test]
    fn parses_ddg_autocomplete_payload() {
        let body = br#"["how do i",["how do i","How do i screenshot","how do i clear cache","  ","HOW DO I SCREENSHOT","a","b","c","d","e"]]"#;
        let out = parse_ddg_ac_json(body, "how do i");
        assert_eq!(out, vec!["How do i screenshot", "how do i clear cache", "a", "b", "c", "d"]);
    }

    #[test]
    fn handles_empty_and_malformed_autocomplete() {
        assert!(parse_ddg_ac_json(b"", "test").is_empty());
        assert!(parse_ddg_ac_json(b"not json", "test").is_empty());
        assert!(parse_ddg_ac_json(br#"["test",[]]"#, "test").is_empty());
    }
}

fn glib_time() -> String {
    gtk4::glib::DateTime::now_local()
        .ok()
        .and_then(|d| d.format("%H:%M:%S").ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}
