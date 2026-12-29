//! lite: a small WebKitGTK browser that keeps memory low and can be driven by litectl.
//!
//!   ./run.sh [--debug] [--profile DIR | --ephemeral] [URL...]
//!
//! Start-up order matters (A1 spike, ledger #32):
//!  1. Put ourselves in main/ of our delegated cgroup and kill tab cgroups left by an
//!     earlier crash ("old cgroup sweep").
//!  2. Start WebKit's network process BEFORE any tab, so it is born in main/ and is
//!     never frozen with a tab.
//!  3. Only then open tabs; each tab's web process is born in its own cgroup.

mod bookmarks;
mod cgroup;
mod control;
mod dialog;
#[cfg(target_os = "linux")]
mod diskcache;
mod downloads;
mod drive;
mod fetch;
mod frames;
mod history;
mod home;
mod lean;
mod localmedia;
mod login;
mod mem;
mod netlog;
mod modes;
mod onepass;
mod plat;
mod plugins;
mod prefs;
mod reader;
mod scripts;
mod session;
mod sessions;
mod signed;
mod stats;
#[cfg(target_os = "linux")]
mod stills;
mod tabs;
mod ui;
// Mac: src/wk.rs has the parts of the webkit6 crate lite uses, on Apple's WKWebView. This
// makes `webkit6::X` mean `crate::X` everywhere, so the other files need no change.
#[cfg(target_os = "macos")]
mod wk;
#[cfg(target_os = "macos")]
extern crate self as webkit6;
#[cfg(target_os = "macos")]
pub(crate) use wk::*;

use gtk4::glib;
use gtk4::prelude::*;
use webkit6::{CacheModel, HardwareAccelerationPolicy, NetworkSession, WebContext};

fn main() {
    // Work around a WebKitGTK/GStreamer crash on Linux aarch64 (e.g. Asahi Apple Silicon)
    // where v4l2slh264dec SIGSEGVs WebKitWebProcess with an undersized buffer pool.
    // Falls back to avdec_h264 unless the caller overrides GST_PLUGIN_FEATURE_RANK or LITE_HW_VIDEO=on.
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    if std::env::var_os("GST_PLUGIN_FEATURE_RANK").is_none()
        && std::env::var("LITE_HW_VIDEO").as_deref() != Ok("on")
    {
        std::env::set_var("GST_PLUGIN_FEATURE_RANK", "v4l2slh264dec:NONE");
    }

    let mut debug = false;
    let mut profile: Option<String> = std::env::var("LITE_PROFILE").ok();
    let mut ephemeral = false;
    let mut incognito = false;
    let mut urls = vec![];
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--debug" => debug = true,
            "--ephemeral" => ephemeral = true,
            "--incognito" => {
                ephemeral = true;
                incognito = true;
            }
            "--profile" => profile = it.next(),
            "-h" | "--help" => {
                println!("lite [--debug] [--profile DIR | --ephemeral | --incognito] [URL...]\nStart it with ./run.sh so tabs can be frozen.");
                return;
            }
            u => urls.push(u.to_string()),
        }
    }
    if incognito {
        history::force_off();
        ui::set_incognito(true);
    }

    // 1. cgroup tree. Without one (not started by run.sh) tabs are awake or asleep only.
    let cg = match cgroup::Cg::setup() {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("lite: no delegated cgroup ({e}); tabs will sleep but never freeze. Start with ./run.sh");
            None
        }
    };

    // Mac: GTK draws only lite's own bars (WebKit draws the pages itself), so its plain
    // renderer does. Its GL one took 14 s to build shaders where OpenGL is in software.
    // SAFETY: no other thread has been started yet.
    #[cfg(target_os = "macos")]
    if std::env::var_os("GSK_RENDERER").is_none() {
        unsafe { std::env::set_var("GSK_RENDERER", "cairo") };
    }
    gtk4::init().expect("GTK failed to start");
    #[cfg(target_os = "macos")]
    wk::stay_awake();

    // Set memory-pressure thresholds for WebKit's network process so idle caches
    // and buffers are trimmed before hitting the cgroup cap (including Incognito).
    // kill_threshold = 0 ensures GC runs aggressively without killing processes.
    #[cfg(target_os = "linux")]
    let wp_limit_mb: u32 = std::env::var("LITE_WP_MEM_LIMIT_MB")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(380);
    #[cfg(target_os = "linux")]
    if wp_limit_mb > 0 {
        let mut net_mps = webkit6::MemoryPressureSettings::new();
        net_mps.set_memory_limit(180);
        // Strict first: WebKit only accepts a conservative threshold below the strict one
        // in force (0.50 by default), so the other order is refused with a GLib critical.
        net_mps.set_strict_threshold(0.80);
        net_mps.set_conservative_threshold(0.55);
        net_mps.set_kill_threshold(0.0);
        net_mps.set_poll_interval(5.0);
        NetworkSession::set_memory_pressure_settings(&mut net_mps);
    }

    // Profile: persistent by default, under ~/.local/share/lite unless told otherwise.
    let mut profile_dir: Option<std::path::PathBuf> = None;
    let ses = if ephemeral {
        NetworkSession::new_ephemeral()
    } else {
        let base = profile.unwrap_or_else(|| format!("{}/.local/share/lite", std::env::var("HOME").unwrap_or_default()));
        profile_dir = Some(std::path::PathBuf::from(&base));
        let (data, cache) = (format!("{base}/data"), format!("{base}/cache"));
        let _ = std::fs::create_dir_all(&data);
        let _ = std::fs::create_dir_all(&cache);
        #[cfg(target_os = "linux")]
        diskcache::keep(&cache);
        let ses = NetworkSession::new(Some(&data), Some(&cache));
        // Cookies are kept on disk (LITE_COOKIES=memory: as before, forgotten when lite
        // closes). WebKitGTK keeps them in memory unless told where to store them, so
        // every site asked for a new sign-in after each start.
        if std::env::var("LITE_COOKIES").as_deref() != Ok("memory") {
            if let Some(cm) = ses.cookie_manager() {
                cm.set_persistent_storage(&format!("{data}/cookies.sqlite"), webkit6::CookiePersistentStorage::Sqlite);
            }
        }
        ses
    };
    // Round 7 (idle-connection test): LITE_PROXY=none tells WebKit to use no proxy
    // (default: unset, the system's proxy settings as before).
    if std::env::var("LITE_PROXY").as_deref() == Ok("none") {
        ses.set_proxy_settings(webkit6::NetworkProxyMode::NoProxy, None);
        eprintln!("lite: proxy: none (LITE_PROXY=none)");
    }
    // Tests only (round 7): accept one test certificate for one host, for the https
    // login tests on 127.0.0.1. Unset: nothing changes.
    if let (Ok(c), Ok(h)) = (std::env::var("LITE_TEST_CERT"), std::env::var("LITE_TEST_CERT_HOST")) {
        match gtk4::gio::TlsCertificate::from_file(&c) {
            Ok(cert) => {
                for one in h.split(',') {
                    ses.allow_tls_certificate_for_host(&cert, one);
                }
                eprintln!("lite: test certificate allowed for {h}");
            }
            Err(e) => eprintln!("lite: test certificate not loaded: {e}"),
        }
    }
    // Configure WebKit's per-web-process memory-pressure handler so heavy JS/image/shmem
    // buffers are reclaimed early (conservative at 50%, strict GC at 75%, never kill).
    #[cfg(target_os = "linux")]
    let ctx = {
        let wp_limit_mb: u32 = std::env::var("LITE_WP_MEM_LIMIT_MB")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(380);
        if wp_limit_mb > 0 {
            let mut mps = webkit6::MemoryPressureSettings::new();
            mps.set_memory_limit(wp_limit_mb);
            // Strict first: WebKit only accepts a conservative threshold below the strict one
            // in force (0.50 by default), so the other order is refused with a GLib critical.
            mps.set_strict_threshold(0.75);
            mps.set_conservative_threshold(0.50);
            mps.set_kill_threshold(0.0);
            mps.set_poll_interval(2.0);
            WebContext::builder().memory_pressure_settings(&mps).build()
        } else {
            WebContext::new()
        }
    };
    #[cfg(not(target_os = "linux"))]
    let ctx = WebContext::new();
    #[cfg(target_os = "linux")]
    stills::preload(&ctx, profile_dir.as_deref());
    // 2. Network process now, in main/.
    // Round 9: downloads go to a known folder and are listed (LITE_DOWNLOADS).
    downloads::watch(&ses);
    ses.prefetch_dns("localhost");

    // DocumentViewer: no back/forward page cache and no web-process cache, so a web
    // process is never handed from one tab to another (that would break freezing).
    // Round 4 (idea A, ledger #91): LITE_CACHE_MODEL=document-browser turns WebKit's disk
    // cache on (WebKit sizes it from free disk space) without the web-process cache;
    // `browser` also turns the web-process cache on (experiments only). Default `viewer`.
    let cache_model = match std::env::var("LITE_CACHE_MODEL").as_deref() {
        Ok("document-browser") => CacheModel::DocumentBrowser,
        Ok("browser") => CacheModel::WebBrowser,
        Ok("viewer") => CacheModel::DocumentViewer,
        // Speed round: the disk cache is on by default (repeat visits 7-67% faster).
        _ => CacheModel::DocumentBrowser,
    };
    ctx.set_cache_model(cache_model);

    let settings = webkit6::Settings::new();
    tabs::hidden_timers(&settings);
    settings.set_enable_page_cache(std::env::var("LITE_PAGE_CACHE").as_deref() == Ok("on"));
    // Tests only: LITE_JS=off turns page JavaScript off everywhere (lite's own script
    // world still runs, ledger #11).
    if std::env::var("LITE_JS").as_deref() == Ok("off") {
        settings.set_enable_javascript_markup(false);
    }
    settings.set_enable_developer_extras(debug);
    // Round 6 (#145, LITE_CONSOLE_PIPE): WebKit writes page console messages, with the
    // real error text, to standard output; lite reads them back (see console_pipe).
    // Round 7: OFF by default (#153/#154: a page can fake lines for another tab, and
    // heavy logging with an unread output can hang lite). LITE_CONSOLE_PIPE=on for tests.
    let console_pipe = tabs::setting("LITE_CONSOLE_PIPE", false);
    settings.set_enable_write_console_messages_to_stdout(console_pipe);
    // GPU stays at WebKit's default; LITE_GPU=off is for tests only.
    let gpu_off = std::env::var("LITE_GPU").as_deref() == Ok("off");
    if gpu_off {
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
    }
    // prod1: WebKit animates each mouse-wheel step (smooth scrolling, its default). Some
    // people find that feels slow to follow the wheel; LITE_SMOOTH_SCROLL=off turns the
    // animation off so each step moves at once. Not measured: script tests cannot drive
    // the wheel, so this stays at WebKit's default unless the owner asks for it.
    if !tabs::setting("LITE_SMOOTH_SCROLL", true) {
        settings.set_enable_smooth_scrolling(false);
    }
    // prod2: turn off camera and microphone access for pages (navigator.mediaDevices).
    // Why: WebKitGTK 2.54 freezes any page that lists capture devices once an earlier web
    // process has ended (a tab slept, closed or crashed). Every sandboxed web process tells
    // the desktop portal it belongs to the FIRST web process's sandbox (WebKit writes that
    // id once and reuses it); when that process is gone the portal refuses all later
    // requests. Asking for the camera list then never gets an answer, and WebKit's
    // DesktopPortalCamera::accessCamera spins on the page's main thread waiting for it:
    // the page stops drawing (requestAnimationFrame never fires) and burns a CPU core.
    // Sites such as Sky Sports, eBay and Argos search ask for the list on load. lite has
    // WebRTC off (WebKit default), so pages lose little: no camera/microphone capture.
    // LITE_PROD2=off keeps WebKit's default (media stream on) for tests.
    {
        settings.set_enable_media_stream(false);
    }
    // Safari-compatible User-Agent helps Google OAuth and Claude login avoid WebKitGTK blocks.
    #[cfg(target_os = "linux")]
    if std::env::var("LITE_UA").as_deref() != Ok("default") {
        let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
        let ua = std::env::var("LITE_UA").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| {
            format!("Mozilla/5.0 (X11; Linux {arch}) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Safari/605.1.15")
        });
        settings.set_user_agent(Some(&ua));
    }
    let power = std::process::Command::new("powerprofilesctl")
        .arg("get")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|_| "unknown".into());
    eprintln!(
        "lite: pid {} cgroup {} gpu {} cache {cache_model:?} power-profile {power} debug {debug}",
        std::process::id(),
        cg.as_ref().map(|c| c.root.display().to_string()).unwrap_or("none".into()),
        if gpu_off { "off" } else { "default" },
    );

    // prod5 (fault 1): panics are recorded (message, place, backtrace) for the guard.
    control::install_panic_hook();
    bookmarks::init(profile_dir.as_deref());
    plugins::init(if incognito { None } else { profile_dir.as_deref() });
    prefs::init(if incognito { None } else { profile_dir.as_deref() });
    stats::init(if incognito { None } else { profile_dir.as_deref() });
    let ui = ui::build();
    let (reload_btn, new_tab_btn) = (ui.reload.clone(), ui.new_tab.clone());
    // prod3 (fault B2): what to reopen from the last session (read before tabs exist).
    let (restore, why, restore_posts) = if incognito { (vec![], "", vec![]) } else { session::init4(profile_dir.as_deref()) };
    // prod8 (LITE_RESTORE_OWNER): the agent session each of those tabs belonged to.
    let restore_owners = session::owners(profile_dir.as_deref());
    let app = tabs::App::new(ui, ctx, ses, settings, cg, debug, profile_dir);
    ui::connect(&app, &reload_btn, &new_tab_btn);
    // Round 3: build the Light filter now (a few ms), so it is ready for the first page.
    app.build_light();
    app.build_trackers();
    app.build_lean();

    // Messages from worker threads (control socket, memory thread, freezer).
    let me = std::rc::Rc::downgrade(&app);
    let inbox = control::inbox(move |m| {
        let Some(a) = me.upgrade() else { return };
        match m {
            control::Msg::Ctl(r) => a.handle(r),
            control::Msg::Mem(v) => a.got_mem(v),
            control::Msg::Frozen { id, gen, ok, reclaim_ms } => a.frozen_result(id, gen, ok, reclaim_ms),
            control::Msg::Console(line) => a.console_line(&line),
            control::Msg::Note(line) => a.note(line),
            control::Msg::Pressure(mb) => a.pressure_now(mb),
            // prod5 (fault 7e): SIGTERM (see `watch_sigterm`).
            control::Msg::Term => {
                let list: Vec<(String, String)> = a.tabs.borrow().iter().filter(|t| t.signin.is_none()).map(|t| (t.uri.clone(), t.title.clone())).collect();
                a.note(format!("stopped from outside (SIGTERM): {} tab(s) saved to reopen asleep", list.len()));
                // prod8: owners as they are now (the 2 s update may not have run yet).
                session::set_owners(a.tabs.borrow().iter().filter(|t| t.signin.is_none()).map(|t| (t.uri.clone(), t.owner.clone().unwrap_or_default())).collect());
                session::stopped_from_outside(list);
                a.shutdown();
            }
        }
    });
    if console_pipe {
        // WebKit writes these lines to standard error in practice; read both.
        start_console_pipe(1, inbox.clone());
        start_console_pipe(2, inbox.clone());
    }
    *app.inbox.borrow_mut() = Some(inbox.clone());
    // Only a lite that owns the socket may tidy up after the last one.
    let started = control::start(inbox.clone());
    if started.is_ok() {
        tabs::tidy_last();
    }
    match started {
        Ok(p) => eprintln!("lite: control socket {}", p.display()),
        Err(e) => eprintln!("lite: control socket off: {e}"),
    }
    // prod5 (fault 7e, LITE_SIGTERM_RESTORE): a stop from outside (SIGTERM from
    // `systemctl stop`, logout or shutdown) saves the open tabs so the next start
    // reopens them asleep, then closes lite as `quit` does (every process it started).
    // Before, SIGTERM ended lite at once and tabs opened in the last few seconds were
    // lost (the session file is written on the memory tick). `quit` stays a clean quit.
    if session::enabled() {
        watch_sigterm(inbox.clone());
    }
    app.start_mem_thread(inbox);

    app.win.present();
    let mut unloaded = None;
    if urls.is_empty() {
        let u = home::new_tab_url();
        if u == "about:blank" && std::env::var("LITE_BLANK_START").as_deref() == Ok("asleep") {
            unloaded = Some(app.open_asleep(&u, ""));
        } else {
            urls.push(u);
        }
    }
    for u in &urls {
        let resolved = ui::cli_to_url(u);
        let target = localmedia::maybe_serve_file_uri(&resolved).unwrap_or(resolved);
        app.open(&target);
    }
    // prod3 (fault B2): last session's tabs, asleep behind the first tab.
    if !restore.is_empty() {
        for (i, (u, t)) in restore.iter().enumerate() {
            let id = app.open_asleep(u, t);
            // prod8: back to its agent session (the session's current tab becomes the
            // last of its tabs reopened, so `tabs` lists them and `tab N` is allowed).
            if let Some(Some(o)) = restore_owners.get(i) {
                app.restore_owner(id, o);
            }
            // prod4: a tab that showed a form result is not loaded again by itself.
            if restore_posts.contains(u) && tabs::prod4("LITE_PROD4_SESSION") {
                app.with(id, |x| x.held_post = true);
            }
        }
        let msg = format!(
            "{} tab(s) from the last session reopened asleep ({}); `tab N` loads one",
            restore.len(),
            if why == "unclean" { "lite did not quit cleanly" } else { "LITE_RESTORE=always" }
        );
        app.note(msg.clone());
        *app.restored.borrow_mut() = Some((restore.len(), msg));
    }
    if let Some(first) = app.tabs.borrow().first().map(|t| t.id) {
        let a = app.clone();
        glib::idle_add_local_once(crate::control::g0("main.rs:259", move || {
            // A tab chosen meanwhile stays; the empty one is shown without a page process.
            if unloaded == Some(first) { if a.current.get().is_none() { a.show_unloaded(first) } } else { a.show(first, None) }
        }));
    }
    glib::MainLoop::new(None, false).run();
}

/// Round 6 (#145): put a pipe in place of descriptor `fd` (web processes inherit it),
/// copy everything on to the old descriptor, and send console lines
/// ("<address>:<line>:<col>: CONSOLE JS ERROR ...") to the main thread. Does nothing if the pipe cannot be made.
fn start_console_pipe(fd: i32, inbox: control::Inbox) {
    use std::io::{BufRead, Write};
    use std::os::fd::FromRawFd;
    let mut fds = [0i32; 2];
    // SAFETY: plain POSIX calls on descriptors this process owns.
    unsafe {
        if !plat::pipe_cloexec(&mut fds) {
            return;
        }
        let old = libc::dup(fd);
        if old < 0 || libc::dup2(fds[1], fd) < 0 {
            libc::close(fds[0]);
            libc::close(fds[1]);
            return;
        }
        libc::close(fds[1]);
        let rd = std::fs::File::from_raw_fd(fds[0]);
        let mut out = std::fs::File::from_raw_fd(old);
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(rd).lines() {
                let Ok(line) = line else { continue };
                let _ = writeln!(out, "{line}");
                if line.contains(": CONSOLE ") {
                    inbox.send(control::Msg::Console(line));
                }
            }
        });
    }
}

/// prod5 (fault 7e): write end of the SIGTERM pipe (-1 until set).
static TERM_PIPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// prod5 (fault 7e): the SIGTERM handler only writes one byte to a pipe (the one thing
/// a signal handler may safely do); a thread reads it and asks the main thread to stop.
/// Child processes get the default handler back when they start (exec), so WebKit's
/// processes are unaffected.
extern "C" fn on_sigterm(_: libc::c_int) {
    let fd = TERM_PIPE.load(std::sync::atomic::Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: write(2) is async-signal-safe; the buffer is a static byte.
        unsafe { libc::write(fd, b"t".as_ptr() as *const libc::c_void, 1) };
    }
}

fn watch_sigterm(inbox: control::Inbox) {
    let mut fds = [0i32; 2];
    // SAFETY: plain POSIX calls on descriptors this process owns.
    unsafe {
        if !plat::pipe_cloexec(&mut fds) {
            return;
        }
        TERM_PIPE.store(fds[1], std::sync::atomic::Ordering::Relaxed);
        libc::signal(libc::SIGTERM, on_sigterm as *const () as libc::sighandler_t);
    }
    let rd = fds[0];
    std::thread::spawn(move || {
        let mut b = [0u8; 1];
        // SAFETY: reading our own pipe into a local buffer.
        let n = unsafe { libc::read(rd, b.as_mut_ptr() as *mut libc::c_void, 1) };
        if n == 1 {
            inbox.send(control::Msg::Term);
        }
    });
}
