//! Lightweight persistent blocked-item counters (`<profile>/stats.json`).
//!
//! Tracks four plain totals across browsing sessions:
//!   - `trackers`: adverts & trackers blocked
//!   - `slop`: AI-slop posts hidden by the built-in Anti-Slop filter
//!   - `cookies`: cookie consent banners auto-rejected / hidden
//!   - `scripts`: scripts blocked (Light / No scripts modes or blocked script loads)
//!
//! In Incognito windows (`init(None)`), counts stay in memory only and nothing is saved.

use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub trackers: u64,
    pub slop: u64,
    pub cookies: u64,
    pub scripts: u64,
}

impl Stats {
    #[allow(dead_code)]
    pub fn total(&self) -> u64 {
        self.trackers + self.slop + self.cookies + self.scripts
    }

    pub fn to_json(&self) -> Value {
        json!({
            "trackers": self.trackers,
            "slop": self.slop,
            "cookies": self.cookies,
            "scripts": self.scripts,
        })
    }

    fn from_json(v: &Value) -> Self {
        Self {
            trackers: v.get("trackers").and_then(|x| x.as_u64()).unwrap_or(0),
            slop: v.get("slop").and_then(|x| x.as_u64()).unwrap_or(0),
            cookies: v.get("cookies").and_then(|x| x.as_u64()).unwrap_or(0),
            scripts: v.get("scripts").and_then(|x| x.as_u64()).unwrap_or(0),
        }
    }
}

thread_local! {
    static STATS_FILE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static STATS: RefCell<Stats> = const { RefCell::new(Stats { trackers: 0, slop: 0, cookies: 0, scripts: 0 }) };
}

/// Initialise counters from `<profile>/stats.json`. Pass `None` in Incognito/ephemeral runs.
pub fn init(profile: Option<&Path>) {
    let file = profile.map(|p| p.join("stats.json"));
    let loaded = file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .map(|v| Stats::from_json(&v))
        .unwrap_or_default();
    STATS_FILE.with(|f| *f.borrow_mut() = file);
    STATS.with(|st| *st.borrow_mut() = loaded);
}

fn save(st: &Stats) {
    let file = STATS_FILE.with(|f| f.borrow().clone());
    let Some(path) = file else { return };
    let _ = crate::modes::write_private(&path, &st.to_json().to_string());
}

/// Increment one counter category (`trackers`, `slop`, `cookies`, or `scripts`).
/// Caps `n` at 500 per call so a noisy page can never distort the counters.
pub fn inc(kind: &str, n: u64) {
    if n == 0 {
        return;
    }
    let add = n.min(500);
    STATS.with(|st| {
        let mut s = st.borrow_mut();
        match kind {
            "trackers" => s.trackers = s.trackers.saturating_add(add),
            "slop" => s.slop = s.slop.saturating_add(add),
            "cookies" => s.cookies = s.cookies.saturating_add(add),
            "scripts" => s.scripts = s.scripts.saturating_add(add),
            _ => return,
        }
        save(&s);
    });
}

/// Current snapshot of all four blocked counters.
pub fn snapshot() -> Stats {
    STATS.with(|st| *st.borrow())
}

/// Reset all counters to zero and persist.
#[allow(dead_code)]
pub fn reset() {
    STATS.with(|st| {
        let mut s = st.borrow_mut();
        *s = Stats::default();
        save(&s);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_persist_and_reset() {
        let dir = std::env::temp_dir().join(format!("lite-stats-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        init(Some(&dir));
        assert_eq!(snapshot().total(), 0);
        inc("trackers", 4);
        inc("slop", 2);
        inc("cookies", 1);
        inc("scripts", 3);
        inc("unknown", 99);
        assert_eq!(snapshot().total(), 10);

        init(Some(&dir));
        let s = snapshot();
        assert_eq!(s.trackers, 4);
        assert_eq!(s.slop, 2);
        assert_eq!(s.cookies, 1);
        assert_eq!(s.scripts, 3);

        reset();
        init(Some(&dir));
        assert_eq!(snapshot().total(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn incognito_stays_in_memory() {
        let dir = std::env::temp_dir().join(format!("lite-stats-incog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        init(None);
        inc("cookies", 2);
        assert_eq!(snapshot().cookies, 2);
        assert!(!dir.exists());
    }
}
