//! New-tab home page (`src/home.html`, one self-contained file with a strict
//! content security policy and zero network use).
//!
//! Enabled by default for human non-agent, non-incognito windows (`LITE_HOME=off` disables it).
//! Agent sessions and Incognito windows stay on `about:blank`.

use serde_json::json;
use std::path::PathBuf;
use std::sync::OnceLock;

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

/// The user script that hands initial data to the page.
pub fn data_script() -> String {
    let bm: Vec<serde_json::Value> = crate::bookmarks::list()
        .into_iter()
        .map(|b| json!({"title": b.title, "url": b.url}))
        .collect();
    let hist: Vec<serde_json::Value> = crate::history::pages(8, "")
        .into_iter()
        .map(|p| json!({"title": if p.title.is_empty() { p.url.clone() } else { p.title }, "url": p.url, "visits": p.visits}))
        .collect();
    let total_hist = crate::history::pages(5000, "").len();
    let split = crate::bookmarks::split_preset();
    let prefs = crate::prefs::get();
    let payload = json!({
        "bookmarks": bm,
        "history": hist,
        "historyCount": total_hist,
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
        "splitPresets": split_presets_json(),
        "stats": crate::stats::snapshot().to_json(),
        "searchEngine": prefs.search_engine,
        "searchEngineLabel": crate::prefs::search_engine_label(&prefs.search_engine),
        "searchUrlTemplate": crate::prefs::search_url_template(&prefs.search_engine),
        "focusMainSearch": prefs.new_tab_focus == "search",
    });
    format!("window.liteHome && window.liteHome.update({payload});")
}

fn glib_time() -> String {
    gtk4::glib::DateTime::now_local()
        .ok()
        .and_then(|d| d.format("%H:%M:%S").ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}
