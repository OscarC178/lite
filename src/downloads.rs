//! Round 9 (LITE_DOWNLOADS, default on): downloads are saved under LITE_DOWNLOAD_DIR
//! (default: the user's Downloads folder), never over an existing file, and listed by
//! `litectl downloads`. An action that starts a download says so in its reply.
//! LITE_DOWNLOADS=off: round 8 (WebKit's own handling, which saves silently).
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;
use webkit6::{Download, NetworkSession};

struct Rec {
    name: String,
    dest: String,
    state: String,
    bytes: u64,
    from: String,
}

static LIST: Mutex<Vec<Rec>> = Mutex::new(Vec::new());

pub fn enabled() -> bool {
    std::env::var("LITE_DOWNLOADS").as_deref() != Ok("off")
}

fn folder() -> PathBuf {
    if let Ok(d) = std::env::var("LITE_DOWNLOAD_DIR") {
        return PathBuf::from(d);
    }
    gtk4::glib::user_special_dir(gtk4::glib::UserDirectory::Downloads)
        .unwrap_or_else(|| gtk4::glib::home_dir().join("Downloads"))
}

/// A file name the page suggested, made safe: last path part only, no control
/// characters, no leading dots, at most 120 characters.
pub fn safe_name(s: &str) -> String {
    let base = s.rsplit(['/', '\\']).next().unwrap_or("");
    // Loop 1 (red team 7): also no invisible direction marks (U+202E makes
    // "invoice\u{202e}fdp.exe" read as a PDF name).
    let odd = |c: char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let mut n: String = base.chars().filter(|c| !c.is_control() && !odd(*c)).collect();
    n = n.trim().trim_start_matches('.').to_string();
    if n.is_empty() {
        n = "download".into();
    }
    // 120 characters and 200 bytes at most (a file name may hold 255 bytes).
    let mut out = String::new();
    for c in n.chars().take(120) {
        if out.len() + c.len_utf8() > 200 {
            break;
        }
        out.push(c);
    }
    out
}

/// `dir/name`, or `dir/name (2).ext` and so on if that file exists.
fn unique(dir: &PathBuf, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for k in 2..1000 {
        let q = dir.join(format!("{stem} ({k}){ext}"));
        if !q.exists() {
            return q;
        }
    }
    dir.join(format!("{stem}-{}{ext}", std::process::id()))
}

pub fn watch(ses: &NetworkSession) {
    if !enabled() {
        return;
    }
    ses.connect_download_started(|_, d: &Download| {
        let from = d.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
        // Loop 1 (red team 7): a page could start downloads without end. After
        // LITE_DOWNLOAD_MAX (default 100) in one run of lite, further ones are cancelled.
        let max = std::env::var("LITE_DOWNLOAD_MAX").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(100);
        if count() >= max {
            d.cancel();
            return;
        }
        let idx = {
            let mut l = LIST.lock().unwrap_or_else(|e| e.into_inner());
            l.push(Rec { name: String::new(), dest: String::new(), state: "starting".into(), bytes: 0, from });
            l.len() - 1
        };
        d.set_allow_overwrite(false);
        d.connect_decide_destination(move |d, suggested| {
            let dir = folder();
            let _ = std::fs::create_dir_all(&dir);
            let p = unique(&dir, &safe_name(suggested));
            let ps = p.to_string_lossy().to_string();
            d.set_destination(&ps);
            if let Some(r) = LIST.lock().unwrap_or_else(|e| e.into_inner()).get_mut(idx) {
                r.name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                r.dest = ps;
                r.state = "saving".into();
            }
            true
        });
        d.connect_failed(move |d, e| {
            if let Some(r) = LIST.lock().unwrap_or_else(|e| e.into_inner()).get_mut(idx) {
                r.state = format!("failed: {}", e.message());
                r.bytes = d.received_data_length();
            }
        });
        d.connect_finished(move |d| {
            if let Some(r) = LIST.lock().unwrap_or_else(|e| e.into_inner()).get_mut(idx) {
                if !r.state.starts_with("failed") {
                    r.state = "done".into();
                }
                r.bytes = d.received_data_length();
            }
        });
    });
}

pub fn count() -> usize {
    LIST.lock().unwrap_or_else(|e| e.into_inner()).len()
}

/// Records from index `from` on, newest last.
pub fn list(from: usize) -> Vec<Value> {
    // prod5 (fault 1): a poisoned lock (a panic elsewhere while it was held) still lists.
    LIST.lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .skip(from)
        .map(|r| json!({"name": r.name, "state": r.state, "bytes": r.bytes, "saved_to": r.dest, "from": r.from}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name(".bashrc"), "bashrc");
        assert_eq!(safe_name("a\u{1b}b.txt"), "ab.txt");
        assert_eq!(safe_name(""), "download");
        assert_eq!(safe_name("C:\\x\\y.exe"), "y.exe");
        assert_eq!(safe_name("invoice\u{202e}fdp.exe"), "invoicefdp.exe");
        assert!(safe_name(&"é".repeat(300)).len() <= 200);
    }
}
