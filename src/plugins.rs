//! Lightweight local plugin system (`~/.config/lite/plugins/`) and built-in Anti-Slop filter.
//!
//! Uses WebKit's `UserContentManager` (`UserScript` + `UserStyleSheet`) so plugins cost
//! almost zero extra RAM on both Linux (WebKitGTK) and macOS (`WKWebView`), with no
//! background service worker and no Chromium runtime.
//!
//! Human tabs only: plugins are never injected into agent sessions.

use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::{Component, Path, PathBuf};
use webkit6::{
    UserContentInjectedFrames, UserContentManager, UserScript, UserScriptInjectionTime,
    UserStyleLevel, UserStyleSheet,
};

const ANTISLOP_SIGNALS: &str = include_str!("plugins/antislop/signals.js");
const ANTISLOP_SITES: &str = include_str!("plugins/antislop/sites.js");
const ANTISLOP_CONTENT: &str = include_str!("plugins/antislop/content.js");
const ANTISLOP_CSS: &str = include_str!("plugins/antislop/content.css");

const ANTISLOP_MATCHES: &[&str] = &[
    "https://x.com/*",
    "https://*.x.com/*",
    "https://twitter.com/*",
    "https://*.twitter.com/*",
    "https://www.linkedin.com/*",
    "https://linkedin.com/*",
    "https://www.tiktok.com/*",
    "https://tiktok.com/*",
    "https://www.instagram.com/*",
    "https://instagram.com/*",
];

const MAX_PLUGIN_BYTES: u64 = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AntiSlopConfig {
    pub enabled: bool,
    pub threshold: u8,
    pub remove: bool,
}

impl Default for AntiSlopConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            threshold: 3,
            remove: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginsConfig {
    pub antislop: AntiSlopConfig,
    pub disabled_user_plugins: Vec<String>,
}

impl Default for PluginsConfig {
    fn default() -> Self {
        Self {
            antislop: AntiSlopConfig::default(),
            disabled_user_plugins: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserPlugin {
    pub id: String,
    pub name: String,
    pub dir: PathBuf,
    pub matches: Vec<String>,
    pub js: Vec<String>,
    pub css: Vec<String>,
    pub run_at_start: bool,
}

thread_local! {
    static CONFIG_FILE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static CONFIG: RefCell<PluginsConfig> = RefCell::new(PluginsConfig::default());
}

/// Load plugin settings from `<profile>/plugins.json` (in-memory defaults if `profile` is `None`).
pub fn init(profile: Option<&Path>) {
    let file = profile.map(|p| p.join("plugins.json"));
    let cfg = file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| parse_config(&s))
        .unwrap_or_default();
    CONFIG_FILE.with(|f| *f.borrow_mut() = file);
    CONFIG.with(|c| *c.borrow_mut() = cfg);
}

fn parse_config(text: &str) -> Option<PluginsConfig> {
    let v: Value = serde_json::from_str(text).ok()?;
    let a = v.get("antislop").unwrap_or(&Value::Null);
    let enabled = a.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true);
    let threshold = a
        .get("threshold")
        .and_then(|x| x.as_u64())
        .map(|n| n.clamp(1, 10) as u8)
        .unwrap_or(3);
    let remove = a.get("remove").and_then(|x| x.as_bool()).unwrap_or(false);
    let disabled_user_plugins = v
        .get("disabled_user_plugins")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    Some(PluginsConfig {
        antislop: AntiSlopConfig {
            enabled,
            threshold,
            remove,
        },
        disabled_user_plugins,
    })
}

fn save_config(cfg: &PluginsConfig) {
    let file = CONFIG_FILE.with(|f| f.borrow().clone());
    let Some(path) = file else { return };
    let val = json!({
        "antislop": {
            "enabled": cfg.antislop.enabled,
            "threshold": cfg.antislop.threshold,
            "remove": cfg.antislop.remove,
        },
        "disabled_user_plugins": cfg.disabled_user_plugins,
    });
    let _ = crate::modes::write_private(&path, &val.to_string());
}

pub fn config() -> PluginsConfig {
    CONFIG.with(|c| c.borrow().clone())
}

pub fn set_antislop_enabled(enabled: bool) {
    CONFIG.with(|c| {
        let mut cfg = c.borrow_mut();
        cfg.antislop.enabled = enabled;
        save_config(&cfg);
    });
}

pub fn set_antislop_threshold(threshold: u8) {
    CONFIG.with(|c| {
        let mut cfg = c.borrow_mut();
        cfg.antislop.threshold = threshold.clamp(1, 10);
        save_config(&cfg);
    });
}

pub fn is_user_plugin_enabled(id: &str) -> bool {
    CONFIG.with(|c| !c.borrow().disabled_user_plugins.iter().any(|d| d == id))
}

pub fn set_user_plugin_enabled(id: &str, enabled: bool) {
    CONFIG.with(|c| {
        let mut cfg = c.borrow_mut();
        cfg.disabled_user_plugins.retain(|d| d != id);
        if !enabled {
            cfg.disabled_user_plugins.push(id.to_string());
        }
        save_config(&cfg);
    });
}

pub fn user_plugins_dir() -> PathBuf {
    if !crate::signed::agent_only() {
        if let Ok(d) = std::env::var("LITE_PLUGINS_DIR") {
            let t = d.trim();
            if !t.is_empty() {
                return PathBuf::from(t);
            }
        }
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config/lite/plugins")
}

/// Only accept plain relative paths inside a plugin folder (reject absolute paths and `..`).
fn safe_rel_path(base: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel.trim());
    if rel.trim().is_empty() || p.is_absolute() {
        return None;
    }
    for c in p.components() {
        match c {
            Component::Normal(_) | Component::CurDir => {}
            _ => return None,
        }
    }
    let full = base.join(p);
    let meta = std::fs::metadata(&full).ok()?;
    if !meta.is_file() || meta.len() > MAX_PLUGIN_BYTES {
        return None;
    }
    Some(full)
}

fn parse_manifest(dir: &Path, text: &str) -> Option<UserPlugin> {
    let v: Value = serde_json::from_str(text).ok()?;
    let id = dir.file_name()?.to_string_lossy().into_owned();
    let name = v
        .get("name")
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| id.clone());
    let str_vec = |key: &str| -> Vec<String> {
        v.get(key)
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|i| i.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    };
    let matches = str_vec("matches");
    let js = str_vec("js");
    let css = str_vec("css");
    let run_at_start = v
        .get("run_at")
        .and_then(|x| x.as_str())
        .map(|s| s == "document_start")
        .unwrap_or(false);
    if js.is_empty() && css.is_empty() {
        return None;
    }
    Some(UserPlugin {
        id,
        name,
        dir: dir.to_path_buf(),
        matches,
        js,
        css,
        run_at_start,
    })
}

/// Discover valid local plugins under `~/.config/lite/plugins/` (or `LITE_PLUGINS_DIR`).
pub fn list_user_plugins() -> Vec<UserPlugin> {
    let dir = user_plugins_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else { return vec![] };
    let mut out = vec![];
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let manifest = p.join("manifest.json");
        let Ok(text) = std::fs::read_to_string(&manifest) else { continue };
        if let Some(plugin) = parse_manifest(&p, &text) {
            out.push(plugin);
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

fn antislop_match_patterns() -> Vec<String> {
    if !crate::signed::agent_only() {
        if let Ok(extra) = std::env::var("LITE_ANTISLOP_MATCHES") {
            let mut list: Vec<String> = ANTISLOP_MATCHES.iter().map(|s| (*s).to_string()).collect();
            for pat in extra.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                list.push(pat.to_string());
            }
            return list;
        }
    }
    ANTISLOP_MATCHES.iter().map(|s| (*s).to_string()).collect()
}

/// Build the self-contained Anti-Slop JS bundle with a zero-telemetry `chrome` shim.
pub fn antislop_bundle(cfg: &AntiSlopConfig) -> String {
    let mode = if cfg.remove { "remove" } else { "collapse" };
    let settings = json!({
        "enabled": cfg.enabled,
        "threshold": cfg.threshold.clamp(1, 10),
        "mode": mode,
        "labels": true,
        "signals": {},
        "sites": { "x": true, "linkedin": true, "tiktok": true, "instagram": true },
        "peek": true,
        "keywords": [],
        "telemetry": false,
    });
    // Allow local fixture testing when LITE_ANTISLOP_MATCHES is explicitly configured.
    let local_shim = if !crate::signed::agent_only() && std::env::var_os("LITE_ANTISLOP_MATCHES").is_some() {
        r#"
  if (self.AntiSlopSites && typeof self.AntiSlopSites.siteFor === 'function') {
    const _origSiteFor = self.AntiSlopSites.siteFor.bind(self.AntiSlopSites);
    self.AntiSlopSites.siteFor = function (host) {
      const found = _origSiteFor(host);
      if (found) return found;
      if (host === '127.0.0.1' || host === 'localhost') return _origSiteFor('x.com');
      return null;
    };
  }
"#
    } else {
        ""
    };
    format!(
        r#"(function(){{
  'use strict';
  if (window.__liteAntiSlopLoaded) return;
  window.__liteAntiSlopLoaded = true;
  const _cfg = {settings};
  if (!window.chrome) window.chrome = {{}};
  window.chrome.runtime = window.chrome.runtime || {{
    sendMessage: function() {{}},
    onMessage: {{ addListener: function() {{}} }},
  }};
  window.chrome.storage = window.chrome.storage || {{
    sync: {{
      get: function(defaults, cb) {{
        const out = Object.assign({{}}, defaults || {{}}, _cfg);
        if (typeof cb === 'function') cb(out);
      }}
    }},
    onChanged: {{ addListener: function() {{}} }},
  }};
}})();
{ANTISLOP_SIGNALS}
{ANTISLOP_SITES}
(function(){{
{local_shim}
}})();
{ANTISLOP_CONTENT}
"#
    )
}

/// True if `url` is a feed site covered by Anti-Slop (used to decide whether to reload after toggling).
pub fn is_antislop_url(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    u.contains("://x.com")
        || u.contains(".x.com")
        || u.contains("://twitter.com")
        || u.contains("://linkedin.com")
        || u.contains("://www.linkedin.com")
        || u.contains("://tiktok.com")
        || u.contains("://www.tiktok.com")
        || u.contains("://instagram.com")
        || u.contains("://www.instagram.com")
        || (!crate::signed::agent_only()
            && std::env::var_os("LITE_ANTISLOP_MATCHES").is_some()
            && u.starts_with("http://127.0.0.1:"))
}

/// Inject enabled plugins (built-in Anti-Slop + user plugins) into a human tab's `UserContentManager`.
/// Agent tabs always pass `is_human = false` and stay completely untouched.
pub fn apply_to_ucm(ucm: &UserContentManager, is_human: bool) {
    if !is_human || crate::signed::agent_only() {
        return;
    }
    let cfg = config();

    // 1. Built-in Anti-Slop filter.
    if cfg.antislop.enabled {
        let pats = antislop_match_patterns();
        let allow: Vec<&str> = pats.iter().map(|s| s.as_str()).collect();
        ucm.add_style_sheet(&UserStyleSheet::new(
            ANTISLOP_CSS,
            UserContentInjectedFrames::TopFrame,
            UserStyleLevel::User,
            &allow,
            &[],
        ));
        let bundle = antislop_bundle(&cfg.antislop);
        ucm.add_script(&UserScript::new(
            &bundle,
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::End,
            &allow,
            &[],
        ));
    }

    // 2. Local user plugins in ~/.config/lite/plugins/.
    for plugin in list_user_plugins() {
        if cfg.disabled_user_plugins.iter().any(|d| d == &plugin.id) {
            continue;
        }
        let allow: Vec<&str> = plugin.matches.iter().map(|s| s.as_str()).collect();
        for css_rel in &plugin.css {
            if let Some(full) = safe_rel_path(&plugin.dir, css_rel) {
                if let Ok(src) = std::fs::read_to_string(&full) {
                    ucm.add_style_sheet(&UserStyleSheet::new(
                        &src,
                        UserContentInjectedFrames::TopFrame,
                        UserStyleLevel::User,
                        &allow,
                        &[],
                    ));
                }
            }
        }
        let inj = if plugin.run_at_start {
            UserScriptInjectionTime::Start
        } else {
            UserScriptInjectionTime::End
        };
        for js_rel in &plugin.js {
            if let Some(full) = safe_rel_path(&plugin.dir, js_rel) {
                if let Ok(src) = std::fs::read_to_string(&full) {
                    ucm.add_script(&UserScript::new(
                        &src,
                        UserContentInjectedFrames::TopFrame,
                        inj,
                        &allow,
                        &[],
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip() {
        let dir = std::env::temp_dir().join(format!("lite-plugcfg-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        init(Some(&dir));
        assert!(config().antislop.enabled);
        assert_eq!(config().antislop.threshold, 3);
        set_antislop_enabled(false);
        set_antislop_threshold(5);
        set_user_plugin_enabled("demo", false);
        init(Some(&dir));
        let c = config();
        assert!(!c.antislop.enabled);
        assert_eq!(c.antislop.threshold, 5);
        assert!(!is_user_plugin_enabled("demo"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manifest_and_path_traversal_guard() {
        let dir = std::env::temp_dir().join(format!("lite-plugdir-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let ok_file = dir.join("content.js");
        std::fs::write(&ok_file, "console.log('ok');").unwrap();

        let m = parse_manifest(
            &dir,
            r#"{"name":"Test Plugin","matches":["https://example.org/*"],"js":["content.js","../evil.js"]}"#,
        )
        .expect("valid manifest");
        assert_eq!(m.name, "Test Plugin");
        assert_eq!(m.matches, vec!["https://example.org/*"]);
        assert!(safe_rel_path(&dir, "content.js").is_some());
        assert!(safe_rel_path(&dir, "../evil.js").is_none());
        assert!(safe_rel_path(&dir, "/etc/passwd").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn antislop_shim_has_zero_telemetry() {
        let bundle = antislop_bundle(&AntiSlopConfig {
            enabled: true,
            threshold: 2,
            remove: false,
        });
        assert!(bundle.contains("\"telemetry\":false"), "telemetry must be false");
        assert!(bundle.contains("\"threshold\":2"));
        assert!(bundle.contains("AntiSlopSignals"));
        assert!(bundle.contains("AntiSlopSites"));
    }
}
