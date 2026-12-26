//! The Mac engine: the parts of the `webkit6` crate lite uses, with the same names and
//! signatures, on Apple's WKWebView (see cloud/MAC.md for what differs).
//!
//! `WebView` is a GTK widget with nothing of its own to draw. The real WKWebView is a
//! subview of the GTK window's content view, laid over the widget while the widget is
//! mapped; otherwise it waits in a window that is never shown (`holder`), where its page
//! goes on running as a hidden one, as an unmapped WebKitGTK view does.
//!
//! Everything runs on the main thread. GDK's main loop sleeps inside the NSApplication
//! run loop, and WebKit's callbacks run there without GLib noticing: every callback goes
//! through `cb`, which catches panics and wakes GLib so that timers and idle calls made in
//! it are seen at once.
//!
//! Names starting with `_` are WebKit's own private calls (stable for many versions, not
//! allowed in the App Store). Each is tried only if the running WebKit has it.
#![allow(clippy::type_complexity)]

use block2::{DynBlock, RcBlock};
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{gio, glib};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{class, define_class, msg_send, sel, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::{Rc, Weak};
use std::sync::Mutex;

pub mod prelude {
    pub use super::WebViewExt;
    pub use gtk4::prelude::*;
}
pub mod javascriptcore {
    pub use super::{Context, Value};
}

/// Size of a page that has never been shown: lite's 1280x800 window less its bars.
const PAGE_W: f64 = 1280.0;
const PAGE_H: f64 = 726.0;

fn mt() -> MainThreadMarker {
    MainThreadMarker::new().expect("WebKit is used on the main thread only")
}

fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

/// Run a callback from WebKit: no panic may cross into it, and GLib is woken after.
fn cb(what: &str, f: impl FnOnce()) {
    trace(|| what.to_string());
    if let Err(e) = crate::control::catch(what, f) {
        crate::control::CAUGHT.with(|c| {
            if let Ok(mut c) = c.try_borrow_mut() {
                c.push(e)
            }
        });
    }
    glib::MainContext::default().wakeup();
}

fn responds(o: &AnyObject, s: objc2::runtime::Sel) -> bool {
    // SAFETY: every object here descends from NSObject.
    unsafe { msg_send![o, respondsToSelector: s] }
}

thread_local! {
    static ACTIVITY: RefCell<Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>> = const { RefCell::new(None) };
    static HOLDER: OnceCell<Retained<NSWindow>> = const { OnceCell::new() };
    /// The last size a page was shown at; hidden pages keep to it.
    static SIZE: Cell<(f64, f64)> = const { Cell::new((PAGE_W, PAGE_H)) };
    static VIEWS: RefCell<Vec<glib::WeakRef<WebView>>> = const { RefCell::new(Vec::new()) };
    /// WebKit does not keep a download's delegate: held here until the download ends.
    static DOWNLOADS: RefCell<Vec<Download>> = const { RefCell::new(Vec::new()) };
    /// Page processes lite has asked WebKit to end, until they are seen gone.
    static ENDING: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

/// A line on standard error; nothing if nobody reads it any more (eprintln! would panic).
fn say(s: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{s}");
}

/// LITE_WK_LOG=on: what WebKit said and when, for finding faults in this file.
fn trace(f: impl FnOnce() -> String) {
    thread_local! { static ON: Option<std::time::Instant> = (std::env::var("LITE_WK_LOG").as_deref() == Ok("on")).then(std::time::Instant::now); }
    ON.with(|t| if let Some(t) = t { say(&format!("wk {} ms: {}", t.elapsed().as_millis(), f())) });
}

/// macOS slows a program whose windows are covered ("App Nap"); lite serves agents then.
pub fn stay_awake() {
    let a = NSProcessInfo::processInfo()
        .beginActivityWithOptions_reason(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep, &ns("serving litectl"));
    ACTIVITY.with(|x| *x.borrow_mut() = Some(a));
}

/// The window that holds pages not shown. Never ordered in, so its pages are hidden ones.
fn holder() -> Retained<NSWindow> {
    HOLDER.with(|h| {
        h.get_or_init(|| {
            let r = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(PAGE_W, PAGE_H));
            // SAFETY: an ordinary window; not released when closed because we own it.
            unsafe {
                let w = NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(mt()), r, NSWindowStyleMask::Borderless, NSBackingStoreType::Buffered, true);
                w.setReleasedWhenClosed(false);
                w
            }
        })
        .clone()
    })
}

// ------------------------------------------------------------------ processes

/// WebKit's processes (pages, network, graphics), for the memory figures. Read by the
/// memory thread, refreshed on the main thread.
static PIDS: Mutex<Vec<i32>> = Mutex::new(Vec::new());

pub fn pids() -> Vec<i32> {
    PIDS.lock().map(|p| p.clone()).unwrap_or_default()
}

/// The list, read afresh from the views (main thread only).
pub fn pids_now() -> Vec<i32> {
    refresh_pids();
    pids()
}

fn refresh_pids() {
    let mut out: Vec<i32> = vec![];
    VIEWS.with(|v| {
        for w in v.borrow().iter().filter_map(|w| w.upgrade()) {
            let Some(k) = w.imp().wk.get() else { continue };
            // SAFETY: each call is made only if it exists, and returns a pid_t.
            unsafe {
                out.extend(w.page_pid());
                if responds(k, sel!(_gpuProcessIdentifier)) {
                    out.push(msg_send![&**k, _gpuProcessIdentifier]);
                }
                let store = k.configuration().websiteDataStore();
                if responds(&store, sel!(_networkProcessIdentifier)) {
                    out.push(msg_send![&*store, _networkProcessIdentifier]);
                }
            }
        }
    });
    // QA of 26 December: a process whose view has gone by quit (a closed start tab's, a
    // sleeping tab's) was in no list at quit and outlived lite. Every one ever seen is kept.
    if let Ok(mut h) = HELPERS.lock() {
        h.retain(|p| crate::plat::alive(*p as i64));
        for p in &out {
            if *p > 0 && !h.contains(p) {
                h.push(*p);
            }
        }
    }
    // A page process that did not end when asked still counts as lite's memory.
    ENDING.with(|e| {
        let mut e = e.borrow_mut();
        e.retain(|p| crate::plat::alive(*p as i64));
        out.extend(e.iter());
    });
    out.sort();
    out.dedup();
    out.retain(|p| *p > 0);
    if let Ok(mut p) = PIDS.lock() {
        *p = out;
    }
}

/// macOS only: is page process `pid`, which lite asked WebKit to end, still there (and no
/// open tab's page runs in it)?
pub fn still_there(pid: i32) -> bool {
    refresh_pids();
    let used = VIEWS.with(|v| v.borrow().iter().filter_map(|w| w.upgrade()).any(|w| !w.imp().done_with.get() && w.page_pid() == Some(pid)));
    !used && crate::plat::alive(pid as i64)
}

// ------------------------------------------------------------------ errors

/// An NSError in the words WebKitGTK uses, which lite's own messages look for.
fn error(e: &NSError) -> glib::Error {
    let (domain, code) = (e.domain().to_string(), e.code());
    let said = e.localizedDescription().to_string();
    let host = failing_url(e).and_then(|u| glib::Uri::parse(&u, glib::UriFlags::NONE).ok()).and_then(|u| u.host()).unwrap_or_default();
    let m = match (domain.as_str(), code) {
        ("NSURLErrorDomain", -999) => "Load request cancelled".to_string(),
        ("NSURLErrorDomain", -1001) => format!("Connection timed out: {said}"),
        ("NSURLErrorDomain", -1003) | ("NSURLErrorDomain", -1006) => format!("Error resolving “{host}”: Name or service not known"),
        ("NSURLErrorDomain", -1004) => format!("Could not connect to {host}: Connection refused"),
        ("NSURLErrorDomain", c) if (-1206..=-1200).contains(&c) => format!("Unacceptable TLS certificate: {said}"),
        ("WebKitErrorDomain", 102) => "Frame load was interrupted by policy change".to_string(),
        ("WebKitErrorDomain", 104) => "The URL was blocked by a content blocker".to_string(),
        _ => said,
    };
    glib::Error::new(gio::IOErrorEnum::Failed, &m)
}

fn failing_url(e: &NSError) -> Option<String> {
    let v = e.userInfo().objectForKey(&ns("NSErrorFailingURLStringKey"))?;
    v.downcast::<NSString>().ok().map(|s| s.to_string())
}

/// A script's error: the page's own words if there was an exception.
fn js_error(e: &NSError) -> glib::Error {
    // WebKitGTK's words for the same (lite's messages look for them).
    if e.domain().to_string() == "WKErrorDomain" && e.code() == 5 {
        return failed("Unsupported result type");
    }
    let m = e.userInfo().objectForKey(&ns("WKJavaScriptExceptionMessage")).and_then(|v| v.downcast::<NSString>().ok()).map(|s| s.to_string());
    let m = m.filter(|m| !m.is_empty()).unwrap_or_else(|| e.localizedDescription().to_string());
    glib::Error::new(gio::IOErrorEnum::Failed, &m)
}

fn failed(m: &str) -> glib::Error {
    glib::Error::new(gio::IOErrorEnum::Failed, m)
}

// ------------------------------------------------------------------ JavaScript values

/// WebKitGTK ties a value to its context; here a value is a plain copy.
#[derive(Clone)]
pub struct Context;

/// A JavaScript result: its JSON text (None: undefined).
#[derive(Clone)]
pub struct Value(Option<Rc<str>>);

impl Value {
    pub fn new_string(_: &Context, s: Option<&str>) -> Value {
        Value(s.map(|s| serde_json::Value::from(s).to_string().into()))
    }
    pub fn new_null(_: &Context) -> Value {
        Value(Some("null".into()))
    }
    pub fn context(&self) -> Option<Context> {
        Some(Context)
    }
    pub fn to_json(&self, _indent: u32) -> Option<String> {
        self.0.as_ref().map(|s| s.to_string())
    }
    pub fn to_str(&self) -> String {
        match self.0.as_deref() {
            None => "undefined".into(),
            Some(s) if s.starts_with('"') => serde_json::from_str(s).unwrap_or_default(),
            Some(s) => s.to_string(),
        }
    }
    pub fn to_double(&self) -> f64 {
        self.0.as_deref().and_then(|s| s.parse().ok()).unwrap_or(f64::NAN)
    }

    /// From what WebKit hands over (NSString, NSNumber, NSArray, NSDictionary, NSNull).
    fn from_obj(o: Option<&AnyObject>) -> Value {
        let Some(o) = o else { return Value(None) };
        if let Some(s) = o.downcast_ref::<NSString>() {
            return Value::new_string(&Context, Some(&s.to_string()));
        }
        Value(Some(to_json(o, 0).to_string().into()))
    }
}

/// As JSON.stringify would write it, except that a date is null. NaN and the infinities
/// are null where they stand; the rest of the value is kept.
fn to_json(o: &AnyObject, depth: u32) -> serde_json::Value {
    use serde_json::Value as J;
    if depth > 200 {
        return J::Null; // a value that holds itself
    }
    if let Some(s) = o.downcast_ref::<NSString>() {
        J::String(s.to_string())
    } else if let Some(n) = o.downcast_ref::<NSNumber>() {
        if o.class() == AsRef::<AnyObject>::as_ref(&*NSNumber::new_bool(true)).class() {
            return J::Bool(n.as_bool());
        }
        let f = n.as_f64();
        if f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_992.0 { J::from(f as i64) } else { J::from(f) }
    } else if let Some(l) = o.downcast_ref::<NSArray>() {
        J::Array(l.iter().map(|x| to_json(&x, depth + 1)).collect())
    } else if let Some(d) = o.downcast_ref::<NSDictionary>() {
        let (ks, vs) = d.to_vecs();
        J::Object(ks.iter().zip(vs.iter()).filter_map(|(k, v)| Some((k.downcast_ref::<NSString>()?.to_string(), to_json(v, depth + 1)))).collect())
    } else {
        J::Null
    }
}

/// A script argument (lite passes them as GLib values) as WebKit wants it.
fn arg(v: &glib::Variant) -> Retained<AnyObject> {
    let t = v.type_().as_str();
    match t {
        "s" => ns(v.str().unwrap_or("")).into(),
        "b" => NSNumber::new_bool(v.get().unwrap_or(false)).into(),
        "d" => NSNumber::new_f64(v.get().unwrap_or(f64::NAN)).into(),
        "i" => NSNumber::new_i32(v.get().unwrap_or(0)).into(),
        "u" => NSNumber::new_u32(v.get().unwrap_or(0)).into(),
        "x" => NSNumber::new_i64(v.get().unwrap_or(0)).into(),
        "t" => NSNumber::new_u64(v.get().unwrap_or(0)).into(),
        "v" => v.as_variant().map(|v| arg(&v)).unwrap_or_else(|| NSNull::null().into()),
        _ if t.starts_with("a{s") => args(v).into(),
        _ if t.starts_with('m') => v.as_maybe().map(|v| arg(&v)).unwrap_or_else(|| NSNull::null().into()),
        _ if t.starts_with('a') || t.starts_with('(') => NSArray::from_retained_slice(&v.iter().map(|x| arg(&x)).collect::<Vec<_>>()).into(),
        _ => NSNull::null().into(),
    }
}

/// A GLib dictionary with text keys (`a{sv}`), for the arguments of a script.
fn args(v: &glib::Variant) -> Retained<NSDictionary<NSString, AnyObject>> {
    let (mut ks, mut vs) = (vec![], vec![]);
    for e in v.iter() {
        let k = e.child_value(0);
        ks.push(ns(k.str().unwrap_or("")));
        vs.push(arg(&e.child_value(1)));
    }
    NSDictionary::from_retained_objects(&ks.iter().map(|k| &**k).collect::<Vec<_>>(), &vs)
}

// ------------------------------------------------------------------ small types

macro_rules! plain_enum {
    ($(#[$m:meta])* $n:ident { $($v:ident),+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[allow(dead_code)]
        pub enum $n { $($v),+ }
    };
}
plain_enum!(LoadEvent { Started, Redirected, Committed, Finished });
plain_enum!(PolicyDecisionType { NavigationAction, NewWindowAction, Response });
plain_enum!(NavigationType { LinkClicked, FormSubmitted, BackForward, Reload, FormResubmitted, Other });
plain_enum!(WebProcessTerminationReason { Crashed, ExceededMemoryLimit, TerminatedByApi });
plain_enum!(UserContentInjectedFrames { AllFrames, TopFrame });
plain_enum!(UserScriptInjectionTime { Start, End });
plain_enum!(ScriptDialogType { Alert, Confirm, Prompt, BeforeUnloadConfirm });
plain_enum!(CacheModel { DocumentViewer, WebBrowser, DocumentBrowser });
plain_enum!(HardwareAccelerationPolicy { Always, Never });
plain_enum!(NetworkProxyMode { Default, NoProxy });
plain_enum!(CookiePersistentStorage { Sqlite });
plain_enum!(SnapshotRegion { Visible });
pub struct SnapshotOptions;
impl SnapshotOptions {
    pub const NONE: SnapshotOptions = SnapshotOptions;
}

/// WKWebView sizes its own caches; the choice is only logged.
pub struct WebContext;
impl WebContext {
    pub fn new() -> WebContext {
        WebContext
    }
    pub fn set_cache_model(&self, _: CacheModel) {}
}

// ------------------------------------------------------------------ settings

macro_rules! settings {
    ($($field:ident, $set:ident, $get:ident, $t:ty, $d:expr;)+) => {
        struct SettingsIn { $($field: Cell<$t>,)+ }
        /// Per-tab settings. Read when the view is made, except page JavaScript, which is
        /// read at each navigation.
        #[derive(Clone)]
        pub struct Settings(Rc<SettingsIn>);
        #[allow(dead_code)]
        impl Settings {
            pub fn new() -> Settings { Settings(Rc::new(SettingsIn { $($field: Cell::new($d),)+ })) }
            $(pub fn $set(&self, v: $t) { self.0.$field.set(v) }
              pub fn $get(&self) -> $t { self.0.$field.get() })+
        }
    };
}
settings! {
    page_cache, set_enable_page_cache, enables_page_cache, bool, true;
    js, set_enable_javascript, enables_javascript, bool, true;
    markup, set_enable_javascript_markup, enables_javascript_markup, bool, true;
    dev, set_enable_developer_extras, enables_developer_extras, bool, false;
    console, set_enable_write_console_messages_to_stdout, enables_write_console_messages_to_stdout, bool, false;
    accel, set_hardware_acceleration_policy, hardware_acceleration_policy, HardwareAccelerationPolicy, HardwareAccelerationPolicy::Always;
    smooth, set_enable_smooth_scrolling, enables_smooth_scrolling, bool, true;
    media, set_enable_media_stream, enables_media_stream, bool, true;
    hidden_timers, set_hidden_timers, hidden_timers, bool, false;
    hidden_anim, set_hidden_anim, hidden_anim, bool, false;
}

impl Settings {
    /// Timers at full speed, and CSS animations running, in pages that are not shown.
    pub fn set_hidden_pages_run(&self, timers: bool, anim: bool) {
        self.set_hidden_timers(timers);
        self.set_hidden_anim(anim);
    }

    fn apply(&self, p: &WKPreferences) {
        // SAFETY: private calls are made only where they exist, with their own types.
        unsafe {
            // WebKitGTK's default: a page may open a window only on a person's act.
            p.setJavaScriptCanOpenWindowsAutomatically(false);
            if responds(p, sel!(_setUsesPageCache:)) {
                let _: () = msg_send![p, _setUsesPageCache: self.enables_page_cache()];
            }
            if self.hidden_timers() && responds(p, sel!(setInactiveSchedulingPolicy:)) {
                p.setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::None);
            }
            if self.hidden_timers() && responds(p, sel!(_setPageVisibilityBasedProcessSuppressionEnabled:)) {
                let _: () = msg_send![p, _setPageVisibilityBasedProcessSuppressionEnabled: false];
            }
            let set_feature = |key: &str, on: bool| {
                let c: &AnyClass = class!(WKPreferences);
                let has: bool = msg_send![c, respondsToSelector: sel!(_features)];
                if !has || !responds(p, sel!(_setEnabled:forFeature:)) {
                    return;
                }
                let all: Option<Retained<NSArray<AnyObject>>> = msg_send![c, _features];
                for f in all.iter().flat_map(|a| a.iter()).filter(|f| responds(f, sel!(key))) {
                    let k: Option<Retained<NSString>> = msg_send![&*f, key];
                    if k.map(|k| k.to_string().trim_end_matches("Enabled") == key).unwrap_or(false) {
                        trace(|| format!("feature {key}: {on}"));
                        let _: () = msg_send![p, _setEnabled: on, forFeature: &*f];
                    }
                }
            };
            if self.hidden_timers() {
                set_feature("HiddenPageDOMTimerThrottling", false);
                set_feature("HiddenPageDOMTimerThrottlingAutoIncreases", false);
            }
            if self.hidden_anim() {
                set_feature("HiddenPageCSSAnimationSuspension", false);
            }
            if !self.enables_media_stream() {
                set_feature("MediaDevices", false);
            }
            if self.enables_developer_extras() && responds(p, sel!(_setDeveloperExtrasEnabled:)) {
                let _: () = msg_send![p, _setDeveloperExtrasEnabled: true];
            }
        }
    }
}

// ------------------------------------------------------------------ network session

struct SesIn {
    store: Retained<WKWebsiteDataStore>,
    started: RefCell<Vec<Rc<dyn Fn(&NetworkSession, &Download)>>>,
}

/// Cookies, site storage and cache: one WKWebsiteDataStore per profile folder. macOS keeps
/// the data under ~/Library/WebKit; the profile holds the store's number (`store-id`).
#[derive(Clone)]
pub struct NetworkSession(Rc<SesIn>);

pub struct CookieManager;
impl CookieManager {
    /// WebKit on macOS keeps cookies with the store already.
    pub fn set_persistent_storage(&self, _: &str, _: CookiePersistentStorage) {}
}

impl NetworkSession {
    pub fn new_ephemeral() -> NetworkSession {
        // SAFETY: main thread (checked by `mt`).
        Self::with(unsafe { WKWebsiteDataStore::nonPersistentDataStore(mt()) })
    }
    pub fn new(data: Option<&str>, _cache: Option<&str>) -> NetworkSession {
        // LITE_COOKIES=memory: nothing of a site is kept (on macOS, storage goes with it).
        let (Some(data), false) = (data, std::env::var("LITE_COOKIES").as_deref() == Ok("memory")) else { return Self::new_ephemeral() };
        let f = std::path::Path::new(data).join("store-id");
        let old = std::fs::read_to_string(&f).ok().and_then(|s| NSUUID::from_string(&ns(s.trim())));
        let id = old.unwrap_or_else(|| {
            let id = NSUUID::UUID();
            let _ = std::fs::write(&f, id.UUIDString().to_string());
            id
        });
        // SAFETY: main thread; macOS 14 and later (lite's lowest).
        Self::with(unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&id, mt()) })
    }
    fn with(store: Retained<WKWebsiteDataStore>) -> NetworkSession {
        NetworkSession(Rc::new(SesIn { store, started: RefCell::new(vec![]) }))
    }
    pub fn cookie_manager(&self) -> Option<CookieManager> {
        Some(CookieManager)
    }
    /// Not done on macOS: the system's proxy settings always apply.
    pub fn set_proxy_settings(&self, _: NetworkProxyMode, _: Option<&()>) {
        say("lite: LITE_PROXY has no effect on macOS");
    }
    /// Not done on macOS: a test certificate goes in the keychain.
    pub fn allow_tls_certificate_for_host(&self, _: &gio::TlsCertificate, host: &str) {
        say(&format!("lite: LITE_TEST_CERT has no effect on macOS ({host})"));
    }
    pub fn prefetch_dns(&self, _: &str) {}
    pub fn connect_download_started(&self, f: impl Fn(&NetworkSession, &Download) + 'static) {
        self.0.started.borrow_mut().push(Rc::new(f));
    }
    fn begin(&self, wk: &WKDownload, uri: String) {
        let d = Download(Rc::new(DownIn {
            wk: wk.retain(), uri, del: OnceCell::new(), decide: RefCell::default(), failed: RefCell::default(),
            finished: RefCell::default(), dest: RefCell::default(), cancelled: Cell::new(false),
        }));
        let del = DownDelegate::alloc(mt()).set_ivars(Rc::downgrade(&d.0));
        // SAFETY: plain NSObject init; the delegate is held by `d`, kept until the end.
        unsafe {
            let del: Retained<DownDelegate> = msg_send![super(del), init];
            wk.setDelegate(Some(ProtocolObject::from_ref(&*del)));
            let _ = d.0.del.set(del);
        }
        DOWNLOADS.with(|l| l.borrow_mut().push(d.clone()));
        let fs = self.0.started.borrow().clone();
        for f in fs {
            f(self, &d);
        }
    }
}

// ------------------------------------------------------------------ downloads

struct DownIn {
    wk: Retained<WKDownload>,
    uri: String,
    del: OnceCell<Retained<DownDelegate>>,
    decide: RefCell<Option<Rc<dyn Fn(&Download, &str) -> bool>>>,
    failed: RefCell<Option<Rc<dyn Fn(&Download, &glib::Error)>>>,
    finished: RefCell<Option<Rc<dyn Fn(&Download)>>>,
    dest: RefCell<Option<String>>,
    cancelled: Cell<bool>,
}

#[derive(Clone)]
pub struct Download(Rc<DownIn>);

impl Download {
    pub fn request(&self) -> Option<URIRequest> {
        Some(URIRequest { uri: self.0.uri.clone(), method: "GET".into(), accept: "" })
    }
    pub fn cancel(&self) {
        self.0.cancelled.set(true);
        // SAFETY: an optional completion block, not given.
        unsafe { self.0.wk.cancel(None) };
    }
    /// WKDownload never replaces a file.
    pub fn set_allow_overwrite(&self, _: bool) {}
    pub fn set_destination(&self, p: &str) {
        *self.0.dest.borrow_mut() = Some(p.to_string());
    }
    pub fn received_data_length(&self) -> u64 {
        let on_disk = self.0.dest.borrow().as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()).unwrap_or(0);
        // SAFETY: WKDownload reports progress through NSProgress.
        let p: Retained<NSProgress> = unsafe { msg_send![&*self.0.wk, progress] };
        on_disk.max(p.completedUnitCount().max(0) as u64)
    }
    pub fn connect_decide_destination(&self, f: impl Fn(&Download, &str) -> bool + 'static) {
        *self.0.decide.borrow_mut() = Some(Rc::new(f));
    }
    pub fn connect_failed(&self, f: impl Fn(&Download, &glib::Error) + 'static) {
        *self.0.failed.borrow_mut() = Some(Rc::new(f));
    }
    pub fn connect_finished(&self, f: impl Fn(&Download) + 'static) {
        *self.0.finished.borrow_mut() = Some(Rc::new(f));
    }
    fn end(&self, e: Option<&glib::Error>) {
        let (bad, fin) = (self.0.failed.borrow().clone(), self.0.finished.borrow().clone());
        if let (Some(e), Some(f)) = (e, bad) {
            f(self, e);
        }
        if let Some(f) = fin {
            f(self);
        }
        // Dropped from an idle call: WebKit is still inside the delegate's method.
        let me = self.clone();
        glib::idle_add_local_once(move || DOWNLOADS.with(|l| l.borrow_mut().retain(|d| !Rc::ptr_eq(&d.0, &me.0))));
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing rules; the methods match WKDownloadDelegate.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LiteDownloadDelegate"]
    #[ivars = Weak<DownIn>]
    struct DownDelegate;

    unsafe impl NSObjectProtocol for DownDelegate {}

    unsafe impl WKDownloadDelegate for DownDelegate {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn decide(&self, _d: &WKDownload, _r: &NSURLResponse, name: &NSString, done: &DynBlock<dyn Fn(*mut NSURL)>) {
            cb("download destination", || {
                let d = self.ivars().upgrade().map(Download);
                if let Some(d) = d.as_ref().filter(|d| !d.0.cancelled.get()) {
                    let f = d.0.decide.borrow().clone();
                    if let Some(f) = f {
                        f(d, &name.to_string());
                    }
                }
                let p = d.filter(|d| !d.0.cancelled.get()).and_then(|d| d.0.dest.borrow().clone());
                match p {
                    Some(p) => {
                        let u = NSURL::fileURLWithPath(&ns(&p));
                        done.call((Retained::as_ptr(&u) as *mut NSURL,))
                    }
                    None => done.call((std::ptr::null_mut(),)),
                }
            });
        }
        #[unsafe(method(downloadDidFinish:))]
        fn finish(&self, _d: &WKDownload) {
            cb("download finished", || if let Some(d) = self.ivars().upgrade().map(Download) { d.end(None) });
        }
        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn fail(&self, _d: &WKDownload, e: &NSError, _r: Option<&NSData>) {
            cb("download failed", || if let Some(d) = self.ivars().upgrade().map(Download) { d.end(Some(&error(e))) });
        }
    }
);

// ------------------------------------------------------------------ requests and resources

#[derive(Clone)]
pub struct URIRequest {
    uri: String,
    method: String,
    /// The start of the Accept header WebKit sends for this kind of load.
    accept: &'static str,
}

pub struct Headers(&'static str);
impl Headers {
    pub fn one(&self, name: &str) -> Option<String> {
        (name == "Accept" && !self.0.is_empty()).then(|| self.0.to_string())
    }
}

impl URIRequest {
    fn from_ns(r: &NSURLRequest) -> URIRequest {
        URIRequest {
            uri: r.URL().and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default(),
            method: r.HTTPMethod().map(|m| m.to_string()).unwrap_or_else(|| "GET".into()),
            accept: "",
        }
    }
    pub fn uri(&self) -> Option<String> {
        Some(self.uri.clone())
    }
    pub fn http_method(&self) -> Option<String> {
        Some(self.method.clone())
    }
    pub fn http_headers(&self) -> Option<Headers> {
        Some(Headers(self.accept))
    }
}

#[derive(Clone)]
pub struct URIResponse {
    uri: String,
    status: u32,
    mime: String,
    len: u64,
    attachment: bool,
}

impl URIResponse {
    fn from_ns(r: &NSURLResponse) -> URIResponse {
        let http = r.downcast_ref::<NSHTTPURLResponse>();
        let disp = http.and_then(|h| h.valueForHTTPHeaderField(&ns("Content-Disposition"))).map(|s| s.to_string().trim().to_ascii_lowercase()).unwrap_or_default();
        URIResponse {
            uri: r.URL().and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default(),
            status: http.map(|h| h.statusCode().max(0) as u32).unwrap_or(0),
            mime: r.MIMEType().map(|m| m.to_string()).unwrap_or_default(),
            len: r.expectedContentLength().max(0) as u64,
            attachment: disp.starts_with("attachment"),
        }
    }
    pub fn uri(&self) -> Option<String> {
        Some(self.uri.clone())
    }
    pub fn status_code(&self) -> u32 {
        self.status
    }
    pub fn mime_type(&self) -> Option<String> {
        (!self.mime.is_empty()).then(|| self.mime.clone())
    }
    pub fn content_length(&self) -> u64 {
        self.len
    }
}

struct ResIn {
    view: glib::WeakRef<WebView>,
    uri: RefCell<String>,
    response: RefCell<Option<URIResponse>>,
    answered: RefCell<Vec<Rc<dyn Fn(&WebResource)>>>,
    finished: RefCell<Vec<Rc<dyn Fn(&WebResource)>>>,
    failed: RefCell<Vec<Rc<dyn Fn(&WebResource, &glib::Error)>>>,
}

/// One request of a page, as WebKit's network process reports it.
#[derive(Clone)]
pub struct WebResource(Rc<ResIn>);

impl PartialEq for WebResource {
    fn eq(&self, o: &WebResource) -> bool {
        Rc::ptr_eq(&self.0, &o.0)
    }
}

impl WebResource {
    fn new(view: &WebView, uri: String) -> WebResource {
        WebResource(Rc::new(ResIn {
            view: view.downgrade(), uri: RefCell::new(uri), response: RefCell::default(), answered: RefCell::default(),
            finished: RefCell::default(), failed: RefCell::default(),
        }))
    }
    pub fn uri(&self) -> Option<String> {
        Some(self.0.uri.borrow().clone())
    }
    pub fn response(&self) -> Option<URIResponse> {
        self.0.response.borrow().clone()
    }
    pub fn connect_response_notify(&self, f: impl Fn(&WebResource) + 'static) {
        self.0.answered.borrow_mut().push(Rc::new(f));
    }
    pub fn connect_finished(&self, f: impl Fn(&WebResource) + 'static) {
        self.0.finished.borrow_mut().push(Rc::new(f));
    }
    pub fn connect_failed(&self, f: impl Fn(&WebResource, &glib::Error) + 'static) {
        self.0.failed.borrow_mut().push(Rc::new(f));
    }
    fn answer(&self, r: URIResponse) {
        *self.0.response.borrow_mut() = Some(r);
        let fs = self.0.answered.borrow().clone();
        for f in fs {
            f(self);
        }
    }
    fn end(&self, e: Option<glib::Error>) {
        if let Some(e) = e {
            let fs = self.0.failed.borrow().clone();
            for f in fs {
                f(self, &e);
            }
        }
        let fs = self.0.finished.borrow().clone();
        for f in fs {
            f(self);
        }
    }
    /// The resource's text or bytes, from WebKit's own copy: it is looked up in a web
    /// archive of the page (made by WebKit, no new request). Not in it: replies to
    /// fetch/XHR, and scripts the page has removed.
    pub fn data(&self, _: Option<&gio::Cancellable>, done: impl FnOnce(Result<Vec<u8>, glib::Error>) + 'static) {
        let Some(k) = self.0.view.upgrade().and_then(|v| v.imp().wk.get().cloned()) else { return done(Err(failed("the page has gone"))) };
        let uri = self.0.uri.borrow().clone();
        let slot = Cell::new(Some(done));
        let b = RcBlock::new(move |d: *mut NSData, e: *mut NSError| {
            cb("web archive", || {
                let Some(done) = slot.take() else { return };
                // SAFETY: WebKit passes one of the two, valid during the call.
                let (d, e) = unsafe { (d.as_ref(), e.as_ref()) };
                let r = match (d, e) {
                    (Some(d), _) => archive_find(d, &uri).ok_or_else(|| failed("WebKit kept no copy of it")),
                    (_, Some(e)) => Err(error(e)),
                    _ => Err(failed("no answer")),
                };
                done(r)
            })
        });
        // SAFETY: the block takes what this call documents.
        unsafe { k.createWebArchiveDataWithCompletionHandler(&b) };
    }
}

/// The bytes of `uri` in a web archive (a property list: WebMainResource, WebSubresources,
/// and WebSubframeArchives of the same form).
fn archive_find(d: &NSData, uri: &str) -> Option<Vec<u8>> {
    // SAFETY: reads a property list WebKit has just written.
    let top = unsafe { NSPropertyListSerialization::propertyListWithData_options_format_error(d, NSPropertyListMutabilityOptions(0), std::ptr::null_mut()) }.ok()?;
    fn get(o: &AnyObject, k: &str) -> Option<Retained<AnyObject>> {
        let d = o.downcast_ref::<NSDictionary>()?;
        // SAFETY: the keys of a property list are strings.
        unsafe { msg_send![d, objectForKey: &*ns(k)] }
    }
    fn list(o: &AnyObject, k: &str) -> Vec<Retained<AnyObject>> {
        get(o, k).and_then(|l| l.downcast::<NSArray>().ok()).map(|l| l.iter().collect()).unwrap_or_default()
    }
    let mut todo = vec![top];
    while let Some(a) = todo.pop() {
        for r in get(&a, "WebMainResource").into_iter().chain(list(&a, "WebSubresources")) {
            let u = get(&r, "WebResourceURL").and_then(|u| u.downcast::<NSString>().ok()).map(|s| s.to_string());
            if u.as_deref() == Some(uri) {
                return get(&r, "WebResourceData").and_then(|d| d.downcast::<NSData>().ok()).map(|d| d.to_vec());
            }
        }
        todo.extend(list(&a, "WebSubframeArchives"));
    }
    None
}

// ------------------------------------------------------------------ policy decisions

#[derive(Clone)]
pub struct NavigationAction {
    request: URIRequest,
    ty: NavigationType,
}

impl NavigationAction {
    fn from_wk(a: &WKNavigationAction) -> NavigationAction {
        // SAFETY: plain property reads.
        let (r, t) = unsafe { (a.request(), a.navigationType()) };
        let ty = match t {
            WKNavigationType::LinkActivated => NavigationType::LinkClicked,
            WKNavigationType::FormSubmitted => NavigationType::FormSubmitted,
            WKNavigationType::BackForward => NavigationType::BackForward,
            WKNavigationType::Reload => NavigationType::Reload,
            WKNavigationType::FormResubmitted => NavigationType::FormResubmitted,
            _ => NavigationType::Other,
        };
        NavigationAction { request: URIRequest::from_ns(&r), ty }
    }
    pub fn request(&self) -> Option<URIRequest> {
        Some(self.request.clone())
    }
    pub fn navigation_type(&self) -> NavigationType {
        self.ty
    }
}

pub struct NavigationPolicyDecision(NavigationAction);
impl NavigationPolicyDecision {
    pub fn navigation_action(&self) -> Option<NavigationAction> {
        Some(self.0.clone())
    }
}

pub struct ResponsePolicyDecision {
    main: bool,
    request: URIRequest,
    response: URIResponse,
}
impl ResponsePolicyDecision {
    pub fn is_main_frame_main_resource(&self) -> bool {
        self.main
    }
    pub fn request(&self) -> Option<URIRequest> {
        Some(self.request.clone())
    }
    pub fn response(&self) -> Option<URIResponse> {
        Some(self.response.clone())
    }
}

pub struct PolicyDecision {
    what: Box<dyn std::any::Any>,
    main: bool,
    ignored: Cell<bool>,
}
impl PolicyDecision {
    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.what.downcast_ref()
    }
    pub fn ignore(&self) {
        self.ignored.set(true);
    }
    /// macOS only: the page itself, not a frame in it.
    pub fn is_main_frame(&self) -> bool {
        self.main
    }
}

// ------------------------------------------------------------------ script dialogs

struct DialogIn {
    ty: ScriptDialogType,
    message: String,
    default: Option<String>,
    yes: Cell<bool>,
    text: RefCell<Option<String>>,
    done: RefCell<Option<Box<dyn FnOnce(bool, Option<String>)>>>,
}
impl Drop for DialogIn {
    fn drop(&mut self) {
        // WebKit raises an exception if a dialog is never answered.
        if let Some(f) = self.done.take() {
            f(false, None);
        }
    }
}

#[derive(Clone)]
pub struct ScriptDialog(Rc<DialogIn>);

impl ScriptDialog {
    pub fn dialog_type(&self) -> ScriptDialogType {
        self.0.ty
    }
    pub fn message(&self) -> Option<String> {
        Some(self.0.message.clone())
    }
    pub fn prompt_get_default_text(&self) -> Option<String> {
        self.0.default.clone()
    }
    pub fn prompt_set_text(&self, s: &str) {
        *self.0.text.borrow_mut() = Some(s.to_string());
    }
    pub fn confirm_set_confirmed(&self, yes: bool) {
        self.0.yes.set(yes);
    }
    /// Answer the page with what was set (nothing set: cancelled).
    pub fn close(&self) {
        let f = self.0.done.borrow_mut().take();
        if let Some(f) = f {
            f(self.0.yes.get(), self.0.text.borrow_mut().take());
        }
    }

    /// No agent took it: the system's own dialog, for the person at the window.
    fn show(self, over: Option<Retained<NSWindow>>) {
        let m = mt();
        let a = NSAlert::new(m);
        a.setMessageText(&ns(if self.0.ty == ScriptDialogType::BeforeUnloadConfirm { "Leave this page?" } else { "The page says" }));
        a.setInformativeText(&ns(&self.0.message));
        a.addButtonWithTitle(&ns(if self.0.ty == ScriptDialogType::BeforeUnloadConfirm { "Leave" } else { "OK" }));
        if self.0.ty != ScriptDialogType::Alert {
            a.addButtonWithTitle(&ns("Cancel"));
        }
        let field = (self.0.ty == ScriptDialogType::Prompt).then(|| {
            let f = NSTextField::textFieldWithString(&ns(self.0.default.as_deref().unwrap_or("")), m);
            f.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(280.0, 24.0)));
            a.setAccessoryView(Some(&f));
            f
        });
        let Some(w) = over else { return self.close() };
        let me = self;
        let b = RcBlock::new(move |r: NSModalResponse| {
            cb("dialog answer", || {
                let ok = r == NSAlertFirstButtonReturn;
                me.confirm_set_confirmed(ok);
                if let (true, Some(f)) = (ok, &field) {
                    me.prompt_set_text(&f.stringValue().to_string());
                }
                me.close();
            })
        });
        a.beginSheetModalForWindow_completionHandler(&w, Some(&b));
    }
}

// ------------------------------------------------------------------ scripts and messages

pub struct UserScript(Retained<WKUserScript>);

impl UserScript {
    pub fn new(src: &str, frames: UserContentInjectedFrames, at: UserScriptInjectionTime, allow: &[&str], block: &[&str]) -> UserScript {
        Self::build(src, frames, at, None, allow, block)
    }
    pub fn for_world(src: &str, frames: UserContentInjectedFrames, at: UserScriptInjectionTime, world: &str, allow: &[&str], block: &[&str]) -> UserScript {
        Self::build(src, frames, at, Some(world), allow, block)
    }
    /// WKUserScript has no list of addresses to run on, so the script checks for itself.
    fn build(src: &str, frames: UserContentInjectedFrames, at: UserScriptInjectionTime, w: Option<&str>, allow: &[&str], _block: &[&str]) -> UserScript {
        let src = if allow.is_empty() {
            src.to_string()
        } else {
            format!("if ({}.includes(location.href.split('#')[0])) {{ {src} }}", serde_json::json!(allow))
        };
        let at = if at == UserScriptInjectionTime::Start { WKUserScriptInjectionTime::AtDocumentStart } else { WKUserScriptInjectionTime::AtDocumentEnd };
        // SAFETY: plain init.
        UserScript(unsafe {
            WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                WKUserScript::alloc(mt()), &ns(&src), at, frames == UserContentInjectedFrames::TopFrame, &world(w))
        })
    }
}

fn world(name: Option<&str>) -> Retained<WKContentWorld> {
    // SAFETY: main thread.
    unsafe {
        match name {
            Some(n) => WKContentWorld::worldWithName(&ns(n), mt()),
            None => WKContentWorld::pageWorld(mt()),
        }
    }
}

struct UcmIn {
    wk: Retained<WKUserContentController>,
    plain: RefCell<HashMap<String, Rc<dyn Fn(&UserContentManager, &Value)>>>,
    reply: RefCell<HashMap<String, Rc<dyn Fn(&UserContentManager, &Value, &ScriptMessageReply) -> bool>>>,
}

#[derive(Clone)]
pub struct UserContentManager(Rc<UcmIn>);

impl UserContentManager {
    pub fn new() -> UserContentManager {
        // SAFETY: main thread.
        UserContentManager(Rc::new(UcmIn { wk: unsafe { WKUserContentController::new(mt()) }, plain: RefCell::default(), reply: RefCell::default() }))
    }
    fn handler(&self) -> Retained<MsgHandler> {
        let h = MsgHandler::alloc(mt()).set_ivars(Rc::downgrade(&self.0));
        // SAFETY: plain NSObject init.
        unsafe { msg_send![super(h), init] }
    }
    pub fn register_script_message_handler(&self, name: &str, w: Option<&str>) -> bool {
        // SAFETY: the handler implements the protocol; the controller keeps it.
        unsafe { self.0.wk.addScriptMessageHandler_contentWorld_name(ProtocolObject::from_ref(&*self.handler()), &world(w), &ns(name)) };
        true
    }
    pub fn register_script_message_handler_with_reply(&self, name: &str, w: Option<&str>) -> bool {
        // SAFETY: as above.
        unsafe { self.0.wk.addScriptMessageHandlerWithReply_contentWorld_name(ProtocolObject::from_ref(&*self.handler()), &world(w), &ns(name)) };
        true
    }
    pub fn add_script(&self, s: &UserScript) {
        // SAFETY: plain call.
        unsafe { self.0.wk.addUserScript(&s.0) };
    }
    pub fn connect_script_message_received(&self, name: Option<&str>, f: impl Fn(&UserContentManager, &Value) + 'static) {
        self.0.plain.borrow_mut().insert(name.unwrap_or("").into(), Rc::new(f));
    }
    pub fn connect_script_message_with_reply_received(&self, name: Option<&str>, f: impl Fn(&UserContentManager, &Value, &ScriptMessageReply) -> bool + 'static) {
        self.0.reply.borrow_mut().insert(name.unwrap_or("").into(), Rc::new(f));
    }
    pub fn add_filter(&self, f: &UserContentFilter) {
        // SAFETY: plain call.
        unsafe { self.0.wk.addContentRuleList(&f.0) };
    }
    pub fn remove_all_filters(&self) {
        // SAFETY: plain call.
        unsafe { self.0.wk.removeAllContentRuleLists() };
    }
}

/// The answer a page script waits for (a promise in the page). Answered once.
#[derive(Clone)]
pub struct ScriptMessageReply(Rc<RefCell<Option<RcBlock<dyn Fn(*mut AnyObject, *mut NSString)>>>>);

impl ScriptMessageReply {
    pub fn return_value(&self, v: &Value) {
        let Some(b) = self.0.borrow_mut().take() else { return };
        // lite only ever answers with a string or null.
        match v.0.as_deref() {
            Some(s) if s.starts_with('"') => {
                let s = ns(&v.to_str());
                b.call((Retained::as_ptr(&s) as *mut AnyObject, std::ptr::null_mut()))
            }
            _ => {
                let n = NSNull::null();
                b.call((Retained::as_ptr(&n) as *mut AnyObject, std::ptr::null_mut()))
            }
        }
    }
    pub fn return_error_message(&self, m: &str) {
        let Some(b) = self.0.borrow_mut().take() else { return };
        let m = ns(m);
        b.call((std::ptr::null_mut(), Retained::as_ptr(&m) as *mut NSString))
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing rules; the methods match the two protocols.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LiteMessageHandler"]
    #[ivars = Weak<UcmIn>]
    struct MsgHandler;

    unsafe impl NSObjectProtocol for MsgHandler {}

    unsafe impl WKScriptMessageHandler for MsgHandler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn message(&self, _c: &WKUserContentController, m: &WKScriptMessage) {
            cb("script message", || {
                let Some(u) = self.ivars().upgrade().map(UserContentManager) else { return };
                // SAFETY: plain property reads.
                let (name, body) = unsafe { (m.name().to_string(), m.body()) };
                let f = u.0.plain.borrow().get(&name).cloned();
                if let Some(f) = f {
                    f(&u, &Value::from_obj(Some(&body)));
                }
            });
        }
    }

    unsafe impl WKScriptMessageHandlerWithReply for MsgHandler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:replyHandler:))]
        fn message_reply(&self, _c: &WKUserContentController, m: &WKScriptMessage, r: &DynBlock<dyn Fn(*mut AnyObject, *mut NSString)>) {
            let reply = ScriptMessageReply(Rc::new(RefCell::new(Some(r.copy()))));
            cb("script message with reply", || {
                // SAFETY: plain property reads.
                let (name, body) = unsafe { (m.name().to_string(), m.body()) };
                let u = self.ivars().upgrade().map(UserContentManager);
                let f = u.as_ref().and_then(|u| u.0.reply.borrow().get(&name).cloned());
                let took = match (u, f) {
                    (Some(u), Some(f)) => f(&u, &Value::from_obj(Some(&body)), &reply),
                    _ => false,
                };
                if !took {
                    reply.return_error_message("not handled");
                }
            });
        }
    }
);

// ------------------------------------------------------------------ content filters

#[derive(Clone)]
pub struct UserContentFilter(Retained<WKContentRuleList>);

pub struct UserContentFilterStore(Option<Retained<WKContentRuleListStore>>);

impl UserContentFilterStore {
    pub fn new(dir: &str) -> UserContentFilterStore {
        // SAFETY: a folder of the profile; None would be the shared default store.
        UserContentFilterStore(unsafe { WKContentRuleListStore::storeWithURL(Some(&NSURL::fileURLWithPath(&ns(dir))), mt()) })
    }
    pub fn save(&self, id: &str, json: &glib::Bytes, _: Option<&gio::Cancellable>, done: impl FnOnce(Result<UserContentFilter, glib::Error>) + 'static) {
        let Some(st) = &self.0 else { return done(Err(failed("no filter store"))) };
        let slot = Cell::new(Some(done));
        let b = RcBlock::new(move |l: *mut WKContentRuleList, e: *mut NSError| {
            cb("filter built", || {
                let Some(done) = slot.take() else { return };
                // SAFETY: WebKit passes one of the two, valid during the call.
                done(match unsafe { (l.as_ref(), e.as_ref()) } {
                    (Some(l), _) => Ok(UserContentFilter(l.retain())),
                    (_, Some(e)) => Err(failed(&format!("{} {:?}", e.localizedDescription(), e.userInfo()))),
                    _ => Err(failed("no answer")),
                })
            })
        });
        // SAFETY: the block takes what this call documents.
        unsafe { st.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(Some(&ns(id)), Some(&ns(&String::from_utf8_lossy(json))), Some(&b)) };
    }
    pub fn remove(&self, id: &str, _: Option<&gio::Cancellable>, done: impl FnOnce(Result<(), glib::Error>) + 'static) {
        let Some(st) = &self.0 else { return done(Err(failed("no filter store"))) };
        let slot = Cell::new(Some(done));
        let b = RcBlock::new(move |e: *mut NSError| {
            cb("filter removed", || {
                let Some(d) = slot.take() else { return };
                // SAFETY: nil, or an error valid during the call.
                d(match unsafe { e.as_ref() } {
                    Some(e) => Err(error(e)),
                    None => Ok(()),
                })
            })
        });
        // SAFETY: as above.
        unsafe { st.removeContentRuleListForIdentifier_completionHandler(Some(&ns(id)), Some(&b)) };
    }
}

// ------------------------------------------------------------------ history and session

pub struct BackForwardListItem(Retained<WKBackForwardListItem>);
impl BackForwardListItem {
    pub fn uri(&self) -> Option<String> {
        // SAFETY: plain property read.
        unsafe { self.0.URL() }.absoluteString().map(|s| s.to_string())
    }
}

pub struct BackForwardList(Retained<WKBackForwardList>);
impl BackForwardList {
    pub fn current_item(&self) -> Option<BackForwardListItem> {
        // SAFETY: plain property read.
        unsafe { self.0.currentItem() }.map(BackForwardListItem)
    }
    /// Nearest first, as in WebKitGTK.
    pub fn back_list(&self) -> Vec<BackForwardListItem> {
        // SAFETY: plain property read.
        let mut v: Vec<_> = unsafe { self.0.backList() }.iter().map(BackForwardListItem).collect();
        v.reverse();
        v
    }
    pub fn forward_list(&self) -> Vec<BackForwardListItem> {
        // SAFETY: plain property read.
        unsafe { self.0.forwardList() }.iter().map(BackForwardListItem).collect()
    }
}

/// WebKit's own record of a tab's history (_WKSessionState).
#[derive(Clone)]
pub struct WebViewSessionState(Retained<AnyObject>);

// ------------------------------------------------------------------ the view

type On<F> = RefCell<Vec<Rc<F>>>;

/// A script call that waits for its answer.
#[derive(Clone)]
struct Asked {
    id: u64,
    world: Option<String>,
    /// Ends the call with an error.
    fail: Rc<dyn Fn()>,
}

#[derive(Default)]
struct Handlers {
    load: On<dyn Fn(&WebView, LoadEvent)>,
    failed: On<dyn Fn(&WebView, LoadEvent, &str, &glib::Error) -> bool>,
    title: On<dyn Fn(&WebView)>,
    uri: On<dyn Fn(&WebView)>,
    progress: On<dyn Fn(&WebView)>,
    loading: On<dyn Fn(&WebView)>,
    audio: On<dyn Fn(&WebView)>,
    ended: On<dyn Fn(&WebView, WebProcessTerminationReason)>,
    create: On<dyn Fn(&WebView, &NavigationAction) -> Option<gtk4::Widget>>,
    policy: On<dyn Fn(&WebView, &PolicyDecision, PolicyDecisionType) -> bool>,
    dialog: On<dyn Fn(&WebView, &ScriptDialog) -> bool>,
    resource: On<dyn Fn(&WebView, &WebResource, &URIRequest)>,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct WebView {
        pub(super) wk: OnceCell<Retained<WKWebView>>,
        pub(super) del: OnceCell<Retained<Delegate>>,
        pub(super) ucm: OnceCell<UserContentManager>,
        pub(super) settings: OnceCell<Settings>,
        pub(super) ses: OnceCell<NetworkSession>,
        pub(super) on: Handlers,
        /// The page's own request, and every request still running (WebKit's number).
        pub(super) main: RefCell<Option<WebResource>>,
        pub(super) running: RefCell<HashMap<u64, WebResource>>,
        /// Method of the request the main frame's answer will be to.
        pub(super) method: RefCell<String>,
        pub(super) muted: Cell<bool>,
        /// Script calls the page has not answered yet.
        pub(super) asked: RefCell<Vec<Asked>>,
        /// The load lite itself asked for by Back, Forward, Reload or a page of the
        /// history, and when; None once WebKit has asked about it.
        pub(super) again: RefCell<Option<(Retained<WKNavigation>, std::time::Instant)>>,
        /// lite ended the page's process itself, and WebKit has not said yet that it ended.
        /// The load last asked for with load_uri, and the ones it replaced (kept, so that
        /// no later load can have the same address in memory): what WebKit still says
        /// about a replaced load is not passed on.
        pub(super) nav_now: RefCell<Option<Retained<WKNavigation>>>,
        pub(super) nav_old: RefCell<Vec<Retained<WKNavigation>>>,
        /// The load asked for and not yet started: it replaces nav_now only once WebKit
        /// starts it (a refused load, a download or a #fragment leaves the old load be).
        pub(super) nav_next: RefCell<Option<Retained<WKNavigation>>>,
        /// When load_uri asked for a load that WebKit has not yet said anything about.
        pub(super) nav_asked: Cell<Option<std::time::Instant>>,
        pub(super) killed: Cell<bool>,
        /// lite has asked for the end of this view's process; the view is not used again.
        pub(super) done_with: Cell<bool>,
        gone: Cell<bool>,
        /// The overlay this view was last put in (its boxes and bars are watched).
        pub(super) over: RefCell<Option<glib::WeakRef<gtk4::Widget>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for WebView {
        const NAME: &'static str = "LiteWkWebView";
        type Type = super::WebView;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for WebView {
        fn constructed(&self) {
            self.parent_constructed();
            let o = self.obj();
            o.set_focusable(true);
            // A press in the page takes GTK's focus from the address bar, so that keys
            // reach the page. The press itself goes on to the WKWebView.
            let g = gtk4::GestureClick::new();
            g.set_button(0);
            g.set_propagation_phase(gtk4::PropagationPhase::Capture);
            let w = o.downgrade();
            g.connect_pressed(move |_, _, _, _| {
                if let Some(w) = w.upgrade() {
                    w.grab_focus();
                }
            });
            o.add_controller(g);
        }
        fn dispose(&self) {
            let Some(k) = self.wk.get() else { return };
            if self.gone.replace(true) {
                return;
            }
            // SAFETY: undoes `make`: observers, delegates and handlers, then the view.
            unsafe {
                if let Some(d) = self.del.get() {
                    for p in keys(k) {
                        k.removeObserver_forKeyPath(d, &ns(p));
                    }
                }
                k.setNavigationDelegate(None);
                k.setUIDelegate(None);
                if responds(k, sel!(_setResourceLoadDelegate:)) {
                    let none: Option<&AnyObject> = None;
                    let _: () = msg_send![&**k, _setResourceLoadDelegate: none];
                }
                if let Some(u) = self.ucm.get() {
                    u.0.wk.removeAllScriptMessageHandlers();
                    u.0.wk.removeAllUserScripts();
                }
                k.stopLoading();
                k.removeFromSuperview();
                if responds(k, sel!(_close)) {
                    let _: () = msg_send![&**k, _close];
                }
            }
            refresh_pids();
        }
    }

    impl WidgetImpl for WebView {
        fn measure(&self, _: gtk4::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }
        fn size_allocate(&self, w: i32, h: i32, b: i32) {
            self.parent_size_allocate(w, h, b);
            self.obj().place_soon();
        }
        fn snapshot(&self, _: &gtk4::Snapshot) {
            self.obj().place_soon();
        }
        fn map(&self) {
            self.parent_map();
            self.obj().watch_overlays();
            self.obj().place_soon();
        }
        fn unmap(&self) {
            self.parent_unmap();
            self.obj().hide_page();
        }
        fn grab_focus(&self) -> bool {
            let ok = self.parent_grab_focus();
            if let Some(k) = self.wk.get() {
                if let Some(w) = k.window() {
                    w.makeFirstResponder(Some(k));
                }
            }
            ok
        }
    }
}

glib::wrapper! {
    pub struct WebView(ObjectSubclass<imp::WebView>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

/// What is watched on the WKWebView.
fn keys(k: &WKWebView) -> Vec<&'static str> {
    let mut v = vec!["URL", "title", "loading", "estimatedProgress"];
    if responds(k, sel!(_isPlayingAudio)) {
        v.push("_isPlayingAudio");
    }
    v
}

/// "Version/18.5 Safari/605.1.15": the end of Safari's name on this Mac. The number is that
/// of the installed Safari; without one, that of the Safari made for this macOS.
fn safari() -> &'static str {
    static S: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    S.get_or_init(|| {
        let v = NSBundle::bundleWithPath(&ns("/Applications/Safari.app"))
            .and_then(|b| b.objectForInfoDictionaryKey(&ns("CFBundleShortVersionString")))
            .and_then(|v| v.downcast::<NSString>().ok())
            .map(|v| v.to_string())
            .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()) && v.chars().all(|c| c.is_ascii_digit() || c == '.'));
        let v = v.unwrap_or_else(|| {
            // macOS 14 came with Safari 17, 15 with 18; from 26 on the numbers are the same.
            let o = NSProcessInfo::processInfo().operatingSystemVersion();
            format!("{}.{}", if o.majorVersion < 26 { o.majorVersion + 3 } else { o.majorVersion }, o.minorVersion)
        });
        format!("Version/{v} Safari/605.1.15")
    })
}

extern "C" {
    fn gdk_macos_surface_get_native_window(surface: *mut gtk4::gdk::ffi::GdkSurface) -> *mut c_void;
}

pub trait WebViewExt {
    fn settings(&self) -> Option<Settings>;
}
impl WebViewExt for WebView {
    fn settings(&self) -> Option<Settings> {
        self.imp().settings.get().cloned()
    }
}

macro_rules! connect {
    ($($n:ident => $f:ident : ($($a:ty),*) $(-> $r:ty)?;)+) => {
        $(pub fn $n(&self, f: impl Fn($($a),*) $(-> $r)? + 'static) {
            self.imp().on.$f.borrow_mut().push(Rc::new(f));
        })+
    };
}

/// Call every handler of a list (a copy, so a handler may add others).
macro_rules! emit {
    ($v:expr, $f:ident $(, $a:expr)*) => {{
        let fs = $v.imp().on.$f.borrow().clone();
        for f in fs { f($v $(, $a)*); }
    }};
}
/// The same for handlers that answer: stops at the first true.
macro_rules! ask {
    ($v:expr, $f:ident $(, $a:expr)*) => {{
        let fs = $v.imp().on.$f.borrow().clone();
        fs.iter().any(|f| f($v $(, $a)*))
    }};
}

impl WebView {
    /// macOS only: a view on `ses` with `ucm`'s scripts and these settings.
    pub fn make(ses: &NetworkSession, ucm: &UserContentManager, st: &Settings) -> WebView {
        let me: WebView = glib::Object::new();
        let m = mt();
        let (w, h) = SIZE.with(|s| s.get());
        // SAFETY: ordinary set-up on the main thread; the delegate outlives its
        // registrations (all undone in `dispose`).
        unsafe {
            let c = WKWebViewConfiguration::new(m);
            c.setUserContentController(&ucm.0.wk);
            c.setWebsiteDataStore(&ses.0.store);
            // WebKitGTK names itself so too; without it many sites serve a page for unknown browsers.
            c.setApplicationNameForUserAgent(Some(&ns(safari())));
            st.apply(&c.preferences());
            let k = WKWebView::initWithFrame_configuration(WKWebView::alloc(m), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h)), &c);
            if st.enables_developer_extras() && responds(&k, sel!(setInspectable:)) {
                k.setInspectable(true);
            }
            let d = Delegate::alloc(m).set_ivars(me.downgrade());
            let d: Retained<Delegate> = msg_send![super(d), init];
            k.setNavigationDelegate(Some(ProtocolObject::from_ref(&*d)));
            k.setUIDelegate(Some(ProtocolObject::from_ref(&*d)));
            if responds(&k, sel!(_setResourceLoadDelegate:)) {
                let _: () = msg_send![&*k, _setResourceLoadDelegate: &*d];
            } else {
                say("lite: this WebKit does not report requests; `net` will be empty");
            }
            for p in keys(&k) {
                k.addObserver_forKeyPath_options_context(&d, &ns(p), NSKeyValueObservingOptions(0), std::ptr::null_mut());
            }
            let i = me.imp();
            let _ = (i.wk.set(k), i.del.set(d), i.ucm.set(ucm.clone()), i.settings.set(st.clone()), i.ses.set(ses.clone()));
        }
        VIEWS.with(|v| {
            let mut v = v.borrow_mut();
            v.retain(|w| w.upgrade().is_some());
            v.push(me.downgrade());
        });
        me.hide_page();
        me
    }

    /// macOS only: the process this page runs in.
    pub fn page_pid(&self) -> Option<i32> {
        let k = self.imp().wk.get()?;
        if !responds(k, sel!(_webProcessIdentifier)) {
            return None;
        }
        // SAFETY: asked first; a pid_t, 0 when there is none.
        let p: i32 = unsafe { msg_send![&**k, _webProcessIdentifier] };
        (p > 0).then_some(p)
    }

    fn wk(&self) -> &WKWebView {
        self.imp().wk.get().expect("made by WebView::make")
    }

    /// lite's own boxes ("This page crashed") and bars over a page are drawn by GTK, under
    /// the WKWebView. The page makes room for them; this asks to be told when they change.
    fn watch_overlays(&self) {
        let Some(p) = self.parent() else { return };
        let same = self.imp().over.borrow().as_ref().and_then(|w| w.upgrade()).map(|o| o == p).unwrap_or(false);
        if same {
            return;
        }
        *self.imp().over.borrow_mut() = Some(p.downgrade());
        for s in self.siblings() {
            let me = self.downgrade();
            s.connect_visible_notify(move |_| if let Some(v) = me.upgrade() { v.place_soon() });
        }
    }

    fn siblings(&self) -> Vec<gtk4::Widget> {
        let mut out = vec![];
        let mut c = self.parent().and_then(|p| p.first_child());
        while let Some(w) = c {
            c = w.next_sibling();
            if w != *self.upcast_ref::<gtk4::Widget>() {
                out.push(w);
            }
        }
        out
    }

    /// Lay the page over this widget once GTK has finished its own layout.
    fn place_soon(&self) {
        let w = self.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(v) = w.upgrade() {
                v.place();
            }
        });
    }

    fn place(&self) {
        let Some(k) = self.imp().wk.get() else { return };
        if !self.is_mapped() || self.width() <= 0 || self.height() <= 0 {
            return;
        }
        let Some(win) = self.ns_window() else { return };
        let Some(root) = self.native() else { return };
        let Some(p) = self.compute_point(root.upcast_ref::<gtk4::Widget>(), &gtk4::graphene::Point::new(0.0, 0.0)) else { return };
        let (tx, ty) = root.surface_transform();
        let Some(content) = win.contentView() else { return };
        // A bar along the top: the page starts below it. A box in the middle: no page.
        let mut bar = 0.0;
        for s in self.siblings().iter().filter(|s| s.is_visible()) {
            if s.valign() == gtk4::Align::Start {
                bar = f64::max(bar, s.height() as f64);
            } else {
                return self.hide_page();
            }
        }
        let (x, mut y) = (p.x() as f64 + tx, p.y() as f64 + ty + bar);
        let (w, h) = (self.width() as f64, (self.height() as f64 - bar).max(1.0));
        if !content.isFlipped() {
            y = content.bounds().size.height - y - h;
        }
        let r = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        // SAFETY: plain property reads and view calls on the main thread.
        unsafe {
            let there = k.superview().map(|s| Retained::as_ptr(&s) == Retained::as_ptr(&content)).unwrap_or(false);
            if !there {
                k.removeFromSuperview();
                content.addSubview(k);
            }
        }
        if k.frame() != r {
            k.setFrame(r);
        }
        SIZE.with(|s| s.set((w, h + bar)));
    }

    /// Out of sight, into the window that is never shown; the page goes on running.
    fn hide_page(&self) {
        let Some(k) = self.imp().wk.get() else { return };
        let (w, h) = SIZE.with(|s| s.get());
        if let Some(c) = holder().contentView() {
            k.removeFromSuperview();
            k.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h)));
            c.addSubview(k);
        }
    }

    fn ns_window(&self) -> Option<Retained<NSWindow>> {
        let s = self.native()?.surface()?;
        // SAFETY: GDK's own call for this; the window lives as long as the surface.
        unsafe {
            let w = gdk_macos_surface_get_native_window(s.as_ptr()) as *mut NSWindow;
            Retained::retain(w)
        }
    }

    connect! {
        connect_load_changed => load: (&WebView, LoadEvent);
        connect_load_failed => failed: (&WebView, LoadEvent, &str, &glib::Error) -> bool;
        connect_title_notify => title: (&WebView);
        connect_uri_notify => uri: (&WebView);
        connect_estimated_load_progress_notify => progress: (&WebView);
        connect_is_loading_notify => loading: (&WebView);
        connect_is_playing_audio_notify => audio: (&WebView);
        connect_web_process_terminated => ended: (&WebView, WebProcessTerminationReason);
        connect_create => create: (&WebView, &NavigationAction) -> Option<gtk4::Widget>;
        connect_decide_policy => policy: (&WebView, &PolicyDecision, PolicyDecisionType) -> bool;
        connect_script_dialog => dialog: (&WebView, &ScriptDialog) -> bool;
        connect_resource_load_started => resource: (&WebView, &WebResource, &URIRequest);
    }

    pub fn user_content_manager(&self) -> Option<UserContentManager> {
        self.imp().ucm.get().cloned()
    }
    pub fn main_resource(&self) -> Option<WebResource> {
        self.imp().main.borrow().clone()
    }

    /// As in WebKitGTK: an address that cannot be read fails like any other load.
    pub fn load_uri(&self, u: &str) {
        let Some(url) = NSURL::URLWithString(&ns(u)) else {
            let (w, u) = (self.downgrade(), u.to_string());
            glib::idle_add_local_once(move || {
                if let Some(v) = w.upgrade() {
                    v.load_failed(LoadEvent::Started, &u, &failed("The URL can’t be shown"));
                }
            });
            return;
        };
        // SAFETY: plain calls. A file: page may read the files beside it, as in WebKitGTK.
        // Read before the load is asked for: afterwards the view names the new address.
        let same_page = u.contains('#') && self.uri().map(|now| now.split('#').next().unwrap_or("") == u.split('#').next().unwrap_or("")).unwrap_or(false);
        let n: Option<Retained<WKNavigation>> = unsafe {
            if url.isFileURL() {
                let dir = url.URLByDeletingLastPathComponent().unwrap_or_else(|| url.clone());
                self.wk().loadFileURL_allowingReadAccessToURL(&url, &dir)
            } else {
                self.wk().loadRequest(&NSURLRequest::requestWithURL(&url))
            }
        };
        // Mac checks of 26 December: a start tab's own about:blank was still on its way
        // when the first address was asked for. WebKit then reported the blank load as
        // cancelled (taken for the new address failing) or as committed (taken for the
        // new page arriving): the first read came back blank or as "did not arrive".
        let imp = self.imp();
        // A #part of the page already shown raises no start, commit or failure.
        if n.is_some() && !same_page {
            imp.nav_asked.set(Some(std::time::Instant::now()));
        }
        // One asked for before this and never started is replaced for good.
        if let Some(old) = imp.nav_next.replace(n) {
            self.retire(old);
        }
    }
    fn retire(&self, old: Retained<WKNavigation>) {
        let mut o = self.imp().nav_old.borrow_mut();
        o.push(old);
        if o.len() > 8 {
            o.remove(0);
        }
    }
    /// WebKit started `n`: if it is the load last asked for, the one before it is replaced.
    fn now_started(&self, n: Option<&WKNavigation>) {
        let imp = self.imp();
        let Some(n) = n else { return };
        let same = |x: &Option<Retained<WKNavigation>>| x.as_ref().map(|x| std::ptr::eq(Retained::as_ptr(x), n as *const WKNavigation)).unwrap_or(false);
        let is_next = same(&imp.nav_next.borrow());
        if is_next {
            let next = imp.nav_next.borrow_mut().take();
            let old = imp.nav_now.replace(next);
            if let Some(old) = old {
                self.retire(old);
            }
        }
        // The wait is for the load asked for: another load's start, commit or failure
        // (the one it replaces, say) does not end it.
        let is_now = same(&imp.nav_now.borrow());
        if is_next || is_now || imp.nav_next.borrow().is_none() {
            imp.nav_asked.set(None);
        }
    }
    /// The load asked for will not be reported on (refused, a download, stopped, process gone).
    fn not_coming(&self) {
        self.imp().nav_asked.set(None);
    }
    /// Is `n` a load that a later load_uri replaced?
    fn superseded(&self, n: Option<&WKNavigation>) -> bool {
        let Some(n) = n else { return false };
        self.imp().nav_old.borrow().iter().any(|o| std::ptr::eq(Retained::as_ptr(o), n as *const WKNavigation))
    }

    /// macOS only: a file of the page that came from WebKit's memory, so that no request
    /// was reported for it; `data` finds its text.
    pub fn resource_at(&self, uri: &str) -> WebResource {
        WebResource::new(self, uri.to_string())
    }

    pub fn uri(&self) -> Option<String> {
        // SAFETY: plain property read.
        unsafe { self.wk().URL() }.and_then(|u| u.absoluteString()).map(|s| s.to_string())
    }
    pub fn title(&self) -> Option<String> {
        // SAFETY: plain property read.
        unsafe { self.wk().title() }.map(|s| s.to_string())
    }
    pub fn is_loading(&self) -> bool {
        // Mac checks of 26 December (traced): on a cold machine the page process takes over
        // a second to start, and until it has WebKit says "not loading" and reports nothing
        // about the load just asked for. Reads took that for a load that had stopped ("did
        // not arrive") or answered with the blank page. A load asked for and not yet heard
        // of counts as loading, for 10 s at most.
        if self.imp().nav_asked.get().map(|t| t.elapsed() < std::time::Duration::from_secs(10)).unwrap_or(false) {
            return true;
        }
        // SAFETY: plain property read.
        unsafe { self.wk().isLoading() }
    }
    pub fn estimated_load_progress(&self) -> f64 {
        // SAFETY: plain property read.
        unsafe { self.wk().estimatedProgress() }
    }
    pub fn zoom_level(&self) -> f64 {
        // SAFETY: plain property read.
        unsafe { self.wk().pageZoom() }
    }
    pub fn reload(&self) {
        // SAFETY: plain call.
        self.asked_again(unsafe { self.wk().reload() });
    }
    /// Remember the load just asked for, so that a form it would send again is known as
    /// one. None: there is nothing to go to, and WebKit will not ask about a load.
    fn asked_again(&self, n: Option<Retained<WKNavigation>>) {
        *self.imp().again.borrow_mut() = n.map(|n| (n, std::time::Instant::now()));
    }
    /// Is `a`, a load of the page itself, the one `asked_again` remembered? Going back
    /// inside a page (pushState) raises no question, so the mark may outlive its load: it
    /// counts only for the very same load, or for 10 s if WebKit does not say which it is.
    fn is_again(&self, a: &WKNavigationAction) -> bool {
        let mut mark = self.imp().again.borrow_mut();
        let Some((n, at)) = mark.as_ref() else { return false };
        let this: Option<Retained<WKNavigation>> = if responds(a, sel!(_mainFrameNavigation)) {
            // SAFETY: asked first; a WKNavigation or nil.
            unsafe { msg_send![a, _mainFrameNavigation] }
        } else {
            None
        };
        let same = match this {
            Some(t) => Retained::as_ptr(&t) == Retained::as_ptr(n),
            None => at.elapsed() < std::time::Duration::from_secs(10),
        };
        if same {
            *mark = None;
        }
        same
    }
    pub fn stop_loading(&self) {
        // SAFETY: plain call.
        unsafe { self.wk().stopLoading() };
        self.not_coming();
    }
    pub fn can_go_back(&self) -> bool {
        // SAFETY: plain property read.
        unsafe { self.wk().canGoBack() }
    }
    pub fn can_go_forward(&self) -> bool {
        // SAFETY: plain property read.
        unsafe { self.wk().canGoForward() }
    }
    pub fn go_back(&self) {
        // SAFETY: plain call.
        self.asked_again(unsafe { self.wk().goBack() });
    }
    pub fn go_forward(&self) {
        // SAFETY: plain call.
        self.asked_again(unsafe { self.wk().goForward() });
    }
    pub fn back_forward_list(&self) -> Option<BackForwardList> {
        // SAFETY: plain property read.
        Some(BackForwardList(unsafe { self.wk().backForwardList() }))
    }
    pub fn go_to_back_forward_list_item(&self, i: &BackForwardListItem) {
        // SAFETY: plain call.
        self.asked_again(unsafe { self.wk().goToBackForwardListItem(&i.0) });
    }

    pub fn session_state(&self) -> Option<WebViewSessionState> {
        let k = self.wk();
        if !responds(k, sel!(_sessionState)) {
            return None;
        }
        // SAFETY: checked above; an object or nil.
        let s: Option<Retained<AnyObject>> = unsafe { msg_send![k, _sessionState] };
        s.map(WebViewSessionState)
    }
    pub fn restore_session_state(&self, s: &WebViewSessionState) {
        let k = self.wk();
        if responds(k, sel!(_restoreSessionState:andNavigate:)) {
            // SAFETY: checked above; `s` came from _sessionState.
            unsafe {
                let _: Option<Retained<AnyObject>> = msg_send![k, _restoreSessionState: &*s.0, andNavigate: false];
            }
        }
    }

    pub fn is_playing_audio(&self) -> bool {
        let k = self.wk();
        // SAFETY: asked first.
        responds(k, sel!(_isPlayingAudio)) && unsafe { msg_send![k, _isPlayingAudio] }
    }
    pub fn is_muted(&self) -> bool {
        self.imp().muted.get()
    }
    pub fn set_is_muted(&self, on: bool) {
        let k = self.wk();
        if responds(k, sel!(_setPageMuted:)) {
            // SAFETY: asked first; the argument is a bit set (1: audio).
            let _: () = unsafe { msg_send![k, _setPageMuted: on as usize] };
            self.imp().muted.set(on);
        }
    }

    /// Ask WebKit to end the page's process (its memory goes back; the tab shows nothing
    /// until loaded). Whether it did end: see `still_there`.
    pub fn terminate_web_process(&self) {
        let k = self.wk();
        self.imp().done_with.set(true);
        if let Some(p) = self.page_pid() {
            ENDING.with(|e| e.borrow_mut().push(p));
        }
        if !responds(k, sel!(_killWebContentProcess)) {
            return say("lite: this WebKit has no call to end a page's process");
        }
        self.imp().killed.set(true);
        // SAFETY: asked first.
        let _: () = unsafe { msg_send![k, _killWebContentProcess] };
        emit!(self, ended, WebProcessTerminationReason::TerminatedByApi);
    }

    /// Run `js` and give back its value.
    pub fn evaluate_javascript(&self, js: &str, w: Option<&str>, _source: Option<&str>, _: Option<&gio::Cancellable>, done: impl FnOnce(Result<Value, glib::Error>) + 'static) {
        let b = answer_block(done, false);
        // SAFETY: the block takes what this call documents.
        unsafe { self.wk().evaluateJavaScript_inFrame_inContentWorld_completionHandler(&ns(js), None, &world(w), Some(&b)) };
    }

    /// Run `body` as an async function and give back what it returns. The page's side
    /// writes the JSON: one string to pass on, and no loss for large answers.
    pub fn call_async_javascript_function(&self, body: &str, given: Option<&glib::Variant>, w: Option<&str>, _source: Option<&str>, _: Option<&gio::Cancellable>, done: impl FnOnce(Result<Value, glib::Error>) + 'static) {
        thread_local! { static NEXT: Cell<u64> = const { Cell::new(1) }; }
        let id = NEXT.with(|n| n.replace(n.get() + 1));
        // The document keeps the numbers of the calls running in it: see `drop_old_calls`.
        let js = format!("const lite_calls = globalThis[{CALLS}] ??= new Set(); lite_calls.add({id}); \
            try {{ return JSON.stringify(await (async () => {{ {body}\n}})()) }} finally {{ lite_calls.delete({id}) }}");
        let slot = Rc::new(Cell::new(Some(done)));
        let late = slot.clone();
        let fail: Rc<dyn Fn()> = Rc::new(move || if let Some(d) = late.take() { d(Err(failed("Unsupported result type"))) });
        self.imp().asked.borrow_mut().push(Asked { id, world: w.map(|w| w.to_string()), fail });
        let me = self.downgrade();
        let b = answer_block(move |r| {
            if let Some(v) = me.upgrade() {
                v.imp().asked.borrow_mut().retain(|c| c.id != id);
            }
            if let Some(d) = slot.take() {
                d(r)
            }
        }, true);
        let given = given.map(args);
        // SAFETY: the arguments are of the kinds this call takes, and so is the block.
        unsafe { self.wk().callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(&ns(&js), given.as_deref(), None, &world(w), Some(&b)) };
    }

    /// A picture of the visible part of the page, one picture point to a page point.
    pub fn snapshot(&self, _: SnapshotRegion, _: SnapshotOptions, _: Option<&gio::Cancellable>, done: impl FnOnce(Result<Shot, glib::Error>) + 'static) {
        let k = self.wk();
        let size = k.bounds().size;
        let slot = Cell::new(Some(done));
        let b = RcBlock::new(move |i: *mut NSImage, e: *mut NSError| {
            cb("picture", || {
                let Some(done) = slot.take() else { return };
                // SAFETY: WebKit passes one of the two, valid during the call.
                done(match unsafe { (i.as_ref(), e.as_ref()) } {
                    (Some(i), _) => png(i, size).map(Shot).ok_or_else(|| failed("the picture could not be written as PNG")),
                    (_, Some(e)) => Err(error(e)),
                    _ => Err(failed("no picture")),
                })
            })
        });
        // SAFETY: plain calls. A hidden page draws no frames, so there is none to wait for.
        unsafe {
            let c = WKSnapshotConfiguration::new(mt());
            c.setAfterScreenUpdates(self.is_mapped());
            k.takeSnapshotWithConfiguration_completionHandler(Some(&c), &b);
        }
    }

    // -------------------------------------------------------------- called by the delegate

    /// A new page is there: calls still waiting in the old one can never be answered, but
    /// WebKit says so only when it next clears its memory. A call made just before may
    /// have started in the new page, so the page is asked which calls run in it. It takes
    /// scripts and gives answers in order: a call made before the question has started, and
    /// one that has finished was answered earlier. What is left and not named is lost.
    fn drop_old_calls(&self) {
        let old = self.imp().asked.borrow().clone();
        let mut worlds: Vec<Option<String>> = vec![];
        for c in &old {
            if !worlds.contains(&c.world) {
                worlds.push(c.world.clone());
            }
        }
        for w in worlds {
            let ids: Vec<u64> = old.iter().filter(|c| c.world == w).map(|c| c.id).collect();
            let me = self.downgrade();
            self.evaluate_javascript(&format!("Array.from(globalThis[{CALLS}] ?? [])"), w.as_deref(), None, None, move |r| {
                let running: Option<Vec<u64>> = r.ok().and_then(|v| v.to_json(0)).and_then(|s| serde_json::from_str(&s).ok());
                let (Some(v), Some(running)) = (me.upgrade(), running) else { return };
                let (lost, left): (Vec<Asked>, Vec<Asked>) =
                    v.imp().asked.take().into_iter().partition(|c| ids.contains(&c.id) && !running.contains(&c.id));
                *v.imp().asked.borrow_mut() = left;
                for c in lost {
                    (c.fail)();
                }
            });
        }
    }

    /// The page's process has gone: what it was still loading will not be reported.
    fn drop_requests(&self) {
        let left = self.imp().running.take();
        for r in left.into_values() {
            r.end(Some(failed("the page's process ended")));
        }
    }

    /// WebKitGTK's order for a load that fails: load-failed, then its error page at the
    /// address that failed (not for a stopped load or one that became a download), then
    /// load-changed "finished". The error page then reports its own start, commit and
    /// finish, there as here (WebKitNavigationClient.cpp); tabs.rs counts on its commit.
    fn load_failed(&self, at: LoadEvent, uri: &str, e: &glib::Error) {
        let taken = ask!(self, failed, at, uri, e);
        let m = e.message();
        if !taken && !m.contains("cancelled") && !m.contains("policy change") {
            let text = glib::markup_escape_text(m);
            let html = format!("<!doctype html><title>Unable to load page</title><h1>Unable to load page</h1><p>Problem occurred while loading the URL {}</p><p>{text}</p>", glib::markup_escape_text(uri));
            let k = self.wk();
            if let (Some(u), true) = (NSURL::URLWithString(&ns(uri)), responds(k, sel!(_loadAlternateHTMLString:baseURL:forUnreachableURL:))) {
                let base: Option<&NSURL> = None;
                // SAFETY: asked first.
                let _: () = unsafe { msg_send![k, _loadAlternateHTMLString: &*ns(&html), baseURL: base, forUnreachableURL: &*u] };
            }
        }
        emit!(self, load, LoadEvent::Finished);
    }

    fn dialog(&self, ty: ScriptDialogType, message: &NSString, default: Option<String>, done: impl FnOnce(bool, Option<String>) + 'static) {
        let d = ScriptDialog(Rc::new(DialogIn {
            ty, message: message.to_string(), default, yes: Cell::new(false), text: RefCell::default(), done: RefCell::new(Some(Box::new(done))),
        }));
        if !ask!(self, dialog, &d) {
            d.show(self.ns_window());
        }
    }

    fn start_resource(&self, uri: String, method: String, accept: &'static str, main: bool) -> WebResource {
        let r = WebResource::new(self, uri.clone());
        if main {
            *self.imp().main.borrow_mut() = Some(r.clone());
        }
        let q = URIRequest { uri, method, accept };
        emit!(self, resource, &r, &q);
        r
    }
}

/// Where a document keeps the numbers of lite's calls running in it (a symbol: no element's
/// id or name can stand in for it).
const CALLS: &str = "Symbol.for('lite calls')";

/// The block for a script's answer. `json`: the script itself returned JSON text.
fn answer_block(done: impl FnOnce(Result<Value, glib::Error>) + 'static, json: bool) -> RcBlock<dyn Fn(*mut AnyObject, *mut NSError)> {
    let slot = Cell::new(Some(done));
    RcBlock::new(move |o: *mut AnyObject, e: *mut NSError| {
        cb("script answer", || {
            let Some(done) = slot.take() else { return };
            // SAFETY: WebKit passes objects valid during the call, or nil.
            let (o, e) = unsafe { (o.as_ref(), e.as_ref()) };
            done(match (o, e) {
                // The script ran; its last value (an element, say) has no plain form.
                (_, Some(e)) if !json && e.domain().to_string() == "WKErrorDomain" && e.code() == 5 => Ok(Value(None)),
                (_, Some(e)) => Err(js_error(e)),
                (Some(o), _) if json => Ok(Value(o.downcast_ref::<NSString>().map(|s| s.to_string().into()))),
                (o, _) => Ok(Value::from_obj(o)),
            })
        })
    })
}

pub struct Shot(Vec<u8>);
impl Shot {
    pub fn save_to_png(&self, p: &str) -> std::io::Result<()> {
        std::fs::write(p, &self.0)
    }
}

/// `i` drawn at `size` points, one pixel each (a Retina screen gives pictures twice that).
fn png(i: &NSImage, size: NSSize) -> Option<Vec<u8>> {
    let (w, h) = (size.width.round() as isize, size.height.round() as isize);
    // SAFETY: AppKit makes the pixel store itself (no planes given); drawing is on the main thread.
    unsafe {
        let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), w, h, 8, 4, true, false, NSDeviceRGBColorSpace, 0, 0)?;
        let g = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&g));
        i.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w as f64, h as f64)));
        g.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();
        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()).map(|d| d.to_vec())
    }
}

// ------------------------------------------------------------------ the delegate

/// The kinds in WebKit's _WKResourceLoadInfo.h that `net` tells apart, as Accept headers.
/// Counted from 0 there: 0 ApplicationManifest, 1 Beacon, 2 CSPReport, 3 Document, 4 Image,
/// 5 Fetch, 6 Font, 7 Media, 8 Object, 9 Ping, 10 Script, 11 Stylesheet, 12 XMLHTTPRequest,
/// 13 XSLT, -1 Other.
fn accept_of(kind: isize) -> &'static str {
    match kind {
        3 => "text/html",
        4 => "image/",
        11 => "text/css",
        _ => "",
    }
}

/// WebKit's number of a request; None if this WebKit does not give one.
fn load_id(info: &AnyObject) -> Option<u64> {
    // SAFETY: asked first; a uint64_t property of _WKResourceLoadInfo.
    responds(info, sel!(resourceLoadID)).then(|| unsafe { msg_send![info, resourceLoadID] })
}

define_class!(
    // SAFETY: NSObject has no subclassing rules; every method matches the protocol (or,
    // for the private ones, WebKit's published source) in name and types.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LiteWebDelegate"]
    #[ivars = glib::WeakRef<WebView>]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl WKNavigationDelegate for Delegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:preferences:decisionHandler:))]
        fn decide_action(&self, _k: &WKWebView, a: &WKNavigationAction, p: &WKWebpagePreferences, done: &DynBlock<dyn Fn(WKNavigationActionPolicy, std::ptr::NonNull<WKWebpagePreferences>)>) {
            let mut say = WKNavigationActionPolicy::Cancel;
            cb("navigation policy", || {
                let Some(v) = self.ivars().upgrade() else { return };
                let mut act = NavigationAction::from_wk(a);
                // SAFETY: plain property reads and one setter.
                unsafe {
                    let target = a.targetFrame();
                    let main = target.as_ref().map(|t| t.isMainFrame()).unwrap_or(false);
                    trace(|| format!("  {} {:?} {} main {main}", act.request.method, act.ty, act.request.uri));
                    // A form sent again must be known as one, whatever name WebKit gives it.
                    if main && v.is_again(a) && act.request.method.eq_ignore_ascii_case("POST") {
                        act.ty = NavigationType::FormResubmitted;
                    }
                    let kind = if target.is_none() { PolicyDecisionType::NewWindowAction } else { PolicyDecisionType::NavigationAction };
                    if main {
                        *v.imp().method.borrow_mut() = act.request.method.clone();
                    }
                    let d = PolicyDecision { what: Box::new(NavigationPolicyDecision(act)), main, ignored: Cell::new(false) };
                    ask!(&v, policy, &d, kind);
                    if d.ignored.get() {
                        if main {
                            v.not_coming();
                        }
                        return;
                    }
                    say = if a.shouldPerformDownload() { WKNavigationActionPolicy::Download } else { WKNavigationActionPolicy::Allow };
                    if main && a.shouldPerformDownload() {
                        v.not_coming();
                    }
                    // lite's own scripts run in any case: this is about the page's.
                    let on = v.imp().settings.get().map(|s| s.enables_javascript() && s.enables_javascript_markup()).unwrap_or(true);
                    p.setAllowsContentJavaScript(on);
                }
            });
            done.call((say, std::ptr::NonNull::from(p)));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(&self, _k: &WKWebView, r: &WKNavigationResponse, done: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>) {
            let mut say = WKNavigationResponsePolicy::Allow;
            cb("response policy", || {
                let Some(v) = self.ivars().upgrade() else { return };
                // SAFETY: plain property reads.
                let (main, resp, can) = unsafe { (r.isForMainFrame(), URIResponse::from_ns(&r.response()), r.canShowMIMEType()) };
                let method = if main { v.imp().method.borrow().clone() } else { "GET".into() };
                let request = URIRequest { uri: resp.uri.clone(), method, accept: "" };
                let attached = resp.attachment;
                let d = PolicyDecision { what: Box::new(ResponsePolicyDecision { main, request, response: resp }), main, ignored: Cell::new(false) };
                ask!(&v, policy, &d, PolicyDecisionType::Response);
                if d.ignored.get() {
                    say = WKNavigationResponsePolicy::Cancel;
                } else if attached || !can {
                    say = WKNavigationResponsePolicy::Download;
                }
            });
            done.call((say,));
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn started(&self, _k: &WKWebView, _n: Option<&WKNavigation>) {
            cb("load started", || if let Some(v) = self.ivars().upgrade().filter(|v| !v.superseded(_n)) {
                v.now_started(_n);
                v.imp().killed.set(false);
                emit!(&v, load, LoadEvent::Started)
            });
        }
        #[unsafe(method(webView:didReceiveServerRedirectForProvisionalNavigation:))]
        fn redirected(&self, _k: &WKWebView, _n: Option<&WKNavigation>) {
            cb("load redirected", || if let Some(v) = self.ivars().upgrade().filter(|v| !v.superseded(_n)) { emit!(&v, load, LoadEvent::Redirected) });
        }
        #[unsafe(method(webView:didCommitNavigation:))]
        fn committed(&self, _k: &WKWebView, _n: Option<&WKNavigation>) {
            cb("load committed", || if let Some(v) = self.ivars().upgrade().filter(|v| !v.superseded(_n)) {
                v.now_started(_n);
                refresh_pids();
                v.imp().killed.set(false);
                v.drop_old_calls();
                emit!(&v, load, LoadEvent::Committed)
            });
        }
        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, _k: &WKWebView, _n: Option<&WKNavigation>) {
            cb("load finished", || if let Some(v) = self.ivars().upgrade().filter(|v| !v.superseded(_n)) {
                refresh_pids();
                emit!(&v, load, LoadEvent::Finished)
            });
        }
        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed_early(&self, _k: &WKWebView, _n: Option<&WKNavigation>, e: &NSError) {
            cb("load failed", || if let Some(v) = self.ivars().upgrade().filter(|v| !v.superseded(_n)) {
                v.now_started(_n);
                let u = failing_url(e).or_else(|| v.uri()).unwrap_or_default();
                v.load_failed(LoadEvent::Started, &u, &error(e))
            });
        }
        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed_late(&self, _k: &WKWebView, _n: Option<&WKNavigation>, e: &NSError) {
            cb("load failed", || if let Some(v) = self.ivars().upgrade().filter(|v| !v.superseded(_n)) {
                let u = failing_url(e).or_else(|| v.uri()).unwrap_or_default();
                // Part of the page is shown already: no error page over it.
                let e = error(e);
                ask!(&v, failed, LoadEvent::Committed, &u, &e);
                emit!(&v, load, LoadEvent::Finished);
            });
        }
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn ended(&self, _k: &WKWebView) {
            cb("page process ended", || if let Some(v) = self.ivars().upgrade() {
                v.not_coming();
                refresh_pids();
                v.drop_requests();
                // One ending that lite asked for is told once; the next is a crash.
                if !v.imp().killed.replace(false) {
                    emit!(&v, ended, WebProcessTerminationReason::Crashed)
                }
            });
        }
        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_download(&self, _k: &WKWebView, a: &WKNavigationAction, d: &WKDownload) {
            cb("download started", || if let Some(s) = self.ivars().upgrade().and_then(|v| v.imp().ses.get().cloned()) {
                // SAFETY: plain property read.
                s.begin(d, { let q = unsafe { a.request() }; URIRequest::from_ns(&q).uri })
            });
        }
        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_download(&self, _k: &WKWebView, r: &WKNavigationResponse, d: &WKDownload) {
            cb("download started", || if let Some(s) = self.ivars().upgrade().and_then(|v| v.imp().ses.get().cloned()) {
                // SAFETY: plain property read.
                s.begin(d, { let q = unsafe { r.response() }; URIResponse::from_ns(&q).uri })
            });
        }
    }

    unsafe impl WKUIDelegate for Delegate {
        // Always nil: lite opens the address as a tab of its own.
        #[unsafe(method(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create(&self, _k: &WKWebView, _c: &WKWebViewConfiguration, a: &WKNavigationAction, _f: &WKWindowFeatures) -> *mut WKWebView {
            cb("new window", || if let Some(v) = self.ivars().upgrade() {
                let act = NavigationAction::from_wk(a);
                let fs = v.imp().on.create.borrow().clone();
                for f in fs { f(&v, &act); }
            });
            std::ptr::null_mut()
        }
        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(&self, _k: &WKWebView, m: &NSString, _f: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
            let done = done.copy();
            cb("alert", || match self.ivars().upgrade() {
                Some(v) => v.dialog(ScriptDialogType::Alert, m, None, move |_, _| done.call(())),
                None => done.call(()),
            });
        }
        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(&self, _k: &WKWebView, m: &NSString, _f: &WKFrameInfo, done: &DynBlock<dyn Fn(Bool)>) {
            let done = done.copy();
            cb("confirm", || match self.ivars().upgrade() {
                Some(v) => v.dialog(ScriptDialogType::Confirm, m, None, move |ok, _| done.call((Bool::new(ok),))),
                None => done.call((Bool::NO,)),
            });
        }
        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(&self, _k: &WKWebView, m: &NSString, def: Option<&NSString>, _f: &WKFrameInfo, done: &DynBlock<dyn Fn(*mut NSString)>) {
            let done = done.copy();
            cb("prompt", || match self.ivars().upgrade() {
                Some(v) => v.dialog(ScriptDialogType::Prompt, m, def.map(|d| d.to_string()), move |_, t| match t {
                    Some(t) => { let t = ns(&t); done.call((Retained::as_ptr(&t) as *mut NSString,)) }
                    None => done.call((std::ptr::null_mut(),)),
                }),
                None => done.call((std::ptr::null_mut(),)),
            });
        }
        // No camera or microphone for pages (as on Linux).
        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn capture(&self, _k: &WKWebView, _o: &WKSecurityOrigin, _f: &WKFrameInfo, _t: WKMediaCaptureType, done: &DynBlock<dyn Fn(WKPermissionDecision)>) {
            done.call((WKPermissionDecision::Deny,));
        }
        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn choose(&self, _k: &WKWebView, p: &WKOpenPanelParameters, _f: &WKFrameInfo, done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>) {
            let done = done.copy();
            // Only for a person at a shown page; nobody could answer it elsewhere.
            let win = self.ivars().upgrade().filter(|v| v.is_mapped()).and_then(|v| v.ns_window());
            let Some(win) = win else { return done.call((std::ptr::null_mut(),)) };
            let panel = NSOpenPanel::openPanel(mt());
            // SAFETY: plain property reads.
            unsafe {
                panel.setAllowsMultipleSelection(p.allowsMultipleSelection());
                panel.setCanChooseDirectories(p.allowsDirectories());
            }
            let p2 = panel.clone();
            let b = RcBlock::new(move |r: NSModalResponse| {
                cb("file chosen", || {
                    let urls = (r == NSModalResponseOK).then(|| p2.URLs());
                    done.call((urls.as_ref().map(|u| Retained::as_ptr(u) as *mut _).unwrap_or(std::ptr::null_mut()),));
                })
            });
            panel.beginSheetModalForWindow_completionHandler(&win, &b);
        }
    }

    // Private or untyped calls.
    impl Delegate {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe(&self, key: Option<&NSString>, _o: Option<&AnyObject>, _c: Option<&AnyObject>, _x: *mut c_void) {
            let key = key.map(|k| k.to_string()).unwrap_or_default();
            cb("page state", || if let Some(v) = self.ivars().upgrade() {
                match key.as_str() {
                    "URL" => emit!(&v, uri),
                    "title" => emit!(&v, title),
                    "loading" => emit!(&v, loading),
                    "estimatedProgress" => emit!(&v, progress),
                    _ => emit!(&v, audio),
                }
            });
        }

        #[unsafe(method(_webView:runBeforeUnloadConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn before_unload(&self, _k: &WKWebView, m: &NSString, _f: &WKFrameInfo, done: &DynBlock<dyn Fn(Bool)>) {
            let done = done.copy();
            cb("leave page", || match self.ivars().upgrade() {
                Some(v) => v.dialog(ScriptDialogType::BeforeUnloadConfirm, m, None, move |ok, _| done.call((Bool::new(ok),))),
                None => done.call((Bool::YES,)),
            });
        }

        // A request the filters stopped. It never reaches the network process, so it is
        // told to lite here as one that started and failed.
        #[unsafe(method(_webView:contentRuleListWithIdentifier:performedAction:forURL:))]
        fn filtered(&self, _k: &WKWebView, _id: &NSString, act: &AnyObject, url: &NSURL) {
            cb("request blocked", || {
                // SAFETY: asked first; a BOOL property of _WKContentRuleListAction.
                let blocked = responds(act, sel!(blockedLoad)) && unsafe { msg_send![act, blockedLoad] };
                let (Some(v), true) = (self.ivars().upgrade(), blocked) else { return };
                let u = url.absoluteString().map(|s| s.to_string()).unwrap_or_default();
                v.start_resource(u, "GET".into(), "", false).end(Some(failed("The URL was blocked by a content blocker")));
            });
        }

        #[unsafe(method(webView:resourceLoad:didSendRequest:))]
        fn res_sent(&self, _k: &WKWebView, info: &AnyObject, q: &NSURLRequest) {
            cb("request sent", || if let Some(v) = self.ivars().upgrade() {
                // Without its number a request could never be seen to end: not listed.
                let Some(id) = load_id(info) else { return };
                // SAFETY: asked first; properties of _WKResourceLoadInfo. -1: not known.
                let kind: isize = if responds(info, sel!(resourceType)) { unsafe { msg_send![info, resourceType] } } else { -1 };
                if v.imp().running.borrow().contains_key(&id) {
                    return; // the same load again, after a redirect
                }
                let q = URIRequest::from_ns(q);
                let top = if responds(info, sel!(parentFrame)) {
                    // SAFETY: as above.
                    let parent: Option<Retained<AnyObject>> = unsafe { msg_send![info, parentFrame] };
                    parent.is_none()
                } else {
                    v.uri().as_deref() == Some(q.uri.as_str())
                };
                let r = v.start_resource(q.uri, q.method, accept_of(kind), kind == 3 && top);
                v.imp().running.borrow_mut().insert(id, r);
            });
        }
        #[unsafe(method(webView:resourceLoad:didPerformHTTPRedirection:newRequest:))]
        fn res_moved(&self, _k: &WKWebView, info: &AnyObject, _r: &NSURLResponse, q: &NSURLRequest) {
            cb("request redirected", || if let Some(v) = self.ivars().upgrade() {
                let Some(id) = load_id(info) else { return };
                let r = v.imp().running.borrow().get(&id).cloned();
                let q = URIRequest::from_ns(q);
                if let Some(r) = r {
                    if v.main_resource().as_ref() == Some(&r) {
                        *v.imp().method.borrow_mut() = q.method;
                    }
                    *r.0.uri.borrow_mut() = q.uri;
                }
            });
        }
        #[unsafe(method(webView:resourceLoad:didReceiveResponse:))]
        fn res_answered(&self, _k: &WKWebView, info: &AnyObject, resp: &NSURLResponse) {
            cb("request answered", || if let Some(v) = self.ivars().upgrade() {
                let Some(id) = load_id(info) else { return };
                let r = v.imp().running.borrow().get(&id).cloned();
                if let Some(r) = r {
                    r.answer(URIResponse::from_ns(resp));
                }
            });
        }
        #[unsafe(method(webView:resourceLoad:didCompleteWithError:response:))]
        fn res_done(&self, _k: &WKWebView, info: &AnyObject, e: Option<&NSError>, resp: Option<&NSURLResponse>) {
            cb("request finished", || if let Some(v) = self.ivars().upgrade() {
                let Some(id) = load_id(info) else { return };
                let r = v.imp().running.borrow_mut().remove(&id);
                if let Some(r) = r {
                    if let (Some(resp), None) = (resp, r.response()) {
                        r.answer(URIResponse::from_ns(resp));
                    }
                    r.end(e.map(error));
                }
            });
        }
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn values() {
        let d = glib::VariantDict::new(None);
        d.insert_value("n", &3f64.to_variant());
        d.insert_value("name", &"a \"b\" é".to_variant());
        d.insert_value("on", &true.to_variant());
        d.insert_value("list", &vec!["x", "y"].to_variant());
        assert_eq!(to_json(&args(&d.end()), 0), serde_json::json!({"n": 3, "name": "a \"b\" é", "on": true, "list": ["x", "y"]}));
        let n = |f: f64| -> Retained<AnyObject> { NSNumber::new_f64(f).into() };
        let l = NSArray::from_retained_slice(&[n(1.5), n(f64::NAN), n(2.0), n(f64::INFINITY), NSNull::null().into()]);
        assert_eq!(Value::from_obj(Some(&l)).to_json(0).as_deref(), Some("[1.5,null,2,null,null]"));
    }
}

/// WebKit's helper processes as last listed (pages, network, graphics), kept for quit:
/// by the time lite exits its views have gone and can no longer be asked.
static HELPERS: std::sync::Mutex<Vec<i32>> = std::sync::Mutex::new(Vec::new());

/// At the start of quit, while the views still exist: remember their processes.
pub fn note_webkit_helpers() {
    let now = pids_now();
    if let Ok(mut h) = HELPERS.lock() {
        h.extend(now);
    }
}

/// Before lite exits on macOS: end WebKit's helpers. launchd starts them, so they are not
/// our children; they normally go by themselves when lite does, but a page and the network
/// process were seen alive 10 s after quit (Mac runs of 26 December). Only a process that
/// is still WebKit's is signalled (its number may have been given to another since).
pub fn end_webkit_helpers() {
    let mut all = pids_now();
    if let Ok(h) = HELPERS.lock() {
        all.extend(h.iter());
    }
    all.sort();
    all.dedup();
    // Mac run of 26 December: ending the network process at once lost a cookie it had not
    // yet written. Page and graphics processes end now; all of them, the network process
    // included, are ended 5 s from now by a small shell that outlives lite, if still there.
    let mut later: Vec<String> = vec![];
    for p in all {
        let mut path = [0u8; 4096];
        // SAFETY: the buffer is ours and its size is given.
        let k = unsafe { libc::proc_pidpath(p, path.as_mut_ptr().cast(), path.len() as u32) };
        let name = String::from_utf8_lossy(&path[..k.max(0) as usize]).to_string();
        {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "lite: quit helpers: {p} {}", name.rsplit('/').next().unwrap_or(""));
        }
        if p <= 1 || !name.contains("com.apple.WebKit.") {
            continue;
        }
        later.push(p.to_string());
        if !name.contains("Networking") {
            // SAFETY: a signal to a process just seen to be one of WebKit's that we listed.
            unsafe { libc::kill(p, libc::SIGKILL) };
        }
    }
    if !later.is_empty() {
        // Checked again by name before the signal: the number may belong to another by then.
        let sh = format!(
            "sleep 5; for p in {}; do case \"$(ps -o comm= -p $p 2>/dev/null)\" in *com.apple.WebKit*) kill -9 $p;; esac; done",
            later.join(" ")
        );
        let _ = std::process::Command::new("/bin/sh")
            .args(["-c", &sh])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}
