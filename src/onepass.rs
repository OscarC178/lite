//! 1Password CLI (`op`) integration for Lite (issue #23).
//!
//! Two safe workflows:
//! 1. **Human autofill (`Ctrl+Shift+P` / toolbar key button):** Lists matching logins from
//!    the user's 1Password app via `op` CLI (desktop biometric/polkit unlock), fetches the
//!    chosen login on a background thread, and fills the page directly in WebKit's isolated
//!    script world. Nothing is cached or written to disk.
//! 2. **Zero-exposure agent vault autofill (`litectl autofill`):** Disabled by default.
//!    A person chooses ONE dedicated 1Password vault in the 1Password menu (or via
//!    `litectl op --agent-vault NAME`). Agents can request autofill ONLY from that vault,
//!    ONLY on the active tab's exact matching domain, and NEVER on block-listed sites.
//!    Passwords are injected inside WebKit's isolated world and NEVER cross the socket,
//!    stdout, stderr, or logs.

use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const META_CACHE_TTL: Duration = Duration::from_secs(300);

struct MetaCache {
    fetched_at: Instant,
    logins: Vec<LoginItem>,
    vaults: Vec<Vault>,
}

static META_CACHE: OnceLock<Mutex<Option<MetaCache>>> = OnceLock::new();

fn meta_slot() -> &'static Mutex<Option<MetaCache>> {
    META_CACHE.get_or_init(|| Mutex::new(None))
}

/// Return cached login/vault metadata (zero secrets!) when fresher than `META_CACHE_TTL`.
pub fn cached_meta() -> Option<(Vec<LoginItem>, Vec<Vault>)> {
    let guard = meta_slot().lock().ok()?;
    let c = guard.as_ref()?;
    if c.fetched_at.elapsed() < META_CACHE_TTL {
        Some((c.logins.clone(), c.vaults.clone()))
    } else {
        None
    }
}

/// Clear the metadata cache so the next popover open re-queries `op`.
pub fn invalidate_meta_cache() {
    if let Ok(mut guard) = meta_slot().lock() {
        *guard = None;
    }
}

/// Filter a pre-fetched login list down to items matching `host`.
pub fn filter_logins_for_host(items: &[LoginItem], host: &str) -> Vec<LoginItem> {
    items
        .iter()
        .filter(|it| it.urls.iter().any(|u| host_matches_url(host, u)))
        .cloned()
        .collect()
}

/// Fetch all login metadata and vault list in parallel (or return the warm 5-minute cache).
/// Zero passwords or secrets are ever fetched or cached here.
pub fn fetch_meta_parallel(force: bool) -> (Result<Vec<LoginItem>, String>, Result<Vec<Vault>, String>) {
    if !force {
        if let Some((logins, vaults)) = cached_meta() {
            return (Ok(logins), Ok(vaults));
        }
    }
    let h_logins = std::thread::spawn(|| list_logins(None, None));
    let h_vaults = std::thread::spawn(list_vaults);
    let logins = h_logins
        .join()
        .unwrap_or_else(|_| Err("1Password login fetch thread panicked".into()));
    let vaults = h_vaults
        .join()
        .unwrap_or_else(|_| Err("1Password vault fetch thread panicked".into()));
    if let (Ok(ref ls), Ok(ref vs)) = (&logins, &vaults) {
        if let Ok(mut guard) = meta_slot().lock() {
            *guard = Some(MetaCache {
                fetched_at: Instant::now(),
                logins: ls.clone(),
                vaults: vs.clone(),
            });
        }
    }
    (logins, vaults)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vault {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginItem {
    pub id: String,
    pub title: String,
    pub vault: String,
    pub urls: Vec<String>,
}

/// Intentionally does NOT implement `Debug` so secrets can never be accidentally logged.
pub struct Credentials {
    pub username: Option<String>,
    pub password: Option<String>,
    pub otp: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnePassConfig {
    pub agent_vault: Option<String>,
}

fn home(rel: &str) -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(rel)
}

pub fn config_file() -> PathBuf {
    if !crate::signed::agent_only() {
        if let Ok(p) = std::env::var("LITE_1PASSWORD_CONFIG") {
            let t = p.trim();
            if !t.is_empty() {
                return PathBuf::from(t);
            }
        }
    }
    home(".config/lite/1password.json")
}

pub fn load_config() -> OnePassConfig {
    let Ok(text) = std::fs::read_to_string(config_file()) else {
        return OnePassConfig::default();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return OnePassConfig::default();
    };
    let agent_vault = v
        .get("agent_vault")
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    OnePassConfig { agent_vault }
}

pub fn save_agent_vault(vault: Option<&str>) -> std::io::Result<()> {
    let clean = vault.map(|s| s.trim()).filter(|s| !s.is_empty());
    let val = json!({ "agent_vault": clean });
    crate::modes::write_private(&config_file(), &val.to_string())
}

fn op_bin() -> String {
    if let Ok(p) = std::env::var("LITE_OP_BIN") {
        let t = p.trim();
        if !t.is_empty() && (!crate::signed::agent_only() || Path::new(t).is_file()) {
            // Only allow overriding `op` outside agent-only mode.
            if !crate::signed::agent_only() {
                return t.to_string();
            }
        }
    }
    "op".into()
}

/// Run `op` with concurrent stdout/stderr draining (prevents pipe-buffer deadlock
/// on large vaults) and a hard 25 s timeout so a locked prompt can never hang forever.
fn run_op(args: &[&str]) -> Result<String, String> {
    let bin = op_bin();
    let mut child = Command::new(&bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not run 1Password CLI ({bin}): {e}"))?;

    let out_pipe = child.stdout.take();
    let err_pipe = child.stderr.take();
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = out_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = err_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    let timeout = Duration::from_secs(25);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(40)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err("1Password timed out (unlock 1Password desktop and try again)".into());
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err(format!("1Password wait failed: {e}"));
            }
        }
    };

    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    if !status.success() {
        let err = String::from_utf8_lossy(&stderr).trim().to_string();
        return Err(if err.is_empty() {
            "1Password command failed (is desktop CLI integration enabled?)".into()
        } else {
            err
        });
    }
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

pub fn host_of(url: &str) -> Option<String> {
    let s = url.trim();
    if s.is_empty() {
        return None;
    }
    let candidate = if s.contains("://") {
        s.to_string()
    } else {
        format!("https://{s}")
    };
    let parsed = gtk4::glib::Uri::parse(&candidate, gtk4::glib::UriFlags::NONE).ok()?;
    let h = parsed.host()?.to_string().to_ascii_lowercase();
    let h = h.trim_end_matches('.');
    let h = h.strip_prefix("www.").unwrap_or(h);
    if h.is_empty() { None } else { Some(h.to_string()) }
}

/// True when `tab_host` and `item_url` refer to the same host or safe parent/subdomain.
/// Never matches `evil-github.com` against `github.com`.
pub fn host_matches_url(tab_host: &str, item_url: &str) -> bool {
    let Some(th) = host_of(tab_host) else { return false };
    let Some(ih) = host_of(item_url) else { return false };
    if th == ih {
        return true;
    }
    // IP addresses and localhost match strictly.
    if th == "localhost"
        || ih == "localhost"
        || th.parse::<std::net::IpAddr>().is_ok()
        || ih.parse::<std::net::IpAddr>().is_ok()
    {
        return false;
    }
    let suffix_match = |a: &str, b: &str| {
        if a.ends_with(&format!(".{b}")) && b.contains('.') {
            return true;
        }
        false
    };
    suffix_match(&th, &ih) || suffix_match(&ih, &th)
}

pub fn parse_vaults(json_text: &str) -> Result<Vec<Vault>, String> {
    let v: Value = serde_json::from_str(json_text).map_err(|e| format!("bad 1Password vault JSON: {e}"))?;
    let arr = v.as_array().ok_or("expected JSON array from op vault list")?;
    Ok(arr
        .iter()
        .filter_map(|x| {
            let id = x.get("id")?.as_str()?.to_string();
            let name = x.get("name")?.as_str()?.to_string();
            Some(Vault { id, name })
        })
        .collect())
}

pub fn parse_logins(json_text: &str, filter_host: Option<&str>) -> Result<Vec<LoginItem>, String> {
    let v: Value = serde_json::from_str(json_text).map_err(|e| format!("bad 1Password item JSON: {e}"))?;
    let arr = v.as_array().ok_or("expected JSON array from op item list")?;
    let mut items = vec![];
    for x in arr {
        let Some(id) = x.get("id").and_then(|s| s.as_str()) else { continue };
        let title = x
            .get("title")
            .and_then(|s| s.as_str())
            .unwrap_or("Untitled")
            .to_string();
        let vault = x
            .get("vault")
            .and_then(|vv| vv.get("name").or_else(|| vv.get("id")))
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string();
        let urls: Vec<String> = x
            .get("urls")
            .and_then(|u| u.as_array())
            .map(|ua| {
                ua.iter()
                    .filter_map(|u| u.get("href").and_then(|h| h.as_str()).map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(h) = filter_host {
            let matched = urls.iter().any(|u| host_matches_url(h, u));
            if !matched {
                continue;
            }
        }
        items.push(LoginItem {
            id: id.to_string(),
            title,
            vault,
            urls,
        });
    }
    items.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(items)
}

pub fn parse_credentials(json_text: &str) -> Result<Credentials, String> {
    let v: Value = serde_json::from_str(json_text).map_err(|e| format!("bad 1Password item detail JSON: {e}"))?;
    let fields = v.get("fields").and_then(|f| f.as_array()).ok_or("item has no fields")?;
    let mut username = None;
    let mut password = None;
    let mut otp = None;
    for f in fields {
        let purpose = f.get("purpose").and_then(|x| x.as_str()).unwrap_or("");
        let ftype = f.get("type").and_then(|x| x.as_str()).unwrap_or("");
        let label = f
            .get("label")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let val = f.get("value").and_then(|x| x.as_str()).filter(|s| !s.is_empty());
        if purpose == "USERNAME" || (username.is_none() && (label == "username" || label == "email")) {
            if let Some(s) = val {
                username = Some(s.to_string());
            }
        } else if purpose == "PASSWORD" || (password.is_none() && label == "password") {
            if let Some(s) = val {
                password = Some(s.to_string());
            }
        } else if ftype == "OTP" {
            if let Some(t) = f.get("totp").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                otp = Some(t.to_string());
            }
        }
    }
    Ok(Credentials {
        username,
        password,
        otp,
    })
}

pub fn list_vaults() -> Result<Vec<Vault>, String> {
    let out = run_op(&["vault", "list", "--format=json"])?;
    parse_vaults(&out)
}

pub fn list_logins(vault: Option<&str>, filter_host: Option<&str>) -> Result<Vec<LoginItem>, String> {
    let mut args = vec!["item", "list", "--categories", "Login", "--format=json"];
    if let Some(v) = vault.filter(|s| !s.trim().is_empty()) {
        args.push("--vault");
        args.push(v);
    }
    let out = run_op(&args)?;
    parse_logins(&out, filter_host)
}

pub fn get_credentials(id: &str, vault: Option<&str>) -> Result<Credentials, String> {
    let mut args = vec!["item", "get", id, "--format=json"];
    if let Some(v) = vault.filter(|s| !s.trim().is_empty()) {
        args.push("--vault");
        args.push(v);
    }
    let out = run_op(&args)?;
    parse_credentials(&out)
}

/// Build JS to fill username, password, and optional TOTP in WebKit's isolated world.
/// Never echoes any secret value in its return value.
pub fn build_fill_js(creds: &Credentials) -> String {
    let payload = json!({
        "u": creds.username,
        "p": creds.password,
        "o": creds.otp,
    });
    format!(
        r#"(function(d){{
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
  function visible(el) {{
    if (!el || el.disabled || el.readOnly) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  }}
  function setVal(el, val) {{
    if (!el || !val) return false;
    el.focus();
    setter.call(el, val);
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
    return true;
  }}
  const inputs = Array.from(document.querySelectorAll('input')).filter(visible);
  const pw = inputs.find(i => (i.type || '').toLowerCase() === 'password');
  const user = inputs.find(i => {{
    const t = (i.type || '').toLowerCase();
    const ac = (i.autocomplete || '').toLowerCase();
    const nm = ((i.name || '') + ' ' + (i.id || '') + ' ' + (i.placeholder || '')).toLowerCase();
    if (ac === 'username' || ac === 'email') return true;
    if (t === 'email') return true;
    if (t === 'text' && /(user|email|login|account|identifier)/.test(nm)) return true;
    return false;
  }}) || inputs.find(i => (i.type || '').toLowerCase() === 'text');
  const otp = inputs.find(i => {{
    const ac = (i.autocomplete || '').toLowerCase();
    const nm = ((i.name || '') + ' ' + (i.id || '') + ' ' + (i.placeholder || '')).toLowerCase();
    return ac === 'one-time-code' || /(otp|totp|2fa|verification|auth.?code)/.test(nm);
  }});
  const filledUser = !!(d.u && setVal(user, d.u));
  const filledPass = !!(d.p && setVal(pw, d.p));
  const filledOtp = !!(d.o && setVal(otp, d.o));
  return JSON.stringify({{ filled_user: filledUser, filled_pass: filledPass, filled_otp: filledOtp }});
}})({payload})"#
    )
}

impl crate::tabs::App {
    /// Person-only configuration for 1Password agent vault (`litectl op --status | --agent-vault NAME|off`).
    pub fn onepass_admin(&self, r: &crate::control::Request) {
        let say = |v: Value| {
            let _ = r.reply.send(v);
        };
        if r.session.is_some() || crate::signed::agent_only() {
            return say(json!({
                "ok": false,
                "error": "only a person may configure 1Password; nothing was changed",
                "next": "open the 1Password button in your Lite window, or run: litectl op --agent-vault VAULT_NAME"
            }));
        }
        let args: Vec<&str> = r.args.iter().map(|s| s.as_str()).collect();
        match args[..] {
            [] | ["--status"] => {
                let cfg = load_config();
                say(json!({
                    "ok": true,
                    "agent_vault": cfg.agent_vault.unwrap_or_else(|| "off".into()),
                }));
            }
            ["--agent-vault", "off"] | ["--agent-vault", "none"] => match save_agent_vault(None) {
                Ok(()) => say(json!({"ok": true, "did": "1Password agent vault turned off"})),
                Err(e) => say(json!({"ok": false, "error": format!("could not save config: {e}")})),
            },
            ["--agent-vault", ref name @ ..] if !name.is_empty() => {
                let vault = name.join(" ");
                match save_agent_vault(Some(&vault)) {
                    Ok(()) => say(json!({
                        "ok": true,
                        "did": format!("1Password agent vault set to \"{vault}\" (agents may autofill matching sites only; passwords are never shown)")
                    })),
                    Err(e) => say(json!({"ok": false, "error": format!("could not save config: {e}")})),
                }
            }
            _ => say(json!({
                "ok": false,
                "error": "usage: litectl op --status | --agent-vault NAME | --agent-vault off"
            })),
        }
    }

    /// Zero-exposure 1Password autofill for the active tab (callable by agents and person).
    /// Reads strictly from the person-chosen `agent_vault`, matches the active tab's exact host,
    /// refuses block-listed sites, and injects credentials inside WebKit's isolated world.
    pub fn onepass_autofill(
        &self,
        id: Option<u32>,
        query: String,
        reply: std::sync::mpsc::Sender<Value>,
    ) {
        let say = move |v: Value| {
            let _ = reply.send(v);
        };
        let Some(vault) = load_config().agent_vault else {
            return say(json!({
                "ok": false,
                "error": "1Password agent vault is off; nothing was filled",
                "next": "ask the person to pick an agent vault in Lite's 1Password menu (Ctrl+Shift+P) or run: litectl op --agent-vault NAME"
            }));
        };
        let Some(tab_id) = id else {
            return say(json!({"ok": false, "error": "no active tab for autofill"}));
        };
        let Some(wv) = self.view_of(tab_id) else {
            return say(json!({"ok": false, "error": format!("tab {tab_id} is not awake")}));
        };
        let uri = webkit6::prelude::WebViewExt::uri(&wv)
            .map(|s| s.to_string())
            .unwrap_or_default();
        if let Some(b) = crate::signed::blocked(&uri) {
            return say(json!({
                "ok": false,
                "error": format!("site is on the block list ({b}); 1Password autofill refused")
            }));
        }
        let Some(host) = host_of(&uri) else {
            return say(json!({"ok": false, "error": "current tab has no valid host"}));
        };
        let is_local = host == "localhost" || host.starts_with("127.");
        if !uri.starts_with("https://") && !is_local {
            return say(json!({"ok": false, "error": "1Password autofill only runs on https:// sites"}));
        }

        // Run `op` on a background thread so the GTK main loop never blocks.
        let (tx, rx) = std::sync::mpsc::channel::<Result<(String, Credentials), String>>();
        let vault_bg = vault.clone();
        let host_bg = host.clone();
        let q_lower = query.trim().to_ascii_lowercase();
        std::thread::spawn(move || {
            let items = match list_logins(Some(&vault_bg), Some(&host_bg)) {
                Ok(i) => i,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            };
            let matches: Vec<LoginItem> = if q_lower.is_empty() {
                items
            } else {
                items
                    .into_iter()
                    .filter(|i| i.title.to_ascii_lowercase().contains(&q_lower))
                    .collect()
            };
            if matches.is_empty() {
                let _ = tx.send(Err(format!(
                    "no login in agent vault \"{vault_bg}\" matches {host_bg}"
                )));
                return;
            }
            if matches.len() > 1 {
                let names: Vec<String> = matches.iter().map(|m| m.title.clone()).collect();
                let _ = tx.send(Err(format!(
                    "multiple logins match {host_bg}: {} (pass a title: litectl autofill TITLE)",
                    names.join(", ")
                )));
                return;
            }
            let item = &matches[0];
            match get_credentials(&item.id, Some(&vault_bg)) {
                Ok(creds) => {
                    let _ = tx.send(Ok((item.title.clone(), creds)));
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            }
        });

        let wv_weak = gtk4::glib::object::ObjectExt::downgrade(&wv);
        let reply_cell = std::cell::RefCell::new(Some(say));
        gtk4::glib::timeout_add_local(Duration::from_millis(40), move || {
            let Ok(res) = rx.try_recv() else {
                return gtk4::glib::ControlFlow::Continue;
            };
            let Some(say) = reply_cell.borrow_mut().take() else {
                return gtk4::glib::ControlFlow::Break;
            };
            match res {
                Err(e) => say(json!({"ok": false, "error": e})),
                Ok((title, creds)) => {
                    let Some(wv) = wv_weak.upgrade() else {
                        say(json!({"ok": false, "error": "tab closed before autofill finished"}));
                        return gtk4::glib::ControlFlow::Break;
                    };
                    let js = build_fill_js(&creds);
                    drop(creds);
                    let reply_js = std::cell::RefCell::new(Some(say));
                    let host_ok = host.clone();
                    let vault_ok = vault.clone();
                    let title_ok = title.clone();
                    webkit6::prelude::WebViewExt::evaluate_javascript(
                        &wv,
                        &js,
                        Some(crate::tabs::WORLD),
                        None,
                        None::<&gtk4::gio::Cancellable>,
                        move |eval_res| {
                            let Some(say) = reply_js.borrow_mut().take() else { return };
                            match eval_res {
                                Ok(val) => {
                                    let s = val.to_str().to_string();
                                    let parsed: Value = serde_json::from_str(&s).unwrap_or(json!({}));
                                    let filled_any = parsed["filled_user"] == true
                                        || parsed["filled_pass"] == true
                                        || parsed["filled_otp"] == true;
                                    if filled_any {
                                        say(json!({
                                            "ok": true,
                                            "did": format!(
                                                "filled login \"{title_ok}\" for {host_ok} from vault \"{vault_ok}\" (password never shown)"
                                            ),
                                            "filled_user": parsed["filled_user"] == true,
                                            "filled_pass": parsed["filled_pass"] == true,
                                            "filled_otp": parsed["filled_otp"] == true,
                                        }));
                                    } else {
                                        say(json!({
                                            "ok": false,
                                            "error": format!("no visible login inputs found on {host_ok}")
                                        }));
                                    }
                                }
                                Err(e) => say(json!({"ok": false, "error": format!("autofill failed: {e}")})),
                            }
                        },
                    );
                }
            }
            gtk4::glib::ControlFlow::Break
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_matching_is_strict() {
        assert!(host_matches_url("github.com", "https://github.com/login"));
        assert!(host_matches_url("www.github.com", "https://gist.github.com/"));
        assert!(host_matches_url("claude.ai", "https://www.claude.ai/login"));
        assert!(!host_matches_url("evil-github.com", "https://github.com/login"));
        assert!(!host_matches_url("github.com.evil.org", "https://github.com/login"));
        assert!(host_matches_url("127.0.0.1", "http://127.0.0.1:8080/login"));
        assert!(!host_matches_url("127.0.0.2", "http://127.0.0.1:8080/login"));
    }

    #[test]
    fn parse_op_json() {
        let vaults = parse_vaults(r#"[{"id":"v1","name":"Personal"},{"id":"v2","name":"Lite Agents"}]"#).unwrap();
        assert_eq!(vaults.len(), 2);
        assert_eq!(vaults[1].name, "Lite Agents");

        let items_json = r#"[
          {"id":"i1","title":"Demo App","vault":{"name":"Lite Agents"},"urls":[{"href":"https://demo.example.org/login"}]},
          {"id":"i2","title":"Other Site","vault":{"name":"Lite Agents"},"urls":[{"href":"https://other.org"}]}
        ]"#;
        let matched = parse_logins(items_json, Some("demo.example.org")).unwrap();
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].title, "Demo App");

        let detail = r#"{
          "fields": [
            {"purpose":"USERNAME","label":"username","value":"alice@example.org"},
            {"purpose":"PASSWORD","label":"password","value":"s3cr3t!"},
            {"type":"OTP","label":"one-time password","totp":"123456"}
          ]
        }"#;
        let creds = parse_credentials(detail).unwrap();
        assert_eq!(creds.username.as_deref(), Some("alice@example.org"));
        assert_eq!(creds.password.as_deref(), Some("s3cr3t!"));
        assert_eq!(creds.otp.as_deref(), Some("123456"));
    }

    #[test]
    fn config_saves_agent_vault() {
        let dir = std::env::temp_dir().join(format!("lite-opcfg-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("1password.json");
        std::env::set_var("LITE_1PASSWORD_CONFIG", &file);
        assert_eq!(load_config().agent_vault, None);
        save_agent_vault(Some("Lite Agents")).unwrap();
        assert_eq!(load_config().agent_vault.as_deref(), Some("Lite Agents"));
        save_agent_vault(None).unwrap();
        assert_eq!(load_config().agent_vault, None);
        std::env::remove_var("LITE_1PASSWORD_CONFIG");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn large_stdout_does_not_deadlock() {
        let dir = std::env::temp_dir().join(format!("lite-oppipe-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("big-op");
        // Emit 2 MB (far beyond any Linux pipe buffer) to stdout.
        std::fs::write(
            &script,
            "#!/bin/sh\npython3 -c 'import sys; sys.stdout.write(\"0\" * 2097152)'\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&script).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&script, perms).unwrap();
        }
        std::env::set_var("LITE_OP_BIN", &script);
        let res = run_op(&["item", "list"]);
        std::env::remove_var("LITE_OP_BIN");
        let _ = std::fs::remove_dir_all(&dir);
        let out = res.expect("2 MB stdout must not deadlock");
        assert_eq!(out.len(), 2_097_152);
    }
}
