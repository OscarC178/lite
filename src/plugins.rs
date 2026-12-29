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

/// Built-in Cookie Banner Auto-Reject (#24). Runs in lite's isolated script world.
/// Clicks explicit reject/decline buttons on common CMPs (OneTrust, Cookiebot, Didomi,
/// Quantcast, Sourcepoint, Usercentrics) and disconnects its observer after 5 seconds.
const COOKIE_KILLER_JS: &str = r#"(function(){
  'use strict';
  if (window.__liteCookieKillerLoaded) return;
  window.__liteCookieKillerLoaded = true;
  if (!/^https?:$/i.test(location.protocol)) return;

  const REJECT_SELECTORS = [
    '#onetrust-reject-all-handler',
    '#CybotCookiebotDialogBodyButtonDecline',
    '#didomi-notice-disagree-button',
    '.qc-cmp2-summary-buttons button[mode="secondary"]',
    '[data-testid="uc-reject-all-button"]',
    'button[data-cookiefirst-action="reject"]',
    'button.js-reject-cookies',
  ];
  const CONTAINER_SELECTORS = [
    '#onetrust-consent-sdk',
    '#onetrust-banner-sdk',
    '#CybotCookiebotDialog',
    '#didomi-host',
    '#didomi-popup',
    '.qc-cmp2-container',
    '[id^="sp_message_container_"]',
    '#usercentrics-root',
    '#cookie-banner',
    '.cookie-consent-banner',
  ];
  const REJECT_RE = /^\s*(reject all cookies|decline all cookies|reject all|reject|decline all|decline|deny all|deny|only necessary|necessary only|only essential cookies|reject non-essential|refuse all|refuse|continue without accepting|no thanks,? reject)\s*$/i;

  const seen = new WeakSet();
  // Consent containers whose dismissal has been counted (one count per banner, whichever
  // pass dealt with it).
  const reported = new WeakSet();
  let counted = 0;

  // Mark every known consent container around `el` as counted (vendors nest them).
  function markBoxes(el) {
    for (const sel of CONTAINER_SELECTORS) {
      const box = el.closest(sel);
      if (box) reported.add(box);
    }
  }
  // Counted already: this container, one around it, or one inside it.
  function isReported(box) {
    if (reported.has(box)) return true;
    for (const sel of CONTAINER_SELECTORS) {
      const up = box.parentElement && box.parentElement.closest(sel);
      if (up && reported.has(up)) return true;
      for (const inner of box.querySelectorAll(sel)) if (reported.has(inner)) return true;
    }
    return false;
  }

  function reportCookie() {
    if (counted >= 10) return;
    counted += 1;
    try {
      if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.lite) {
        window.webkit.messageHandlers.lite.postMessage(JSON.stringify({ t: 'blocked', kind: 'cookies', n: 1 }));
      }
    } catch (_) {}
  }

  function isVisible(el) {
    if (!el || !el.isConnected) return false;
    const st = getComputedStyle(el);
    if (st.display === 'none' || st.visibility === 'hidden' || parseFloat(st.opacity) === 0) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  }

  function dismiss() {
    // 1. Exact vendor reject buttons first.
    for (const sel of REJECT_SELECTORS) {
      const btn = document.querySelector(sel);
      if (btn && !seen.has(btn) && isVisible(btn)) {
        seen.add(btn);
        try { btn.click(); } catch (_) {}
        markBoxes(btn);
        reportCookie();
      }
    }
    // 2. Known CMP containers: click matching reject button, else hide banner safely.
    for (const sel of CONTAINER_SELECTORS) {
      const boxes = document.querySelectorAll(sel);
      for (const box of boxes) {
        if (seen.has(box) || !isVisible(box)) continue;
        let clicked = false;
        const buttons = box.querySelectorAll('button, a[role="button"], input[type="button"]');
        for (const b of buttons) {
          const txt = (b.innerText || b.textContent || b.value || '').trim();
          if (REJECT_RE.test(txt) && isVisible(b)) {
            // Pass 1 may have pressed this very button while the banner is still
            // closing: no second press, but the left-over wrapper is still cleared below.
            if (!seen.has(b)) {
              seen.add(b);
              try { b.click(); } catch (_) {}
            }
            clicked = true;
            break;
          }
        }
        seen.add(box);
        if (!clicked) {
          box.style.setProperty('display', 'none', 'important');
        } else {
          // Ensure persistent overlay wrappers clear if the vendor JS leaves them behind.
          setTimeout(() => {
            try {
              if (box.isConnected && isVisible(box)) {
                box.style.setProperty('display', 'none', 'important');
              }
            } catch (_) {}
          }, 250);
        }
        if (!isReported(box)) reportCookie();
        reported.add(box);
      }
    }
    // 3. Explicit cookie-reject buttons anywhere on the page (e.g. Claude.ai uses no role="dialog").
    const EXACT_COOKIE_RE = /^\s*(reject all cookies|decline all cookies|only essential cookies|reject non-essential cookies?)\s*$/i;
    for (const b of document.querySelectorAll('button, a[role="button"], input[type="button"]')) {
      if (seen.has(b) || !isVisible(b)) continue;
      const txt = (b.innerText || b.textContent || b.value || '').trim();
      if (EXACT_COOKIE_RE.test(txt)) {
        seen.add(b);
        try { b.click(); } catch (_) {}
        reportCookie();
        return;
      }
    }
    // 4. Generic cookie dialogs: click ONLY an explicit reject button.
    const dialogs = document.querySelectorAll('[role="dialog"], [aria-modal="true"]');
    for (const dlg of dialogs) {
      if (seen.has(dlg) || !isVisible(dlg)) continue;
      const dtxt = (dlg.innerText || dlg.textContent || '').slice(0, 600).toLowerCase();
      if (!dtxt.includes('cookie')) continue;
      const buttons = dlg.querySelectorAll('button, a[role="button"], input[type="button"]');
      for (const b of buttons) {
        const txt = (b.innerText || b.textContent || b.value || '').trim();
        if (REJECT_RE.test(txt) && isVisible(b)) {
          seen.add(dlg);
          seen.add(b);
          try { b.click(); } catch (_) {}
          reportCookie();
          break;
        }
      }
    }
  }

  let timer = null;
  function schedule() {
    if (timer) return;
    timer = setTimeout(() => { timer = null; dismiss(); }, 80);
  }

  if (document.body) dismiss();
  else document.addEventListener('DOMContentLoaded', dismiss, { once: true });

  const obs = new MutationObserver(() => schedule());
  obs.observe(document.documentElement, { childList: true, subtree: true });
  // Cap observer lifetime at 5 seconds so long-lived apps stay light on CPU.
  setTimeout(() => { try { obs.disconnect(); } catch (_) {} }, 5000);
})();"#;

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
    pub cookie_killer: bool,
    pub disabled_user_plugins: Vec<String>,
}

impl Default for PluginsConfig {
    fn default() -> Self {
        Self {
            antislop: AntiSlopConfig::default(),
            cookie_killer: true,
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
    let cookie_killer = v.get("cookie_killer").and_then(|x| x.as_bool()).unwrap_or(true);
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
        cookie_killer,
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
        "cookie_killer": cfg.cookie_killer,
        "disabled_user_plugins": cfg.disabled_user_plugins,
    });
    let _ = crate::modes::write_private(&path, &val.to_string());
}

pub fn config() -> PluginsConfig {
    CONFIG.with(|c| c.borrow().clone())
}

pub fn set_cookie_killer_enabled(enabled: bool) {
    CONFIG.with(|c| {
        let mut cfg = c.borrow_mut();
        cfg.cookie_killer = enabled;
        save_config(&cfg);
    });    refresh_views();
}

pub fn set_antislop_enabled(enabled: bool) {
    CONFIG.with(|c| {
        let mut cfg = c.borrow_mut();
        cfg.antislop.enabled = enabled;
        save_config(&cfg);
    });    refresh_views();
}

pub fn set_antislop_threshold(threshold: u8) {
    CONFIG.with(|c| {
        let mut cfg = c.borrow_mut();
        cfg.antislop.threshold = threshold.clamp(1, 10);
        save_config(&cfg);
    });    refresh_views();
}

pub fn set_antislop_remove(remove: bool) {
    CONFIG.with(|c| {
        let mut cfg = c.borrow_mut();
        cfg.antislop.remove = remove;
        save_config(&cfg);
    });    refresh_views();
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
    });    refresh_views();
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
    let css_json = serde_json::to_string(ANTISLOP_CSS).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        r#"(function(){{
  'use strict';
  if (window.__liteAntiSlopLoaded) return;
  window.__liteAntiSlopLoaded = true;
  const _cfg = {settings};
  const _css = {css_json};
  function _injectStyle() {{
    if (document.getElementById('lite-antislop-style')) return;
    const st = document.createElement('style');
    st.id = 'lite-antislop-style';
    st.textContent = _css;
    (document.head || document.documentElement).appendChild(st);
  }}
  _injectStyle();
  if (!window.chrome) window.chrome = {{}};
  window.chrome.runtime = window.chrome.runtime || {{
    sendMessage: function(msg) {{
      try {{
        if (msg && msg.type === 'antislop:hide' && window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.lite) {{
          window.webkit.messageHandlers.lite.postMessage(JSON.stringify({{ t: 'blocked', kind: 'slop', n: 1 }}));
        }}
      }} catch (_) {{}}
    }},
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

/// Loaded source files for one user plugin, reused across views in a single refresh pass.
struct LoadedPlugin {
    id: String,
    matches: Vec<String>,
    run_at_start: bool,
    css: Vec<String>,
    js: Vec<String>,
}

fn load_user_plugin_sources(disabled: &[String]) -> Vec<LoadedPlugin> {
    list_user_plugins()
        .into_iter()
        .filter(|plugin| !disabled.iter().any(|d| d == &plugin.id))
        .map(|plugin| {
            let css = plugin
                .css
                .iter()
                .filter_map(|rel| safe_rel_path(&plugin.dir, rel))
                .filter_map(|full| std::fs::read_to_string(&full).ok())
                .collect();
            let js = plugin
                .js
                .iter()
                .filter_map(|rel| safe_rel_path(&plugin.dir, rel))
                .filter_map(|full| std::fs::read_to_string(&full).ok())
                .collect();
            LoadedPlugin {
                id: plugin.id,
                matches: plugin.matches,
                run_at_start: plugin.run_at_start,
                css,
                js,
            }
        })
        .collect()
}

/// What apply_to_ucm put into one view's content manager, stored on the manager itself so
/// closing or sleeping a tab immediately frees its script and stylesheet handles.
#[cfg(target_os = "linux")]
struct InstalledBundles {
    scripts: Vec<UserScript>,
    sheets: Vec<UserStyleSheet>,
}

#[cfg(target_os = "linux")]
const INSTALLED_DATA_KEY: &str = "lite-plugins-installed";

#[cfg(target_os = "linux")]
thread_local! {
    static INSTALLED: RefCell<Vec<gtk4::glib::WeakRef<UserContentManager>>> = const { RefCell::new(Vec::new()) };
}

/// A plugin setting changed: every open person's view gets its plugin scripts and style
/// sheets taken out and put in again from the settings as they are now. Turning Anti-Slop
/// off, on, or to another level then holds from the view's next load (the callers reload
/// the shown tab), with no need to make the tab again. Views that have gone are dropped.
/// macOS: WKUserContentController cannot remove one script, so a view there keeps what
/// it was made with until its tab is opened afresh.
pub fn refresh_views() {
    #[cfg(target_os = "linux")]
    {
        use gtk4::glib::object::ObjectExt;
        let old = INSTALLED.with(|i| std::mem::take(&mut *i.borrow_mut()));
        let cfg = config();
        let loaded = load_user_plugin_sources(&cfg.disabled_user_plugins);
        for weak in old {
            let Some(ucm) = weak.upgrade() else { continue };
            if let Some(prev) = unsafe { ucm.steal_data::<InstalledBundles>(INSTALLED_DATA_KEY) } {
                for sc in &prev.scripts {
                    ucm.remove_script(sc);
                }
                for sh in &prev.sheets {
                    ucm.remove_style_sheet(sh);
                }
            }
            apply_to_ucm_with(&ucm, true, Some(&loaded));
        }
    }
}

/// Inject enabled plugins (built-in Anti-Slop + user plugins) into a human tab's `UserContentManager`.
/// Agent tabs always pass `is_human = false` and stay completely untouched.
pub fn apply_to_ucm(ucm: &UserContentManager, is_human: bool) {
    apply_to_ucm_with(ucm, is_human, None);
}

fn apply_to_ucm_with(ucm: &UserContentManager, is_human: bool, preloaded: Option<&[LoadedPlugin]>) {
    if !is_human || crate::signed::agent_only() {
        return;
    }
    let cfg = config();
    // Everything added below goes through these two, which also remember it (Linux) for
    // refresh_views. A view with nothing installed is remembered too: a plugin turned on
    // later must reach it.
    let scripts: RefCell<Vec<UserScript>> = RefCell::new(Vec::new());
    let sheets: RefCell<Vec<UserStyleSheet>> = RefCell::new(Vec::new());
    let add_script = |sc: UserScript| {
        ucm.add_script(&sc);
        scripts.borrow_mut().push(sc);
    };
    let add_sheet = |sh: UserStyleSheet| {
        ucm.add_style_sheet(&sh);
        sheets.borrow_mut().push(sh);
    };

    // 1. Built-in Anti-Slop filter (isolated script world so pages cannot spoof metrics).
    if cfg.antislop.enabled {
        let pats = antislop_match_patterns();
        let allow: Vec<&str> = pats.iter().map(|s| s.as_str()).collect();
        add_sheet(UserStyleSheet::new(
            ANTISLOP_CSS,
            UserContentInjectedFrames::TopFrame,
            UserStyleLevel::Author,
            &allow,
            &[],
        ));
        let bundle = antislop_bundle(&cfg.antislop);
        add_script(UserScript::for_world(
            &bundle,
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::End,
            crate::tabs::WORLD,
            &allow,
            &[],
        ));
    }

    // 1b. Built-in Cookie Banner Auto-Reject (#24, isolated script world).
    if cfg.cookie_killer {
        add_script(UserScript::for_world(
            COOKIE_KILLER_JS,
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::End,
            crate::tabs::WORLD,
            &["http://*/*", "https://*/*"],
            &[],
        ));
    }

    // 2. Local user plugins in ~/.config/lite/plugins/ (reusing snapshot during refresh_views).
    let owned_plugins;
    let plugins = match preloaded {
        Some(p) => p,
        None => {
            owned_plugins = load_user_plugin_sources(&cfg.disabled_user_plugins);
            owned_plugins.as_slice()
        }
    };
    for plugin in plugins {
        if cfg.disabled_user_plugins.iter().any(|d| d == &plugin.id) {
            continue;
        }
        let allow: Vec<&str> = plugin.matches.iter().map(|s| s.as_str()).collect();
        for src in &plugin.css {
            add_sheet(UserStyleSheet::new(
                src,
                UserContentInjectedFrames::TopFrame,
                UserStyleLevel::User,
                &allow,
                &[],
            ));
        }
        let inj = if plugin.run_at_start {
            UserScriptInjectionTime::Start
        } else {
            UserScriptInjectionTime::End
        };
        for src in &plugin.js {
            add_script(UserScript::new(
                src,
                UserContentInjectedFrames::TopFrame,
                inj,
                &allow,
                &[],
            ));
        }
    }
    #[cfg(target_os = "linux")]
    {
        use gtk4::glib::object::ObjectExt;
        unsafe {
            ucm.set_data(
                INSTALLED_DATA_KEY,
                InstalledBundles {
                    scripts: scripts.into_inner(),
                    sheets: sheets.into_inner(),
                },
            );
        }
        INSTALLED.with(|i| {
            let mut i = i.borrow_mut();
            i.retain(|w| w.upgrade().is_some());
            i.push(ucm.downgrade());
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (scripts, sheets);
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
        assert!(config().cookie_killer);
        assert_eq!(config().antislop.threshold, 3);
        set_antislop_enabled(false);
        set_cookie_killer_enabled(false);
        set_antislop_threshold(5);
        set_user_plugin_enabled("demo", false);
        init(Some(&dir));
        let c = config();
        assert!(!c.antislop.enabled);
        assert!(!c.cookie_killer);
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
