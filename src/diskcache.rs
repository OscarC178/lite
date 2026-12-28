//! Build 17: WebKit's disk cache, without the step that lets a large animated picture take
//! all the memory there is.
//!
//! The fault is in WebKitGTK (seen in 2.54.3). A body over one page of memory is saved as a
//! file of its own in `WebKitCache/Version N/Blobs`, and the page is then given that file in
//! place of the copy it holds. For an animated picture this makes a new decoder, while the
//! thread that decodes its frames keeps the old one; frames already shown are cleared in the
//! new decoder only, so every frame stays: 6.5 MB each at 1280 x 1280, over 1 GB in 3 s.
//!
//! When the file cannot be made WebKit keeps the body inside the cache's record instead: it
//! is cached all the same, and the page's copy is left alone. So `Blobs` is kept empty and
//! read-only. Records hold their own hard link to a body saved earlier, so emptying it loses
//! nothing. LITE_CACHE_SWAP=on: as WebKit comes.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// The cache version of the WebKit this was written with, for a profile with no cache yet.
/// Any other version is found once WebKit has made its folder (`keep`).
const VERSION: &str = "Version 17";

/// Set up the cache folder `cache` (as given to NetworkSession). Safe to call at any time.
pub fn prepare(cache: &Path) {
    let on = crate::tabs::setting("LITE_CACHE_SWAP", false);
    let top = cache.join("WebKitCache");
    if !on {
        let _ = fs::create_dir_all(top.join(VERSION).join("Blobs"));
    }
    for v in fs::read_dir(&top).into_iter().flatten().flatten() {
        let blobs = v.path().join("Blobs");
        // A real folder only, never through a link to somewhere else.
        let Ok(m) = fs::symlink_metadata(&blobs) else { continue };
        if !m.is_dir() || !v.file_name().to_string_lossy().starts_with("Version ") {
            continue;
        }
        let shut = m.permissions().mode() & 0o222 == 0;
        if on == !shut {
            continue;
        }
        if !on {
            for f in fs::read_dir(&blobs).into_iter().flatten().flatten() {
                if f.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    let _ = fs::remove_file(f.path());
                }
            }
        }
        if let Err(e) = fs::set_permissions(&blobs, fs::Permissions::from_mode(if on { 0o755 } else { 0o555 })) {
            eprintln!("lite: disk cache: {} not set: {e}", blobs.display());
        }
    }
}

/// `prepare` now and again once WebKit has made its folders (a newer WebKit: another version).
pub fn keep(cache: &str) {
    let p = std::path::PathBuf::from(cache);
    prepare(&p);
    for s in [2, 15] {
        let p = p.clone();
        gtk4::glib::timeout_add_local_once(std::time::Duration::from_secs(s), crate::control::g0("diskcache.rs keep", move || prepare(&p)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blobs_shut_and_records_kept() {
        let d = std::env::temp_dir().join(format!("lite-diskcache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        prepare(&d);
        let blobs = d.join("WebKitCache").join(VERSION).join("Blobs");
        assert!(fs::write(blobs.join("x"), "x").is_err(), "a new profile: nothing can be saved there");
        // A profile used before, with another version: a body and its record's link to it.
        let v = d.join("WebKitCache/Version 99");
        fs::create_dir_all(v.join("Blobs")).unwrap();
        fs::write(v.join("Blobs/A"), "body").unwrap();
        fs::hard_link(v.join("Blobs/A"), v.join("rec-blob")).unwrap();
        prepare(&d);
        assert!(!v.join("Blobs/A").exists() && fs::read(v.join("rec-blob")).unwrap() == b"body");
        assert!(fs::write(v.join("Blobs/B"), "x").is_err());
        prepare(&d);
        fs::remove_dir_all(&d).unwrap();
    }
}
