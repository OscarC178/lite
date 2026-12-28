//! User browsing defaults stored privately in `<profile>/prefs.json`.
//!
//! Controls:
//!   - `new_tab_focus`: `"search"` (main Home search bar `#q`, default) or `"address"`
//!   - `search_engine`: `"duckduckgo"` (default), `"google"`, `"brave"`, `"kagi"`, or `"perplexity"`
//!   - `new_tab_page`: `"home"` (default) or `"blank"`
//!   - `tab_layout`: `"horizontal"` (default), `"vertical"`, or `"compact"`
//!   - `tab_stacks`: `true` / `false` (group vertical tabs by site, default `false`)
//!
//! Pass `init(None)` in Incognito/ephemeral runs so defaults stay in memory only.

use gtk4::glib;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prefs {
    pub new_tab_focus: String,
    pub search_engine: String,
    pub new_tab_page: String,
    pub tab_layout: String,
    pub tab_stacks: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            new_tab_focus: "search".to_string(),
            search_engine: "duckduckgo".to_string(),
            new_tab_page: "home".to_string(),
            tab_layout: "horizontal".to_string(),
            tab_stacks: false,
        }
    }
}

thread_local! {
    static PREFS_FILE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static PREFS: RefCell<Prefs> = RefCell::new(Prefs::default());
}

fn normalise_focus(s: &str) -> &'static str {
    if s.eq_ignore_ascii_case("address") {
        "address"
    } else {
        "search"
    }
}

fn normalise_engine(s: &str) -> &'static str {
    match s.to_ascii_lowercase().as_str() {
        "google" => "google",
        "brave" => "brave",
        "kagi" => "kagi",
        "perplexity" => "perplexity",
        _ => "duckduckgo",
    }
}

fn normalise_ntp(s: &str) -> &'static str {
    if s.eq_ignore_ascii_case("blank") {
        "blank"
    } else {
        "home"
    }
}

fn normalise_layout(s: &str) -> &'static str {
    match s.to_ascii_lowercase().as_str() {
        "vertical" => "vertical",
        "compact" => "compact",
        _ => "horizontal",
    }
}

pub fn init(profile: Option<&Path>) {
    let file = profile.map(|p| p.join("prefs.json"));
    let loaded = file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .map(|v| Prefs {
            new_tab_focus: normalise_focus(v["new_tab_focus"].as_str().unwrap_or("search")).to_string(),
            search_engine: normalise_engine(v["search_engine"].as_str().unwrap_or("duckduckgo")).to_string(),
            new_tab_page: normalise_ntp(v["new_tab_page"].as_str().unwrap_or("home")).to_string(),
            tab_layout: normalise_layout(v["tab_layout"].as_str().unwrap_or("horizontal")).to_string(),
            tab_stacks: v["tab_stacks"].as_bool().unwrap_or(false),
        })
        .unwrap_or_default();
    PREFS_FILE.with(|f| *f.borrow_mut() = file);
    PREFS.with(|p| *p.borrow_mut() = loaded);
}

fn save(p: &Prefs) {
    let file = PREFS_FILE.with(|f| f.borrow().clone());
    let Some(path) = file else { return };
    let val = json!({
        "new_tab_focus": p.new_tab_focus,
        "search_engine": p.search_engine,
        "new_tab_page": p.new_tab_page,
        "tab_layout": p.tab_layout,
        "tab_stacks": p.tab_stacks,
    });
    let _ = crate::modes::write_private(&path, &val.to_string());
}

pub fn get() -> Prefs {
    PREFS.with(|p| p.borrow().clone())
}

pub fn focus_main_search() -> bool {
    PREFS.with(|p| p.borrow().new_tab_focus == "search")
}

pub fn set_new_tab_focus(mode: &str) {
    PREFS.with(|p| {
        let mut cur = p.borrow_mut();
        cur.new_tab_focus = normalise_focus(mode).to_string();
        save(&cur);
    });
}

pub fn search_engine() -> String {
    PREFS.with(|p| p.borrow().search_engine.clone())
}

pub fn search_engine_label(id: &str) -> &'static str {
    match normalise_engine(id) {
        "google" => "Google",
        "brave" => "Brave",
        "kagi" => "Kagi",
        "perplexity" => "Perplexity",
        _ => "DuckDuckGo",
    }
}

pub fn search_url_template(id: &str) -> &'static str {
    match normalise_engine(id) {
        "google" => "https://www.google.com/search?q={q}",
        "brave" => "https://search.brave.com/search?q={q}",
        "kagi" => "https://kagi.com/search?q={q}",
        "perplexity" => "https://www.perplexity.ai/search?q={q}",
        _ => "https://duckduckgo.com/?q={q}",
    }
}

pub fn search_url(query: &str) -> String {
    let eng = search_engine();
    let escaped = glib::Uri::escape_string(query, None, false);
    match eng.as_str() {
        "google" => format!("https://www.google.com/search?q={escaped}"),
        "brave" => format!("https://search.brave.com/search?q={escaped}"),
        "kagi" => format!("https://kagi.com/search?q={escaped}"),
        "perplexity" => format!("https://www.perplexity.ai/search?q={escaped}"),
        _ => format!("https://duckduckgo.com/html/?q={escaped}"),
    }
}

pub fn is_search_url(u: &str) -> bool {
    u.starts_with("https://duckduckgo.com/html/?q=")
        || u.starts_with("https://duckduckgo.com/?q=")
        || u.starts_with("https://www.google.com/search?q=")
        || u.starts_with("https://search.brave.com/search?q=")
        || u.starts_with("https://kagi.com/search?q=")
        || u.starts_with("https://www.perplexity.ai/search?q=")
}

pub fn set_search_engine(engine: &str) {
    PREFS.with(|p| {
        let mut cur = p.borrow_mut();
        cur.search_engine = normalise_engine(engine).to_string();
        save(&cur);
    });
}

pub fn new_tab_page() -> String {
    PREFS.with(|p| p.borrow().new_tab_page.clone())
}

pub fn set_new_tab_page(mode: &str) {
    PREFS.with(|p| {
        let mut cur = p.borrow_mut();
        cur.new_tab_page = normalise_ntp(mode).to_string();
        save(&cur);
    });
}

pub fn tab_layout() -> String {
    PREFS.with(|p| p.borrow().tab_layout.clone())
}

pub fn set_tab_layout(layout: &str) {
    PREFS.with(|p| {
        let mut cur = p.borrow_mut();
        cur.tab_layout = normalise_layout(layout).to_string();
        save(&cur);
    });
}

pub fn cycle_tab_layout() -> String {
    let next = match tab_layout().as_str() {
        "horizontal" => "vertical",
        "vertical" => "compact",
        _ => "horizontal",
    };
    set_tab_layout(next);
    next.to_string()
}

pub fn tab_stacks() -> bool {
    PREFS.with(|p| p.borrow().tab_stacks)
}

pub fn set_tab_stacks(on: bool) {
    PREFS.with(|p| {
        let mut cur = p.borrow_mut();
        cur.tab_stacks = on;
        save(&cur);
    });
}

pub const SEARCH_ENGINES: &[(&str, &str)] = &[
    ("duckduckgo", "DuckDuckGo"),
    ("google", "Google"),
    ("brave", "Brave"),
    ("kagi", "Kagi"),
    ("perplexity", "Perplexity"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_round_trip_and_urls() {
        let dir = std::env::temp_dir().join(format!("lite-prefs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        init(Some(&dir));
        assert!(focus_main_search());
        assert_eq!(search_engine(), "duckduckgo");
        assert_eq!(new_tab_page(), "home");
        assert!(search_url("rust webkit").starts_with("https://duckduckgo.com/html/?q="));

        set_new_tab_focus("address");
        set_search_engine("brave");
        set_new_tab_page("blank");

        init(Some(&dir));
        assert!(!focus_main_search());
        assert_eq!(search_engine(), "brave");
        assert_eq!(new_tab_page(), "blank");
        assert!(search_url("test query").starts_with("https://search.brave.com/search?q="));
        assert!(is_search_url(&search_url("test query")));

        set_search_engine("unknown");
        assert_eq!(search_engine(), "duckduckgo");

        // Tab layout & tab stacks round-trip.
        assert_eq!(tab_layout(), "horizontal");
        assert!(!tab_stacks());
        set_tab_layout("vertical");
        set_tab_stacks(true);
        init(Some(&dir));
        assert_eq!(tab_layout(), "vertical");
        assert!(tab_stacks());
        assert_eq!(cycle_tab_layout(), "compact");
        assert_eq!(cycle_tab_layout(), "horizontal");
        set_tab_layout("bogus");
        assert_eq!(tab_layout(), "horizontal");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
