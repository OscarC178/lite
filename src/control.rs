//! Control socket: one JSON line in, one JSON line out.
//!
//! Security (B1, done now because it is cheap):
//!   - a real path, never an abstract socket
//!   - folder 0700, socket 0600, folder must be owned by us and not a symlink
//!   - every connection's peer user is checked with SO_PEERCRED
//!
//! Threads: one acceptor thread plus one thread per connection. They never touch GTK.
//! Each request goes to the main thread through `Inbox` (queued with
//! GLib MainContext::invoke, so there is no polling timer), and the main
//! thread answers through the request's own reply channel.
//!
//! PART B: the command set lives in src/tabs.rs `App::handle`. Part B adds snapshot,
//! read, click, fill, press there (and in src/agent.js); this file should not need to
//! change except for the reply cap if B wants a different format.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

/// Longest reply we send. Longer replies are cut and say so (B2).
pub const MAX_REPLY: usize = 4000;

/// A request from litectl (or a test) waiting for an answer.
pub struct Request {
    pub cmd: String,
    pub args: Vec<String>,
    pub reply: mpsc::Sender<serde_json::Value>,
    /// prod5 (fault 2): the tab this request must act on. litectl sets it on every
    /// request after the first one of a multi-step command (`look`, `steps`, `form`), so
    /// a later step never acts on a tab another client has since shown. None = the shown tab.
    pub pin: Option<u32>,
    /// prod5 (fault 2): which litectl run sent this (pid and a random part), so two
    /// clients sharing one browser do not load into each other's tab.
    pub client: Option<String>,
    /// prod6 (sessions): the agent session this request comes from (litectl sends
    /// LITE_SESSION). None = the shared default session (a person's own litectl): acts
    /// on the window's shown tab, as before. See App::session_route in sessions.rs.
    pub session: Option<String>,
    /// prod6: `--any-session` given: may act on a tab another session owns.
    pub any: bool,
}

/// prod5 (fault 1): LITE_PROD5=off turns every prod5 change off at once (prod4 behaviour),
/// except where DEVELOPING.md says otherwise. Each change also has its own switch.
/// Audit: of about 245 LITE_* names, checks and scripts set 51 (src/switches.txt). An
/// on/off switch outside that list is no longer read: its change is always on. Settings
/// with a value (folders, sizes, modes) are read where they are used, as before.
pub fn sw(k: &str) -> Result<String, std::env::VarError> {
    if include_str!("switches.txt").lines().any(|l| l == k) {
        std::env::var(k)
    } else {
        Err(std::env::VarError::NotPresent)
    }
}

/// prod5 (fault 1): the last panic's message, place and backtrace, filled by the panic
/// hook (see `install_panic_hook`) and read by the guard that caught it.
static LAST_PANIC: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// prod5 (fault 1): record every panic (message, file:line, backtrace) so a caught one
/// can be logged and named in the reply. The default hook still prints it to standard
/// error; that hook ignores a closed standard error, so it cannot panic again.
pub fn install_panic_hook() {
    let old = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info.payload().downcast_ref::<&str>().map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".into());
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let bt = std::backtrace::Backtrace::force_capture().to_string();
        if let Ok(mut g) = LAST_PANIC.lock() {
            *g = Some(format!("{msg} at {at}\n{bt}"));
        }
        old(info);
    }));
}

/// prod5 (fault 1): run `f`, catching a panic so it cannot cross a GLib C callback
/// (which aborts the whole browser: core 759422, "failed printing to stderr: Broken
/// pipe" inside the inbox handler). Returns the panic text if there was one.
///
/// Sound with GTK's non-Send types: the closure runs on this (main) thread and nothing
/// crosses threads. A RefCell borrow held by the panicking code is released while
/// unwinding, so later borrows work. What is not guaranteed is that the state the
/// panicking code was changing is consistent; the browser keeps running with it as it
/// was left, which is better than losing every tab. Panics inside a nested callback that
/// GLib or WebKit calls directly (not through here) still abort: those closures are
/// guarded one by one where they matter (`guard`).
pub fn catch<R>(what: &str, f: impl FnOnce() -> R) -> Result<R, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => Ok(r),
        Err(_) => {
            let t = LAST_PANIC.lock().ok().and_then(|mut g| g.take()).unwrap_or_else(|| "(no message)".into());
            let first = t.lines().next().unwrap_or("").to_string();
            // The backtrace goes to standard error (ignored if closed) and lite's log.
            let _ = writeln!(std::io::stderr(), "lite: internal error in {what}: {t}");
            Err(format!("{what}: {first}"))
        }
    }
}

/// prod9 (tester 6 item 1, LITE_CB_GUARD): GLib timers and WebKit JavaScript callbacks
/// are called from C. A Rust panic inside one cannot unwind into C, so Rust aborts the
/// whole browser (core 606867: panic_cannot_unwind in the evaluate_javascript trampoline
/// of `App::ping`, during a freeze check, 5 s after a web process died). prod5's `catch`
/// covered only the inbox handler (commands and messages from other threads), not these
/// closures, which WebKit and GLib call straight from the main loop. Every such closure is
/// now wrapped by one of the three functions below: a panic is caught, written to lite's
/// log and standard error, and the browser keeps running. LITE_CB_GUARD=off: unwrapped.
pub fn cb_guard_on() -> bool {
    !matches!(std::env::var("LITE_CB_GUARD").as_deref(), Ok("off") | Ok("0") | Ok("no"))
        && !matches!(std::env::var("LITE_PROD9").as_deref(), Ok("off") | Ok("0") | Ok("no"))
}

fn caught(what: &str, e: String) {
    CAUGHT.with(|c| c.borrow_mut().push(format!("caught in callback {what}: {e}")));
}

/// A one-shot timer or idle closure.
pub fn g0(what: &'static str, f: impl FnOnce() + 'static) -> impl FnOnce() + 'static {
    move || {
        if !cb_guard_on() {
            return f();
        }
        if let Err(e) = catch(what, f) {
            caught(what, e);
        }
    }
}

/// A repeating timer or idle closure; after a panic it keeps running (ControlFlow::Continue).
pub fn gm(what: &'static str, mut f: impl FnMut() -> gtk4::glib::ControlFlow + 'static) -> impl FnMut() -> gtk4::glib::ControlFlow + 'static {
    move || {
        if !cb_guard_on() {
            return f();
        }
        match catch(what, &mut f) {
            Ok(c) => c,
            Err(e) => {
                caught(what, e);
                gtk4::glib::ControlFlow::Continue
            }
        }
    }
}

/// The body of a WebKit signal handler that returns nothing (load-changed,
/// web-process-terminated, title/uri notify, script messages): run it guarded.
pub fn gs(what: &'static str, f: impl FnOnce()) {
    if !cb_guard_on() {
        return f();
    }
    if let Err(e) = catch(what, f) {
        caught(what, e);
    }
}

/// A WebKit JavaScript result callback (evaluate_javascript, call_async_javascript_function).
pub fn gjs(
    what: &'static str,
    f: impl FnOnce(Result<webkit6::javascriptcore::Value, gtk4::glib::Error>) + 'static,
) -> impl FnOnce(Result<webkit6::javascriptcore::Value, gtk4::glib::Error>) + 'static {
    move |r| {
        if !cb_guard_on() {
            return f(r);
        }
        if let Err(e) = catch(what, move || f(r)) {
            caught(what, e);
        }
    }
}

thread_local! {
    /// prod5 (fault 1): internal errors caught by `catch`, for lite's log (`litectl log`).
    pub static CAUGHT: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Messages to the main thread from any worker thread.
pub enum Msg {
    Ctl(Request),
    /// Memory snapshot from the memory thread.
    Mem(serde_json::Value),
    /// Result of a freeze attempt for tab `id`: frozen confirmed?, reclaim ms.
    Frozen { id: u32, gen: u64, ok: bool, reclaim_ms: u64 },
    /// Round 6 (#145): one console line WebKit wrote to standard output.
    Console(String),
    /// Round 8: a line for lite's log from a worker thread.
    Note(String),
    /// prod4 (fault 1b): the fast memory check saw the hard figure at or above the
    /// pressure line (or the kernel's memory.high was hit); run the budget now.
    Pressure(u64),
    /// prod5 (fault 7e): lite got SIGTERM (systemctl stop, logout); save tabs and stop.
    Term,
}

thread_local! {
    /// The main thread's message handler (set once by `inbox`).
    static HANDLER: std::cell::RefCell<Option<Box<dyn FnMut(Msg)>>> = std::cell::RefCell::new(None);
}

/// Sender side of the main-thread inbox. Clone it into any thread.
/// `MainContext::invoke` queues the message on the GTK main loop, so there is no
/// polling timer and the app does no work while idle.
#[derive(Clone)]
pub struct Inbox {
    ctx: gtk4::glib::MainContext,
}

impl Inbox {
    pub fn send(&self, m: Msg) {
        // prod5 (fault 1): a panic in the handler is caught here (LITE_PANIC_GUARD), so it
        // never unwinds into GLib's C trampoline, which aborted the browser. The request's
        // reply channel is dropped with it, so its client gets `error: internal ...`.
        {
            let me = self.clone();
            self.ctx.invoke(move || {
                HANDLER.with(|h| {
                    // A handler that is already running (a nested main loop) cannot take
                    // the message now: queue it again instead of a double borrow panic.
                    let Ok(mut g) = h.try_borrow_mut() else {
                        me.send(m);
                        return;
                    };
                    if let Some(f) = g.as_mut() {
                        if let Err(e) = catch("command handler", || f(m)) {
                            CAUGHT.with(|c| c.borrow_mut().push(e));
                        }
                    }
                })
            });
        }
    }
}

/// Make the inbox. Call on the main thread; `on_msg` runs there for every message.
pub fn inbox(on_msg: impl FnMut(Msg) + 'static) -> Inbox {
    HANDLER.with(|h| *h.borrow_mut() = Some(Box::new(on_msg)));
    Inbox { ctx: gtk4::glib::MainContext::default() }
}

/// Folder for the socket: $LITE_RUNTIME_DIR, else $XDG_RUNTIME_DIR/lite.
pub fn socket_dir() -> PathBuf {
    if let Ok(d) = std::env::var("LITE_RUNTIME_DIR") {
        return PathBuf::from(d);
    }
    let base = crate::plat::runtime_base().unwrap_or_else(|| format!("/run/user/{}", unsafe { libc::getuid() }));
    PathBuf::from(base).join("lite")
}

#[allow(dead_code)]
pub fn socket_path() -> PathBuf {
    socket_dir().join("ctl.sock")
}

/// Make the folder 0700 and check it is ours and not a symlink.
fn safe_dir() -> std::io::Result<PathBuf> {
    let d = socket_dir();
    if !d.exists() {
        std::fs::create_dir_all(&d)?;
    }
    let md = std::fs::symlink_metadata(&d)?;
    if md.file_type().is_symlink() || !md.is_dir() {
        return Err(std::io::Error::other("socket folder is a symlink or not a folder"));
    }
    if md.uid() != unsafe { libc::getuid() } {
        return Err(std::io::Error::other("socket folder is owned by another user"));
    }
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700))?;
    Ok(d)
}

/// The peer's user id, from the kernel (Mac: getpeereid, the same answer).
#[cfg(target_os = "macos")]
pub fn peer_uid(s: &UnixStream) -> Option<u32> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: an open socket and two local integers.
    let r = unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) };
    (r == 0).then_some(uid)
}

/// The peer's user id, from the kernel (SO_PEERCRED).
#[cfg(target_os = "linux")]
pub fn peer_uid(s: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    (r == 0).then_some(cred.uid)
}

/// Only our own user may talk to lite. Split out so a unit test can check it.
pub fn allowed(peer: Option<u32>, me: u32) -> bool {
    peer == Some(me)
}

/// Cut a reply to MAX_REPLY characters, keeping it valid JSON and saying it was cut.
pub fn cap(v: &serde_json::Value) -> String {
    // `big`: a reply whose size its own command already bounds (data --limit, crawl).
    if v.get("big").is_some() {
        let mut v = v.clone();
        v.as_object_mut().map(|o| o.remove("big"));
        return v.to_string();
    }
    let s = v.to_string();
    if s.chars().count() <= MAX_REPLY {
        return s;
    }
    let keep: String = s.chars().take(MAX_REPLY - 200).collect();
    serde_json::json!({
        "ok": v.get("ok").cloned().unwrap_or(serde_json::json!(true)),
        "cut": format!("reply was {} characters; showing the first {}", s.chars().count(), keep.chars().count()),
        "text": keep
    })
    .to_string()
}

/// Bind the socket and start the acceptor thread. Returns the socket path.
pub fn start(inbox: Inbox) -> std::io::Result<PathBuf> {
    let dir = safe_dir()?;
    let path = dir.join("ctl.sock");
    // A socket left by a crashed run: remove it only if nobody answers on it.
    if path.exists() {
        if UnixStream::connect(&path).is_ok() {
            return Err(std::io::Error::other("another lite is already running on this socket"));
        }
        std::fs::remove_file(&path)?;
    }
    let old = unsafe { libc::umask(0o177) }; // socket created 0600 from the start
    let l = UnixListener::bind(&path);
    unsafe { libc::umask(old) };
    let l = l?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let me = unsafe { libc::getuid() };
    std::thread::Builder::new().name("lite-ctl".into()).spawn(move || {
        for s in l.incoming().flatten() {
            if !allowed(peer_uid(&s), me) {
                let mut s = s;
                let _ = writeln!(s, "{}", serde_json::json!({"ok":false,"error":"wrong user"}));
                continue;
            }
            let inbox = inbox.clone();
            std::thread::spawn(move || serve(s, inbox));
        }
    })?;
    Ok(path)
}

/// One connection: read JSON lines, answer each.
fn serve(s: UnixStream, inbox: Inbox) {
    let mut w = match s.try_clone() {
        Ok(w) => w,
        Err(_) => return,
    };
    for line in BufReader::new(s).lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<serde_json::Value>(&line) {
            Ok(v) => {
                let cmd = v["cmd"].as_str().unwrap_or("").to_string();
                let args = v["args"]
                    .as_array()
                    .map(|a| a.iter().map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect())
                    .unwrap_or_default();
                let (tx, rx) = mpsc::channel();
                // prod5 (fault 2): litectl's pin and client id ride in the JSON line.
                let pin = v["pin"].as_u64().map(|p| p as u32);
                let client = v["client"].as_str().map(String::from);
                // prod6: the session (a short id, letters, digits, - _ . only, 40 at most).
                let session = v["session"].as_str().map(|s| s.trim().to_string()).filter(|s| crate::sessions::valid_name(s));
                let any = v["any"].as_bool().unwrap_or(false);
                inbox.send(Msg::Ctl(Request { cmd, args, reply: tx, pin, client, session, any }));
                match rx.recv_timeout(Duration::from_secs(60)) {
                    Ok(v) => v,
                    // prod5 (fault 1): the main thread dropped the request without an
                    // answer (an internal error it caught); say so at once.
                    Err(mpsc::RecvTimeoutError::Disconnected) => serde_json::json!({"ok":false,
                        "error":"internal: lite hit an internal error while running this command and dropped it; the browser is still running",
                        "next":"litectl log # names the error; then try the command again"}),
                    Err(_) => serde_json::json!({"ok":false,"error":"timed out after 60 s"}),
                }
            }
            Err(e) => serde_json::json!({"ok":false,"error":format!("bad JSON: {e}"),"next":"send {\"cmd\":\"tabs\",\"args\":[]}"}),
        };
        if writeln!(w, "{}", cap(&reply)).is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_user_refused() {
        assert!(allowed(Some(1000), 1000));
        assert!(!allowed(Some(0), 1000));
        assert!(!allowed(Some(1001), 1000));
        assert!(!allowed(None, 1000));
    }

    #[test]
    fn long_reply_is_cut_and_says_so() {
        let v = serde_json::json!({"ok":true,"text":"x".repeat(10_000)});
        let s = cap(&v);
        assert!(s.chars().count() <= MAX_REPLY);
        let back: serde_json::Value = serde_json::from_str(&s).unwrap();
        assert!(back["cut"].as_str().unwrap().contains("characters"));
    }

    #[test]
    fn short_reply_untouched() {
        let v = serde_json::json!({"ok":true});
        assert_eq!(cap(&v), v.to_string());
    }
}
