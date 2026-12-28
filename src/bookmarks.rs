//! Bookmarks and split-screen presets stored privately in the profile folder (0600).
//! Kept completely empty and never saved in Incognito windows.

use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarMode {
    NewTab,
    Always,
    Hidden,
}

impl BarMode {
    pub fn as_str(self) -> &'static str {
        match self {
            BarMode::NewTab => "new_tab",
            BarMode::Always => "always",
            BarMode::Hidden => "hidden",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s {
            "always" => BarMode::Always,
            "hidden" => BarMode::Hidden,
            _ => BarMode::NewTab,
        }
    }
}

#[derive(Clone, Debug)]
struct Store {
    bar: BarMode,
    items: Vec<Bookmark>,
    path: Option<PathBuf>,
}

impl Default for Store {
    fn default() -> Self {
        Store {
            bar: BarMode::NewTab,
            items: Vec::new(),
            path: None,
        }
    }
}

thread_local! {
    static B: RefCell<Store> = RefCell::new(Store::default());
    static SPLIT_PATH: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static SPLIT_PRESET: RefCell<[String; 2]> = RefCell::new([
        "https://x.com".to_string(),
        "https://claude.ai".to_string(),
    ]);
}

/// Load bookmarks and split preset from `<profile>/bookmarks.json` and `split.json`.
/// Pass `None` in Incognito or ephemeral runs so nothing is read or persisted.
pub fn init(profile: Option<&Path>) {
    let mut st = Store::default();
    if let Some(p) = profile {
        let bp = p.join("bookmarks.json");
        if let Ok(text) = std::fs::read_to_string(&bp) {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                st.bar = v["bar"].as_str().map(BarMode::from_str).unwrap_or(BarMode::NewTab);
                if let Some(arr) = v["items"].as_array() {
                    st.items = arr
                        .iter()
                        .filter_map(|x| {
                            let url = x["url"].as_str()?.to_string();
                            let title = x["title"].as_str().unwrap_or(&url).to_string();
                            Some(Bookmark { title, url })
                        })
                        .collect();
                }
            }
        }
        st.path = Some(bp);

        let sp = p.join("split.json");
        if let Ok(text) = std::fs::read_to_string(&sp) {
            if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(&text) {
                if let (Some(l), Some(r)) = (a.first().and_then(|x| x.as_str()), a.get(1).and_then(|x| x.as_str())) {
                    SPLIT_PRESET.with(|x| *x.borrow_mut() = [l.to_string(), r.to_string()]);
                }
            }
        }
        SPLIT_PATH.with(|x| *x.borrow_mut() = Some(sp));
    }
    B.with(|b| *b.borrow_mut() = st);
}

fn save_store(st: &Store) {
    let Some(path) = &st.path else { return };
    let items: Vec<Value> = st.items.iter().map(|b| json!({"title": b.title, "url": b.url})).collect();
    let val = json!({"bar": st.bar.as_str(), "items": items});
    if let Ok(text) = serde_json::to_string_pretty(&val) {
        let _ = crate::modes::write_private(path, &(text + "\n"));
    }
}

fn norm(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

pub fn list() -> Vec<Bookmark> {
    B.with(|b| b.borrow().items.clone())
}

pub fn bar_mode() -> BarMode {
    B.with(|b| b.borrow().bar)
}

pub fn set_bar_mode(mode: BarMode) {
    B.with(|b| {
        let mut st = b.borrow_mut();
        st.bar = mode;
        save_store(&st);
    });
}

pub fn contains(url: &str) -> bool {
    let target = norm(url);
    B.with(|b| b.borrow().items.iter().any(|x| norm(&x.url) == target))
}

/// Toggle bookmark for `url`. Returns `true` if now bookmarked, `false` if removed or refused.
pub fn toggle(title: &str, url: &str) -> bool {
    let u = url.trim();
    if !(u.starts_with("http://") || u.starts_with("https://")) {
        return false;
    }
    let key = norm(u);
    B.with(|b| {
        let mut st = b.borrow_mut();
        if let Some(pos) = st.items.iter().position(|x| norm(&x.url) == key) {
            st.items.remove(pos);
            save_store(&st);
            return false;
        }
        let clean_title = title.trim();
        let t = if clean_title.is_empty() { u.to_string() } else { clean_title.chars().take(80).collect() };
        st.items.push(Bookmark { title: t, url: u.to_string() });
        save_store(&st);
        true
    })
}

pub fn split_preset() -> [String; 2] {
    SPLIT_PRESET.with(|x| x.borrow().clone())
}

#[allow(dead_code)]
pub fn set_split_preset(left: &str, right: &str) {
    let pair = [left.trim().to_string(), right.trim().to_string()];
    SPLIT_PRESET.with(|x| *x.borrow_mut() = pair.clone());
    SPLIT_PATH.with(|p| {
        if let Some(path) = p.borrow().as_ref() {
            let val = json!([pair[0], pair[1]]);
            if let Ok(text) = serde_json::to_string_pretty(&val) {
                let _ = crate::modes::write_private(path, &(text + "\n"));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_and_bar_mode() {
        init(None);
        assert_eq!(bar_mode(), BarMode::NewTab);
        assert!(!contains("https://example.org"));
        assert!(toggle("Example", "https://example.org/"));
        assert!(contains("https://example.org"));
        assert_eq!(list().len(), 1);
        assert!(!toggle("Example", "https://example.org"));
        assert!(list().is_empty());
        assert!(!toggle("Home", "about:blank"));
        assert!(!toggle("Local", "file:///tmp/x.html"));
        set_bar_mode(BarMode::Always);
        assert_eq!(bar_mode(), BarMode::Always);
        assert_eq!(BarMode::from_str("hidden"), BarMode::Hidden);
        assert_eq!(BarMode::from_str("unknown"), BarMode::NewTab);
    }

    #[test]
    fn split_default_and_update() {
        init(None);
        assert_eq!(split_preset(), ["https://x.com".to_string(), "https://claude.ai".to_string()]);
        set_split_preset("https://news.ycombinator.com", "https://github.com");
        assert_eq!(split_preset(), ["https://news.ycombinator.com".to_string(), "https://github.com".to_string()]);
    }
}
