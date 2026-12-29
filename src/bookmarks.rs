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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitPreset {
    pub id: String,
    pub name: String,
    pub left: String,
    pub right: String,
    pub builtin: bool,
}

#[derive(Clone, Debug)]
struct SplitStore {
    default_pair: [String; 2],
    presets: Vec<SplitPreset>,
    path: Option<PathBuf>,
}

impl Default for SplitStore {
    fn default() -> Self {
        Self {
            default_pair: ["https://x.com".to_string(), "https://claude.ai".to_string()],
            presets: builtin_split_presets(),
            path: None,
        }
    }
}

fn builtin_split_presets() -> Vec<SplitPreset> {
    vec![
        SplitPreset {
            id: "x-claude".into(),
            name: "X + Claude".into(),
            left: "https://x.com".into(),
            right: "https://claude.ai".into(),
            builtin: false,
        },
        SplitPreset {
            id: "github-claude".into(),
            name: "GitHub + Claude".into(),
            left: "https://github.com".into(),
            right: "https://claude.ai".into(),
            builtin: false,
        },
        SplitPreset {
            id: "hn-perplexity".into(),
            name: "HN + Perplexity".into(),
            left: "https://news.ycombinator.com".into(),
            right: "https://www.perplexity.ai".into(),
            builtin: false,
        },
    ]
}

thread_local! {
    static B: RefCell<Store> = RefCell::new(Store::default());
    static SPLITS: RefCell<SplitStore> = RefCell::new(SplitStore::default());
}

/// Load bookmarks and split presets from `<profile>/bookmarks.json` and `split.json`.
/// Pass `None` in Incognito or ephemeral runs so nothing is read or persisted.
pub fn init(profile: Option<&Path>) {
    let mut st = Store::default();
    let mut sp_store = SplitStore::default();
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
            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                parse_split_json(&val, &mut sp_store);
            }
        }
        sp_store.path = Some(sp);
    }
    B.with(|b| *b.borrow_mut() = st);
    SPLITS.with(|s| *s.borrow_mut() = sp_store);
}

fn parse_split_json(val: &Value, store: &mut SplitStore) {
    // Legacy format: ["https://left", "https://right"]
    if let Some(a) = val.as_array() {
        if let (Some(l), Some(r)) = (a.first().and_then(|x| x.as_str()), a.get(1).and_then(|x| x.as_str())) {
            store.default_pair = [l.to_string(), r.to_string()];
        }
        return;
    }
    if let Some(a) = val.get("default").and_then(|x| x.as_array()) {
        if let (Some(l), Some(r)) = (a.first().and_then(|x| x.as_str()), a.get(1).and_then(|x| x.as_str())) {
            store.default_pair = [l.to_string(), r.to_string()];
        }
    }
    let parse_list = |arr: &[Value]| -> Vec<SplitPreset> {
        arr.iter()
            .filter_map(|x| {
                let left = x.get("left")?.as_str()?.trim().to_string();
                let right = x.get("right")?.as_str()?.trim().to_string();
                if !valid_http_url(&left) || !valid_http_url(&right) {
                    return None;
                }
                let id = x.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()).filter(|s| !s.is_empty())?;
                let name = x.get("name").and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| id.clone());
                Some(SplitPreset { id, name, left, right, builtin: false })
            })
            .take(MAX_SPLITS)
            .collect()
    };
    // Current editable format: { "default": [...], "presets": [...] }
    if let Some(arr) = val.get("presets").and_then(|x| x.as_array()) {
        store.presets = parse_list(arr);
        return;
    }
    // Migrate previous format: { "default": [...], "custom": [...] }
    if let Some(arr) = val.get("custom").and_then(|x| x.as_array()) {
        // The person's own presets come first for room: the starters fill only what is
        // left of MAX_SPLITS, so nothing saved here is cut off by the next load.
        let custom = parse_list(arr);
        let room = MAX_SPLITS.saturating_sub(custom.len());
        let mut merged: Vec<SplitPreset> = builtin_split_presets()
            .into_iter()
            .filter(|b| !custom.iter().any(|c| c.id == b.id))
            .take(room)
            .collect();
        merged.extend(custom);
        store.presets = merged;
    }
}

fn valid_http_url(u: &str) -> bool {
    let l = u.to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://")
}

/// Most split presets kept (loading, migrating and adding all use this one figure).
const MAX_SPLITS: usize = 30;

/// Why a split preset was not added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitError {
    /// An address that is not http:// or https://.
    BadUrl,
    /// MAX_SPLITS presets are already saved.
    Full,
    /// The profile file could not be written; nothing was kept.
    NotSaved,
}

impl SplitError {
    pub fn message(self) -> &'static str {
        match self {
            SplitError::BadUrl => "Both sides need a web address (http or https).",
            SplitError::Full => "30 splits are saved already. Delete one first.",
            SplitError::NotSaved => "Could not save the split (the profile folder cannot be written).",
        }
    }
}

/// Write the presets to the profile. Ok with no profile (Incognito, tests): memory only.
fn save_splits(store: &SplitStore) -> std::io::Result<()> {
    let Some(path) = &store.path else { return Ok(()) };
    let presets: Vec<Value> = store
        .presets
        .iter()
        .map(|p| json!({ "id": p.id, "name": p.name, "left": p.left, "right": p.right }))
        .collect();
    let val = json!({
        "default": [store.default_pair[0], store.default_pair[1]],
        "presets": presets,
    });
    let text = serde_json::to_string_pretty(&val).map_err(std::io::Error::other)?;
    crate::modes::write_private(path, &(text + "\n"))
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in s.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').chars().take(32).collect()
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
    SPLITS.with(|s| s.borrow().default_pair.clone())
}

#[allow(dead_code)]
pub fn set_split_preset(left: &str, right: &str) {
    let pair = [left.trim().to_string(), right.trim().to_string()];
    SPLITS.with(|s| {
        let mut st = s.borrow_mut();
        st.default_pair = pair;
        let _ = save_splits(&st);
    });
}

/// All saved split presets (starts with recommended pairs; all are editable and deletable).
pub fn split_presets() -> Vec<SplitPreset> {
    SPLITS.with(|s| s.borrow().presets.clone())
}

pub fn find_split_preset(id: &str) -> Option<SplitPreset> {
    split_presets().into_iter().find(|p| p.id == id)
}

/// Save a new split preset (`http://` or `https://` URLs only, capped at MAX_SPLITS).
/// A preset that could not be written to the profile is not kept in memory either, so
/// "saved" always means it will still be there after a restart.
pub fn add_split_preset(name: &str, left: &str, right: &str) -> Result<SplitPreset, SplitError> {
    let l = left.trim();
    let r = right.trim();
    if !valid_http_url(l) || !valid_http_url(r) {
        return Err(SplitError::BadUrl);
    }
    let clean_name: String = {
        let t = name.trim();
        if t.is_empty() {
            "Custom split".to_string()
        } else {
            t.chars().take(40).collect()
        }
    };
    let base_slug = {
        let s = slugify(&clean_name);
        if s.is_empty() { "custom".to_string() } else { s }
    };
    SPLITS.with(|s| {
        let mut st = s.borrow_mut();
        if st.presets.len() >= MAX_SPLITS {
            return Err(SplitError::Full);
        }
        let mut id = base_slug.clone();
        let mut n = 2usize;
        while st.presets.iter().any(|p| p.id == id) {
            id = format!("{base_slug}-{n}");
            n += 1;
        }
        let preset = SplitPreset {
            id,
            name: clean_name,
            left: l.to_string(),
            right: r.to_string(),
            builtin: false,
        };
        st.presets.push(preset.clone());
        if save_splits(&st).is_err() {
            st.presets.pop();
            return Err(SplitError::NotSaved);
        }
        Ok(preset)
    })
}

/// Rename any split preset by id.
pub fn rename_split_preset(id: &str, name: &str) -> bool {
    let clean: String = name.trim().chars().take(40).collect();
    if clean.is_empty() {
        return false;
    }
    SPLITS.with(|s| {
        let mut st = s.borrow_mut();
        let Some(i) = st.presets.iter().position(|p| p.id == id) else { return false };
        let old = std::mem::replace(&mut st.presets[i].name, clean);
        if save_splits(&st).is_err() {
            st.presets[i].name = old;
            return false;
        }
        true
    })
}

/// Remove any split preset by id (including starter presets).
pub fn remove_split_preset(id: &str) -> bool {
    SPLITS.with(|s| {
        let mut st = s.borrow_mut();
        let Some(i) = st.presets.iter().position(|p| p.id == id) else { return false };
        let gone = st.presets.remove(i);
        if save_splits(&st).is_err() {
            st.presets.insert(i, gone);
            return false;
        }
        true
    })
}

/// Restore the 3 recommended starter split presets.
pub fn reset_split_presets() {
    SPLITS.with(|s| {
        let mut st = s.borrow_mut();
        st.presets = builtin_split_presets();
        let _ = save_splits(&st);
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

    #[test]
    fn split_presets_custom_and_legacy() {
        let dir = std::env::temp_dir().join(format!("lite-splits-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Legacy array format still loads cleanly.
        std::fs::write(dir.join("split.json"), r#"["https://example.org","https://rust-lang.org"]"#).unwrap();
        init(Some(&dir));
        assert_eq!(split_preset(), ["https://example.org".to_string(), "https://rust-lang.org".to_string()]);
        assert!(split_presets().len() >= 3);
        assert!(find_split_preset("x-claude").is_some());

        // Add & reject bad scheme.
        assert!(add_split_preset("Bad", "javascript:alert(1)", "https://example.org").is_err());
        let added = add_split_preset("Docs + AI", "https://docs.rs", "https://claude.ai").expect("valid custom split");
        assert_eq!(added.id, "docs-ai");
        assert!(!added.builtin);
        let dup = add_split_preset("Docs + AI", "https://github.com", "https://claude.ai").expect("unique id");
        assert_eq!(dup.id, "docs-ai-2");

        // Persistence round-trip.
        init(Some(&dir));
        assert!(find_split_preset("docs-ai").is_some());
        assert!(find_split_preset("docs-ai-2").is_some());

        // Starter preset can be renamed and deleted, and persists.
        assert!(rename_split_preset("x-claude", "Social + AI"));
        assert_eq!(find_split_preset("x-claude").unwrap().name, "Social + AI");
        assert!(!rename_split_preset("x-claude", "   "));
        assert!(remove_split_preset("docs-ai"));
        assert!(remove_split_preset("x-claude"));
        init(Some(&dir));
        assert!(find_split_preset("docs-ai").is_none());
        assert!(find_split_preset("x-claude").is_none());

        // Reset restores the 3 recommended splits.
        reset_split_presets();
        assert_eq!(split_presets().len(), 3);
        assert!(find_split_preset("x-claude").is_some());

        // Previous { default, custom } format migrates cleanly.
        std::fs::write(
            dir.join("split.json"),
            r#"{"default":["https://x.com","https://claude.ai"],"custom":[{"id":"migrated","name":"Migrated","left":"https://docs.rs","right":"https://claude.ai"}]}"#,
        ).unwrap();
        init(Some(&dir));
        assert!(find_split_preset("migrated").is_some());
        assert!(find_split_preset("x-claude").is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn split_migration_keeps_every_custom_preset_within_the_cap() {
        let dir = std::env::temp_dir().join(format!("lite-splits-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 30 custom presets in the previous format: migration must not add 3 starters on
        // top (33 saved, 30 read back next start, the last 3 custom ones gone).
        let custom: Vec<Value> = (0..30)
            .map(|i| json!({"id": format!("c{i}"), "name": format!("C{i}"), "left": "https://docs.rs", "right": "https://claude.ai"}))
            .collect();
        std::fs::write(dir.join("split.json"), json!({"default": ["https://x.com", "https://claude.ai"], "custom": custom}).to_string()).unwrap();
        init(Some(&dir));
        assert_eq!(split_presets().len(), 30);
        assert!(find_split_preset("c29").is_some());
        // A rename saves the list; the next start must read back the same 30.
        assert!(rename_split_preset("c0", "Renamed"));
        init(Some(&dir));
        assert_eq!(split_presets().len(), 30);
        assert!(find_split_preset("c29").is_some());
        assert_eq!(add_split_preset("One more", "https://docs.rs", "https://claude.ai"), Err(SplitError::Full));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn split_add_reports_a_failed_write_and_keeps_nothing() {
        let dir = std::env::temp_dir().join(format!("lite-splits-ro-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // split.json is a folder: the write (a rename onto it) fails.
        std::fs::create_dir_all(dir.join("split.json")).unwrap();
        init(Some(&dir));
        let before = split_presets().len();
        assert_eq!(add_split_preset("Docs", "https://docs.rs", "https://claude.ai"), Err(SplitError::NotSaved));
        assert_eq!(split_presets().len(), before);
        // With no profile (Incognito) memory-only saving still works.
        init(None);
        assert!(add_split_preset("Docs", "https://docs.rs", "https://claude.ai").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
