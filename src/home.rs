//! Work item 9: the new-tab home page (`src/home.html`, one self-contained file with a
//! strict content security policy and no network use).
//!
//! The page is written to lite's runtime folder and opened as a file: page, so it has
//! its own storage for top sites. Its figures come only from a JSON file named by
//! LITE_HOME_DATA (made by `bench/scorecard.py`, kept outside the app folder); with no
//! file every figure says "not measured yet". The data is handed over by a user script
//! that runs only on the home page, before the page's own script (format:
//! `home-data.md`). Off by default (new tabs are about:blank); LITE_HOME=on turns it on.

use std::path::PathBuf;
use std::sync::OnceLock;

const HTML: &str = include_str!("home.html");

pub fn enabled() -> bool {
    static E: OnceLock<bool> = OnceLock::new();
    // Round 3: off by default until the local-page crash (ledger #87) is fixed.
    *E.get_or_init(|| crate::tabs::setting("LITE_HOME", false))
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
    match (enabled(), url()) {
        (true, Some(u)) => u.to_string(),
        _ => "about:blank".into(),
    }
}

/// The user script that hands the data to the page. The file is parsed and written out
/// again, so only plain JSON reaches the page. A file that does not parse is passed as
/// a string the page reports as unreadable.
pub fn data_script() -> String {
    static S: OnceLock<String> = OnceLock::new();
    S.get_or_init(|| {
        let Ok(path) = std::env::var("LITE_HOME_DATA") else { return String::new() };
        let raw = std::fs::read_to_string(&path).unwrap_or_default();
        let val = match serde_json::from_str::<serde_json::Value>(&raw) {
            Ok(v) => v.to_string(),
            Err(_) => serde_json::Value::String("not json".into()).to_string(),
        };
        format!("window.__LITE_HOME__ = {val};")
    })
    .clone()
}

/// The script that updates the live memory figure on a shown home page.
pub fn memory_js(mb: u64, tabs: usize, awake: usize) -> String {
    let at = glib_time();
    format!("window.liteHome && window.liteHome.setMemory({{mb: {mb}, tabs: {tabs}, awake: {awake}, at: {}}});", serde_json::Value::String(at))
}

fn glib_time() -> String {
    gtk4::glib::DateTime::now_local().ok().and_then(|d| d.format("%H:%M:%S").ok()).map(|s| s.to_string()).unwrap_or_default()
}
