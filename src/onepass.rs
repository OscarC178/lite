//! 1Password CLI (`op`) integration for Lite (issue #23).
//!
//! Streamlined, zero-local-secrets design:
//! 1. **Persistent PTY session (`OpPtySession`, Linux):** Spawns one long-lived `/bin/sh`
//!    session leader attached to a real controlling PTY (`/dev/pts/N`) so 1Password
//!    Desktop's CLI App Integration recognises every `op` call as the same authorized
//!    terminal session instead of prompting on every single click.
//! 2. **Single-call metadata cache (15 min TTL, zero passwords):** Derives vaults from
//!    `op item list --categories Login` instead of firing two parallel `op` calls.
//! 3. **Chromium-like inline dropdown (`src/onepass_inline.js`):** Runs strictly inside
//!    WebKit's isolated script world (`WORLD`) on human tabs only, never agent sessions.
//! 4. **Zero-exposure agent vault autofill (`litectl autofill`):** Disabled by default.
//!    A person picks ONE dedicated vault; agents can autofill matching domains only,
//!    never see passwords, and never access block-listed sites.

use serde_json::{json, Value};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Inline Chromium-like autofill UI injected into WebKit's isolated world on human tabs.
pub const INLINE_JS: &str = include_str!("onepass_inline.js");

const META_CACHE_TTL: Duration = Duration::from_secs(900);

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

/// Clear the metadata cache so the next open re-queries `op`.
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

/// Derive a sorted unique vault list from already-fetched login items (zero extra `op` calls).
fn vaults_from_logins(items: &[LoginItem]) -> Vec<Vault> {
    let mut seen = std::collections::BTreeSet::<String>::new();
    let mut out = Vec::new();
    for it in items {
        let name = it.vault.trim();
        if !name.is_empty() && seen.insert(name.to_string()) {
            out.push(Vault {
                id: name.to_string(),
                name: name.to_string(),
            });
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// Fetch login metadata in ONE `op item list` call (or return the warm 15-minute cache).
/// Deduplicates concurrent calls via `FETCH_LOCK` so simultaneous focuses never stack
/// duplicate `op` prompts. Only runs `op vault list` when `include_all_vaults` is explicitly
/// requested (e.g. to show an empty vault with zero logins). Zero passwords are ever cached.
pub fn fetch_meta(force: bool, include_all_vaults: bool) -> (Result<Vec<LoginItem>, String>, Result<Vec<Vault>, String>) {
    static FETCH_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let _fetch_guard = FETCH_LOCK.get_or_init(|| Mutex::new(())).lock();
    if !force && !include_all_vaults {
        if let Some((logins, vaults)) = cached_meta() {
            return (Ok(logins), Ok(vaults));
        }
    }
    let logins = list_logins(None, None);
    let vaults = if include_all_vaults {
        list_vaults()
    } else {
        match &logins {
            Ok(ls) => Ok(vaults_from_logins(ls)),
            Err(e) => Err(e.clone()),
        }
    };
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

/// Backward-compatible wrapper calling single-call `fetch_meta`.
#[allow(dead_code)]
pub fn fetch_meta_parallel(force: bool) -> (Result<Vec<LoginItem>, String>, Result<Vec<Vault>, String>) {
    fetch_meta(force, false)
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
    pub subtitle: String,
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
        if !t.is_empty() && !crate::signed::agent_only() {
            return t.to_string();
        }
    }
    "op".into()
}

// ------------------------------------------------ persistent PTY session (Linux)

#[cfg(target_os = "linux")]
mod pty {
    use std::ffi::{CStr, CString};
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::unix::io::{FromRawFd, RawFd};
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::{mpsc, Mutex, OnceLock};
    use std::time::Duration;

    struct OpPtySession {
        child: Child,
        cmd_w: File,
        _master: File,
        fifo_dir: PathBuf,
        out_fifo: PathBuf,
        err_fifo: PathBuf,
        rc_fifo: PathBuf,
    }

    impl Drop for OpPtySession {
        fn drop(&mut self) {
            // Closing cmd_w ends the shell loop cleanly; fall back to killing its group.
            let _ = unsafe { libc::kill(-(self.child.id() as i32), libc::SIGTERM) };
            let _ = self.child.try_wait();
            let _ = std::fs::remove_dir_all(&self.fifo_dir);
        }
    }

    fn shell_quote(s: &str) -> Result<String, String> {
        if s.contains('\0') || s.contains('\n') || s.contains('\r') {
            return Err("refused invalid control character in 1Password command".into());
        }
        Ok(format!("'{}'", s.replace('\'', "'\\''")))
    }

    fn mkfifo_private(path: &Path) -> Result<(), String> {
        let c = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|e| format!("bad fifo path: {e}"))?;
        let rc = unsafe { libc::mkfifo(c.as_ptr(), 0o600) };
        if rc != 0 {
            return Err(format!("mkfifo failed: {}", std::io::Error::last_os_error()));
        }
        Ok(())
    }

    fn set_non_echo(fd: RawFd) {
        unsafe {
            let mut tio: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut tio) == 0 {
                tio.c_lflag &= !(libc::ECHO | libc::ICANON);
                let _ = libc::tcsetattr(fd, libc::TCSANOW, &tio);
            }
        }
    }

    impl OpPtySession {
        fn spawn() -> Result<Self, String> {
            let master_fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
            if master_fd < 0 {
                return Err(format!("posix_openpt failed: {}", std::io::Error::last_os_error()));
            }
            let master = unsafe { File::from_raw_fd(master_fd) };
            unsafe {
                if libc::grantpt(master_fd) != 0 || libc::unlockpt(master_fd) != 0 {
                    return Err("grantpt/unlockpt failed".into());
                }
            }
            let name_ptr = unsafe { libc::ptsname(master_fd) };
            if name_ptr.is_null() {
                return Err("ptsname failed".into());
            }
            let slave_path = unsafe { CStr::from_ptr(name_ptr) }.to_owned();
            let slave_fd = unsafe { libc::open(slave_path.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
            if slave_fd < 0 {
                return Err(format!("open slave pty failed: {}", std::io::Error::last_os_error()));
            }
            set_non_echo(slave_fd);

            // Private 0700 directory for named pipes (kernel buffers only — zero data stored on disk).
            // Prune stale op-pty-* dirs left behind by exited lite processes.
            let base_dir = crate::control::socket_dir();
            if let Ok(entries) = std::fs::read_dir(&base_dir) {
                for ent in entries.flatten() {
                    let name = ent.file_name().to_string_lossy().to_string();
                    if let Some(rest) = name.strip_prefix("op-pty-") {
                        if let Some(pid_s) = rest.split('-').next() {
                            if let Ok(pid) = pid_s.parse::<i32>() {
                                if pid > 0 && pid != std::process::id() as i32 && unsafe { libc::kill(pid, 0) } != 0 {
                                    let _ = std::fs::remove_dir_all(ent.path());
                                }
                            }
                        }
                    }
                }
            }
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let fifo_dir = base_dir.join(format!("op-pty-{}-{}", std::process::id(), n));
            let _ = std::fs::remove_dir_all(&fifo_dir);
            std::fs::create_dir_all(&fifo_dir).map_err(|e| format!("create fifo dir: {e}"))?;
            unsafe {
                let cdir = CString::new(fifo_dir.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
                let _ = libc::chmod(cdir.as_ptr(), 0o700);
            }
            let out_fifo = fifo_dir.join("out.fifo");
            let err_fifo = fifo_dir.join("err.fifo");
            let rc_fifo = fifo_dir.join("rc.fifo");
            mkfifo_private(&out_fifo)?;
            mkfifo_private(&err_fifo)?;
            mkfifo_private(&rc_fifo)?;

            let mut pipe_fds = [0 as RawFd; 2];
            if unsafe { libc::pipe2(pipe_fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
                unsafe { libc::close(slave_fd) };
                let _ = std::fs::remove_dir_all(&fifo_dir);
                return Err(format!("pipe2 failed: {}", std::io::Error::last_os_error()));
            }
            let cmd_r = pipe_fds[0];
            let cmd_w = unsafe { File::from_raw_fd(pipe_fds[1]) };

            // Spawn one persistent session leader with /dev/pts/N as its controlling TTY.
            // Keep the command line short (`./lite-1password`) so 1Password's approval dialog
            // never wraps a long shell one-liner and clips its Allow button.
            let helper = fifo_dir.join("lite-1password");
            std::fs::write(
                &helper,
                "#!/bin/sh\nwhile IFS= read -r cmd <&3; do\n  eval \"$cmd\" >\"$LITE_OP_OUT\" 2>\"$LITE_OP_ERR\"\n  printf '%d\\n' \"$?\" >\"$LITE_OP_RC\"\ndone\n",
            )
            .map_err(|e| format!("write op helper script: {e}"))?;
            unsafe {
                let ch = CString::new(helper.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
                let _ = libc::chmod(ch.as_ptr(), 0o700);
            }
            let mut cmd = Command::new("/bin/sh");
            cmd.arg("./lite-1password")
                .current_dir(&fifo_dir)
                .env("LITE_OP_OUT", &out_fifo)
                .env("LITE_OP_ERR", &err_fifo)
                .env("LITE_OP_RC", &rc_fifo)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            unsafe {
                cmd.pre_exec(move || {
                    if libc::setsid() < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    let _ = libc::ioctl(slave_fd, libc::TIOCSCTTY as _, 0);
                    if libc::dup2(slave_fd, 0) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if libc::dup2(cmd_r, 3) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    // Clear CLOEXEC on fd 3 so /bin/sh keeps the command pipe open.
                    let flags = libc::fcntl(3, libc::F_GETFD);
                    if flags >= 0 {
                        let _ = libc::fcntl(3, libc::F_SETFD, flags & !libc::FD_CLOEXEC);
                    }
                    if slave_fd > 3 {
                        libc::close(slave_fd);
                    }
                    if cmd_r != 3 {
                        libc::close(cmd_r);
                    }
                    Ok(())
                });
            }
            let child = cmd.spawn();
            unsafe {
                libc::close(slave_fd);
                libc::close(cmd_r);
            }
            let child = match child {
                Ok(c) => c,
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&fifo_dir);
                    return Err(format!("spawn op pty shell failed: {e}"));
                }
            };

            // Drain PTY master so writes to /dev/tty never block the child.
            if let Ok(mut drain) = master.try_clone() {
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    loop {
                        match drain.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {}
                        }
                    }
                });
            }

            Ok(Self {
                child,
                cmd_w,
                _master: master,
                fifo_dir,
                out_fifo,
                err_fifo,
                rc_fifo,
            })
        }

        fn run(&mut self, bin: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
            let mut parts = Vec::with_capacity(args.len() + 1);
            parts.push(shell_quote(bin)?);
            for a in args {
                parts.push(shell_quote(a)?);
            }
            let line = format!("{}\n", parts.join(" "));

            let out_p = self.out_fifo.clone();
            let err_p = self.err_fifo.clone();
            let rc_p = self.rc_fifo.clone();

            let (out_tx, out_rx) = mpsc::channel::<Vec<u8>>();
            let (err_tx, err_rx) = mpsc::channel::<Vec<u8>>();
            let (rc_tx, rc_rx) = mpsc::channel::<String>();

            std::thread::spawn(move || {
                let mut buf = Vec::new();
                if let Ok(mut f) = File::open(out_p) {
                    let _ = f.read_to_end(&mut buf);
                }
                let _ = out_tx.send(buf);
            });
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                if let Ok(mut f) = File::open(err_p) {
                    let _ = f.read_to_end(&mut buf);
                }
                let _ = err_tx.send(buf);
            });
            std::thread::spawn(move || {
                let mut s = String::new();
                if let Ok(mut f) = File::open(rc_p) {
                    let _ = f.read_to_string(&mut s);
                }
                let _ = rc_tx.send(s);
            });

            self.cmd_w
                .write_all(line.as_bytes())
                .and_then(|_| self.cmd_w.flush())
                .map_err(|e| format!("1Password session pipe write failed: {e}"))?;

            let rc_str = match rc_rx.recv_timeout(timeout) {
                Ok(s) => s,
                Err(_) => {
                    let _ = unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL) };
                    return Err("1Password timed out (unlock 1Password desktop and try again)".into());
                }
            };
            let stdout = out_rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
            let stderr = err_rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
            let code: i32 = rc_str.trim().parse().unwrap_or(1);
            if code != 0 {
                let err = String::from_utf8_lossy(&stderr).trim().to_string();
                return Err(if err.is_empty() {
                    "1Password command failed (is desktop CLI integration enabled?)".into()
                } else {
                    err
                });
            }
            Ok(String::from_utf8_lossy(&stdout).into_owned())
        }
    }

    fn slot() -> &'static Mutex<Option<OpPtySession>> {
        static S: OnceLock<Mutex<Option<OpPtySession>>> = OnceLock::new();
        S.get_or_init(|| Mutex::new(None))
    }

    pub fn run_in_pty(bin: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
        let mut guard = slot()
            .lock()
            .map_err(|_| "1Password session lock poisoned".to_string())?;
        // Rebuild session if previous one exited or timed out.
        let need_spawn = match guard.as_mut() {
            Some(s) => !matches!(s.child.try_wait(), Ok(None)),
            None => true,
        };
        if need_spawn {
            *guard = Some(OpPtySession::spawn()?);
        }
        let session = guard.as_mut().unwrap();
        let res = session.run(bin, args, timeout);
        if matches!(&res, Err(e) if e.contains("timed out") || e.contains("pipe write failed")) {
            *guard = None;
        }
        res
    }
}

/// Direct `Command::new` fallback (used when `OP_SERVICE_ACCOUNT_TOKEN` is set, on non-Linux,
/// or when `LITE_OP_NO_PTY=1`). Drains stdout and stderr concurrently to avoid deadlocks.
fn run_op_direct(bin: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut child = Command::new(bin)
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

pub(crate) fn run_op_with_bin(bin: &str, args: &[&str]) -> Result<String, String> {
    let timeout = Duration::from_secs(60);
    #[cfg(target_os = "linux")]
    {
        let use_pty = std::env::var_os("OP_SERVICE_ACCOUNT_TOKEN").is_none()
            && std::env::var("LITE_OP_NO_PTY").as_deref() != Ok("1");
        if use_pty {
            return match pty::run_in_pty(bin, args, timeout) {
                Ok(out) => Ok(out),
                Err(e) if e.contains("posix_openpt") || e.contains("grantpt") || e.contains("ptsname") || e.contains("mkfifo") => {
                    run_op_direct(bin, args, timeout)
                }
                Err(e) => Err(e),
            };
        }
    }
    run_op_direct(bin, args, timeout)
}

/// Run `op` inside Lite's persistent PTY session (on Linux without service account token)
/// so 1Password Desktop recognizes every invocation as the same authorized session.
fn run_op(args: &[&str]) -> Result<String, String> {
    let bin = op_bin();
    run_op_with_bin(&bin, args)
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
    if th == "localhost"
        || ih == "localhost"
        || th.parse::<std::net::IpAddr>().is_ok()
        || ih.parse::<std::net::IpAddr>().is_ok()
    {
        return false;
    }
    let suffix_match = |a: &str, b: &str| a.ends_with(&format!(".{b}")) && b.contains('.');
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
        let subtitle = x
            .get("additional_information")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .trim()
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
            subtitle,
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

    // Pass 1: exact 1Password field purposes and OTP type.
    for f in fields {
        let purpose = f.get("purpose").and_then(|x| x.as_str()).unwrap_or("");
        let ftype = f.get("type").and_then(|x| x.as_str()).unwrap_or("");
        let val = f.get("value").and_then(|x| x.as_str()).filter(|s| !s.is_empty());
        if purpose == "USERNAME" && username.is_none() {
            if let Some(s) = val {
                username = Some(s.to_string());
            }
        } else if purpose == "PASSWORD" && password.is_none() {
            if let Some(s) = val {
                password = Some(s.to_string());
            }
        } else if ftype == "OTP" && otp.is_none() {
            if let Some(t) = f.get("totp").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                otp = Some(t.to_string());
            } else if let Some(s) = val {
                otp = Some(s.to_string());
            }
        }
    }

    // Pass 2: label/type fallback for imported or custom 1Password login items.
    for f in fields {
        let ftype = f.get("type").and_then(|x| x.as_str()).unwrap_or("");
        let label = f
            .get("label")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let val = f.get("value").and_then(|x| x.as_str()).filter(|s| !s.is_empty());
        let Some(s) = val else { continue };
        let is_bad_meta = label.contains("recovery")
            || label.contains("backup")
            || label.contains("old")
            || label.contains("previous");
        if username.is_none()
            && !is_bad_meta
            && (ftype == "EMAIL"
                || matches!(label.as_str(), "username" | "email" | "e-mail" | "login" | "user id" | "account"))
        {
            username = Some(s.to_string());
        } else if password.is_none()
            && !is_bad_meta
            && (label.contains("password") || label == "pass" || label == "passphrase")
        {
            password = Some(s.to_string());
        }
    }

    // Pass 3: last-resort CONCEALED field fallback (excluding tokens, keys, PINs, OTPs, secrets).
    if password.is_none() {
        for f in fields {
            let ftype = f.get("type").and_then(|x| x.as_str()).unwrap_or("");
            if ftype != "CONCEALED" {
                continue;
            }
            let label = f
                .get("label")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let skip = ["recovery", "backup", "pin", "token", "key", "api", "secret", "answer", "otp", "totp"]
                .iter()
                .any(|w| label.contains(w));
            if skip {
                continue;
            }
            if let Some(s) = f.get("value").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                password = Some(s.to_string());
                break;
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
/// Respects `window.__lite1pActiveInput` and scopes sibling lookups to the enclosing form
/// first so two-step login pages (like Gmail) never fill unrelated search or text boxes.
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
  function isUserField(i) {{
    const t = (i.type || 'text').toLowerCase();
    if (t === 'password' || t === 'search' || t === 'hidden' || t === 'checkbox' || t === 'radio') return false;
    const ac = (i.autocomplete || '').toLowerCase();
    const nm = ((i.name || '') + ' ' + (i.id || '') + ' ' + (i.placeholder || '') + ' ' + (i.getAttribute('aria-label') || '')).toLowerCase();
    if (/(^|\s)(search|filter|query)(\s|$)/.test(nm) && !/user|email|login|account/.test(nm)) return false;
    if (ac === 'username' || ac === 'email') return true;
    if (t === 'email') return true;
    if (t === 'text' && /\b(user(name)?|e-?mail|login|account|identifier|signin)\b|identifierid|login_field/.test(nm)) return true;
    return false;
  }}
  function isOtpField(i) {{
    const ac = (i.autocomplete || '').toLowerCase();
    const nm = ((i.name || '') + ' ' + (i.id || '') + ' ' + (i.placeholder || '') + ' ' + (i.getAttribute('aria-label') || '')).toLowerCase();
    return ac === 'one-time-code' || /(otp|totp|2fa|verification|auth.?code)/.test(nm);
  }}
  function collectInputs(root) {{
    const out = [];
    const seen = new Set();
    function walk(node) {{
      if (!node || !node.querySelectorAll) return;
      for (const el of node.querySelectorAll('input')) {{
        if (!seen.has(el)) {{
          seen.add(el);
          if (visible(el)) out.push(el);
        }}
      }}
      for (const el of node.querySelectorAll('*')) {{
        if (el.shadowRoot) walk(el.shadowRoot);
      }}
    }}
    walk(root);
    return out;
  }}
  function isPasswordField(i) {{
    const t = (i.type || '').toLowerCase();
    const ac = (i.autocomplete || '').toLowerCase();
    return t === 'password' || /(current|new)-password/.test(ac);
  }}
  const active = (window.__lite1pActiveInput && window.__lite1pActiveInput.isConnected && visible(window.__lite1pActiveInput))
    ? window.__lite1pActiveInput
    : null;
  const scope = (active && active.form) ? active.form : document;
  const scopedInputs = collectInputs(scope);
  const allInputs = (scope === document) ? scopedInputs : collectInputs(document);

  let user = null;
  let pw = null;
  let otp = scopedInputs.find(isOtpField) || allInputs.find(isOtpField) || null;

  if (active) {{
    if (isPasswordField(active)) {{
      pw = active;
      // Only fill a sibling username if it is explicitly a login field in the same form and still empty.
      const sib = scopedInputs.find(i => i !== active && isUserField(i) && !i.value);
      if (sib) user = sib;
    }} else if (isOtpField(active)) {{
      otp = active;
    }} else {{
      user = active;
      // Prefer password field in the same form; fall back across the page for split/shadow layouts.
      pw = scopedInputs.find(isPasswordField) || allInputs.find(isPasswordField) || null;
    }}
  }} else {{
    pw = scopedInputs.find(isPasswordField) || allInputs.find(isPasswordField) || null;
    user = scopedInputs.find(isUserField) || allInputs.find(isUserField) || null;
  }}

  const filledUser = !!(d.u && user && setVal(user, d.u));
  const filledPass = !!(d.p && pw && setVal(pw, d.p));
  const filledOtp = !!(d.o && otp && setVal(otp, d.o));
  if (active && visible(active)) active.focus();
  return JSON.stringify({{
    filled_user: filledUser,
    filled_pass: filledPass,
    filled_otp: filledOtp,
    has_user: !!d.u,
    has_pass: !!d.p,
    active_is_pw: !!(active && isPasswordField(active))
  }});
}})({payload})"#
    )
}

/// Handle `op_query`, `op_fill`, and `op_open_menu` messages sent from `src/onepass_inline.js`
/// inside WebKit's isolated world (`WORLD`). Strictly human-only, never agent sessions.
pub fn handle_inline_message(
    wv: &webkit6::WebView,
    is_human: bool,
    m: &Value,
) -> bool {
    let t = m.get("t").and_then(|x| x.as_str()).unwrap_or("");
    if !matches!(t, "op_query" | "op_fill" | "op_open_menu") {
        return false;
    }
    if !is_human || crate::signed::agent_only() {
        return true;
    }
    if t == "op_open_menu" {
        crate::ui::open_onepass_popover();
        return true;
    }
    let req_id = m.get("reqId").and_then(|x| x.as_u64()).unwrap_or(0);
    let uri = webkit6::prelude::WebViewExt::uri(wv)
        .map(|s| s.to_string())
        .unwrap_or_default();
    let Some(host) = host_of(&uri) else {
        return true;
    };
    let is_local = host == "localhost" || host == "127.0.0.1" || host == "[::1]";
    if !uri.starts_with("https://") && !is_local {
        return true;
    }

    if t == "op_query" {
        let warm_only = m.get("warmOnly").and_then(|x| x.as_bool()).unwrap_or(false);
        let send_items = move |wv: &webkit6::WebView, items: &[LoginItem], h: &str, err: Option<&str>| {
            let matched = filter_logins_for_host(items, h);
            let rows: Vec<Value> = matched
                .into_iter()
                .take(8)
                .map(|it| json!({ "id": it.id, "title": it.title, "subtitle": it.subtitle, "vault": it.vault }))
                .collect();
            let payload = match err {
                Some(e) => json!({ "items": [], "error": e }),
                None => json!({ "items": rows }),
            };
            let js = format!("window.__lite1p && window.__lite1p.show({req_id}, {payload});");
            webkit6::prelude::WebViewExt::evaluate_javascript(
                wv,
                &js,
                Some(crate::tabs::WORLD),
                None,
                None::<&gtk4::gio::Cancellable>,
                |_| {},
            );
        };
        if let Some((logins, _)) = cached_meta() {
            send_items(wv, &logins, &host, None);
            return true;
        }
        if warm_only {
            let js = format!("window.__lite1p && window.__lite1p.show({req_id}, {{\"items\":[],\"warmMiss\":true}});");
            webkit6::prelude::WebViewExt::evaluate_javascript(
                wv,
                &js,
                Some(crate::tabs::WORLD),
                None,
                None::<&gtk4::gio::Cancellable>,
                |_| {},
            );
            return true;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(fetch_meta(false, false).0);
        });
        let wv_weak = gtk4::glib::object::ObjectExt::downgrade(wv);
        gtk4::glib::timeout_add_local(Duration::from_millis(50), move || {
            let Ok(res) = rx.try_recv() else {
                return gtk4::glib::ControlFlow::Continue;
            };
            if let Some(wv) = wv_weak.upgrade() {
                match res {
                    Ok(logins) => send_items(&wv, &logins, &host, None),
                    Err(e) => send_items(&wv, &[], &host, Some(&e)),
                }
            }
            gtk4::glib::ControlFlow::Break
        });
        return true;
    }

    // t == "op_fill": verify requested item id is in cached_meta and matches THIS tab's host.
    let item_id = m.get("id").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let item_vault = m.get("vault").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let allowed = cached_meta()
        .map(|(logins, _)| {
            logins.iter().find(|it| {
                it.id == item_id && it.urls.iter().any(|u| host_matches_url(&host, u))
            }).cloned()
        })
        .flatten();
    let Some(matched_item) = allowed else {
        let js = format!(
            "window.__lite1p && window.__lite1p.filled({req_id}, false, {});",
            json!("Login does not match this site.")
        );
        webkit6::prelude::WebViewExt::evaluate_javascript(
            wv,
            &js,
            Some(crate::tabs::WORLD),
            None,
            None::<&gtk4::gio::Cancellable>,
            |_| {},
        );
        return true;
    };
    let vault_use = if !matched_item.vault.is_empty() {
        Some(matched_item.vault.clone())
    } else if !item_vault.is_empty() {
        Some(item_vault)
    } else {
        None
    };

    let (tx, rx) = std::sync::mpsc::channel::<Result<Credentials, String>>();
    let id_bg = matched_item.id.clone();
    std::thread::spawn(move || {
        let _ = tx.send(get_credentials(&id_bg, vault_use.as_deref()));
    });
    let wv_weak = gtk4::glib::object::ObjectExt::downgrade(wv);
    gtk4::glib::timeout_add_local(Duration::from_millis(40), move || {
        let Ok(res) = rx.try_recv() else {
            return gtk4::glib::ControlFlow::Continue;
        };
        if let Some(wv) = wv_weak.upgrade() {
            match res {
                Ok(creds) => {
                    let js = build_fill_js(&creds);
                    drop(creds);
                    let wv2 = gtk4::glib::object::ObjectExt::downgrade(&wv);
                    webkit6::prelude::WebViewExt::evaluate_javascript(
                        &wv,
                        &js,
                        Some(crate::tabs::WORLD),
                        None,
                        None::<&gtk4::gio::Cancellable>,
                        move |eval_res| {
                            let Some(wv2) = wv2.upgrade() else { return };
                            let (ok, err_msg) = match eval_res {
                                Ok(val) => {
                                    let p: Value = serde_json::from_str(&val.to_str()).unwrap_or(json!({}));
                                    let any = p["filled_user"] == true || p["filled_pass"] == true || p["filled_otp"] == true;
                                    if any {
                                        (true, Value::Null)
                                    } else if p["active_is_pw"] == true && p["has_pass"] == false {
                                        (false, json!("This 1Password item has no saved password (e.g. Sign in with Google / Passkey)."))
                                    } else if p["has_user"] == false && p["has_pass"] == false {
                                        (false, json!("This 1Password item has no saved username or password."))
                                    } else {
                                        (false, json!("No visible login field found."))
                                    }
                                }
                                Err(e) => (false, json!(format!("Autofill failed: {e}"))),
                            };
                            let done_js = format!("window.__lite1p && window.__lite1p.filled({req_id}, {ok}, {err_msg});");
                            webkit6::prelude::WebViewExt::evaluate_javascript(
                                &wv2,
                                &done_js,
                                Some(crate::tabs::WORLD),
                                None,
                                None::<&gtk4::gio::Cancellable>,
                                |_| {},
                            );
                        },
                    );
                }
                Err(e) => {
                    let done_js = format!(
                        "window.__lite1p && window.__lite1p.filled({req_id}, false, {});",
                        json!(e)
                    );
                    webkit6::prelude::WebViewExt::evaluate_javascript(
                        &wv,
                        &done_js,
                        Some(crate::tabs::WORLD),
                        None,
                        None::<&gtk4::gio::Cancellable>,
                        |_| {},
                    );
                }
            }
        }
        gtk4::glib::ControlFlow::Break
    });
    true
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
          {"id":"i1","title":"Demo App","additional_information":"alice@example.org","vault":{"name":"Lite Agents"},"urls":[{"href":"https://demo.example.org/login"}]},
          {"id":"i2","title":"Other Site","vault":{"name":"Lite Agents"},"urls":[{"href":"https://other.org"}]}
        ]"#;
        let matched = parse_logins(items_json, Some("demo.example.org")).unwrap();
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].title, "Demo App");
        assert_eq!(matched[0].subtitle, "alice@example.org");
        let derived = vaults_from_logins(&parse_logins(items_json, None).unwrap());
        assert_eq!(derived.len(), 1);
        assert_eq!(derived[0].name, "Lite Agents");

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
    fn parse_op_concealed_and_custom_labels() {
        let imported = r#"{
          "fields": [
            {"type":"STRING","label":"Account","value":"bob@example.org"},
            {"type":"CONCEALED","label":"GitHub Password","value":"custom-pass-42"},
            {"type":"CONCEALED","label":"API Token","value":"tok-ignore"}
          ]
        }"#;
        let creds = parse_credentials(imported).unwrap();
        assert_eq!(creds.username.as_deref(), Some("bob@example.org"));
        assert_eq!(creds.password.as_deref(), Some("custom-pass-42"));

        let concealed_only = r#"{
          "fields": [
            {"type":"EMAIL","label":"Work","value":"carol@example.org"},
            {"type":"CONCEALED","label":"Secret Login","value":"fallback-skip"},
            {"type":"CONCEALED","label":"Credential","value":"real-pw-99"}
          ]
        }"#;
        let creds2 = parse_credentials(concealed_only).unwrap();
        assert_eq!(creds2.username.as_deref(), Some("carol@example.org"));
        assert_eq!(creds2.password.as_deref(), Some("real-pw-99"));

        let sso_only = r#"{
          "fields": [
            {"purpose":"USERNAME","label":"username","value":"sso@example.org"}
          ]
        }"#;
        let creds3 = parse_credentials(sso_only).unwrap();
        assert_eq!(creds3.username.as_deref(), Some("sso@example.org"));
        assert_eq!(creds3.password, None);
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
        let res = run_op_with_bin(&script.to_string_lossy(), &["item", "list"]);
        let _ = std::fs::remove_dir_all(&dir);
        let out = res.expect("2 MB stdout must not deadlock");
        assert_eq!(out.len(), 2_097_152);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pty_session_reuses_same_tty_and_sid() {
        let dir = std::env::temp_dir().join(format!("lite-optty-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("tty-op");
        std::fs::write(
            &script,
            "#!/usr/bin/env python3\nimport json, os\nprint(json.dumps({'sid': os.getsid(0), 'tty': os.ttyname(0)}))\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&script).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&script, perms).unwrap();
        }
        let bin = script.to_string_lossy().to_string();
        let mut seen = Vec::new();
        for _ in 0..3 {
            let out = run_op_with_bin(&bin, &["item", "list"]).expect("pty op call failed");
            let v: Value = serde_json::from_str(out.trim()).expect("valid json");
            seen.push((v["sid"].as_i64().unwrap(), v["tty"].as_str().unwrap().to_string()));
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(seen[0].1.starts_with("/dev/pts/"), "expected real /dev/pts/* tty, got {:?}", seen[0]);
        assert_eq!(seen[0], seen[1], "second call must reuse same sid & tty");
        assert_eq!(seen[1], seen[2], "third call must reuse same sid & tty");
    }
}
