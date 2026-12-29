//! Lightweight persistent blocked-item counters (`<profile>/stats.json`).
//!
//! Tracks four plain totals across browsing sessions:
//!   - `trackers`: adverts & trackers blocked
//!   - `slop`: AI-slop posts hidden by the built-in Anti-Slop filter
//!   - `cookies`: cookie consent banners auto-rejected / hidden
//!   - `scripts`: scripts blocked (Light / No scripts modes or blocked script loads)
//!
//! In Incognito windows (`init(None)`), counts stay in memory only and nothing is saved.
//!
//! Counting happens on the GTK thread (WebKit callbacks, one per blocked resource), so
//! `inc` only changes memory and hands a snapshot to one background writer. The writer
//! keeps the newest snapshot it has been given and writes that: a page that blocks fifty
//! things costs a few disk flushes off the UI thread, not fifty on it. Snapshots are
//! written in the order they were made; `flush` waits until the newest is on disk.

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
    flush();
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

/// What the writer thread is sent.
enum Job {
    /// Write this text to this file (a newer Save waiting behind it replaces it).
    Save(PathBuf, String),
    /// Answer once everything sent before this has been written.
    Flush(std::sync::mpsc::Sender<()>),
}

/// The one writer thread's inbox, started on first use.
fn writer() -> &'static std::sync::Mutex<std::sync::mpsc::Sender<Job>> {
    static W: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<Job>>> = std::sync::OnceLock::new();
    W.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                // Take everything already waiting: only the newest snapshot of each file
                // matters, and every flush request seen is answered after the writes.
                let mut saves: Vec<(PathBuf, String)> = vec![];
                let mut acks = vec![];
                let mut take = |j: Job| match j {
                    Job::Save(p, t) => {
                        saves.retain(|(q, _)| *q != p);
                        saves.push((p, t));
                    }
                    Job::Flush(a) => acks.push(a),
                };
                take(first);
                while let Ok(j) = rx.try_recv() {
                    take(j);
                }
                for (p, t) in saves {
                    let _ = crate::modes::write_private(&p, &t);
                }
                for a in acks {
                    let _ = a.send(());
                }
            }
        });
        std::sync::Mutex::new(tx)
    })
}

fn send(job: Job) {
    if let Ok(tx) = writer().lock() {
        let _ = tx.send(job);
    }
}

fn save(st: &Stats) {
    let file = STATS_FILE.with(|f| f.borrow().clone());
    let Some(path) = file else { return };
    send(Job::Save(path, st.to_json().to_string()));
}

/// Wait (at most two seconds) until every count made so far is on disk. Called before
/// the counters are read back from disk and when Lite shuts down.
pub fn flush() {
    let (tx, rx) = std::sync::mpsc::channel();
    send(Job::Flush(tx));
    let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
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

/// A `{"t":"blocked","kind":K,"n":N}` message from one of lite's own page scripts (cookie
/// banner, Anti-Slop) in a person's view: counted, at most 50 per message, unknown kinds
/// ignored. The one rule for every view that carries those scripts (tabs, the split pane).
pub fn count_message(m: &Value) {
    let kind = m["kind"].as_str().unwrap_or("");
    let n = m["n"].as_u64().unwrap_or(1).clamp(1, 50);
    inc(kind, n);
}

/// Take back a count that turned out not to be a block (netlog: a navigation first noted
/// as a refused tracker frame that then loaded as the main page).
pub fn dec(kind: &str, n: u64) {
    if n == 0 {
        return;
    }
    STATS.with(|st| {
        let mut s = st.borrow_mut();
        match kind {
            "trackers" => s.trackers = s.trackers.saturating_sub(n),
            "slop" => s.slop = s.slop.saturating_sub(n),
            "cookies" => s.cookies = s.cookies.saturating_sub(n),
            "scripts" => s.scripts = s.scripts.saturating_sub(n),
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
        // A provisional block that was not one is taken back; never below zero.
        inc("trackers", 1);
        dec("trackers", 1);
        dec("cookies", 0);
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
    fn many_counts_reach_disk_in_order_without_a_write_each() {
        let dir = std::env::temp_dir().join(format!("lite-stats-burst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        init(Some(&dir));
        let t = std::time::Instant::now();
        for _ in 0..2000 {
            inc("trackers", 1);
        }
        // 2000 synchronous fsyncs would take seconds; counting only touches memory.
        assert!(t.elapsed() < std::time::Duration::from_millis(500), "inc blocked for {:?}", t.elapsed());
        flush();
        let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("stats.json")).unwrap()).unwrap();
        assert_eq!(on_disk["trackers"], 2000);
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
