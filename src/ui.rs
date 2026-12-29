//! Window, tab strip and address bar (A3). Plain GTK widgets, no extra theme.

use crate::tabs::App;
use gtk4::prelude::*;
use gtk4::{gdk, glib};
use std::rc::Rc;
use webkit6::prelude::*;

pub struct Ui {
    pub win: gtk4::Window,
    pub stack: gtk4::Stack,
    pub strip: gtk4::Box,
    pub addr: gtk4::Entry,
    pub mem_label: gtk4::Label,
    pub back: gtk4::Button,
    pub fwd: gtk4::Button,
    pub reload: gtk4::Button,
    pub new_tab: gtk4::Button,
    /// Round 3: script mode for the shown site (kept internally for tests; surfaced in ⋮ menu).
    pub mode: gtk4::DropDown,
}

static INCOGNITO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_incognito(on: bool) {
    INCOGNITO.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn is_incognito() -> bool {
    INCOGNITO.load(std::sync::atomic::Ordering::Relaxed)
}

const CSS: &str = "
.tab { padding: 2px 6px; border-radius: 6px; min-width: 0; }
.tab.current { background: alpha(@accent_bg_color, 0.25); }
.mem { font-feature-settings: 'tnum'; margin: 0 8px; opacity: 0.8; }
.crash { background: alpha(black, 0.75); color: white; padding: 24px; border-radius: 12px; }
.signin { background: #e5a50a; color: black; padding: 6px 12px; }
.profiles .heading { font-weight: bold; }
.incognito-badge { background: #5b21b6; color: #f5f3ff; border-radius: 999px; padding: 2px 9px; font-size: 0.78em; font-weight: 700; margin: 0 4px; }
.bmbar { padding: 2px 6px 4px 6px; border-bottom: 1px solid alpha(currentColor, 0.08); }
.bmchip { padding: 2px 8px; border-radius: 6px; font-size: 0.84em; }
.bmchip:hover { background: alpha(currentColor, 0.08); }
.menu-section { font-size: 0.76em; font-weight: 700; opacity: 0.65; margin-top: 4px; }
.menu-item { padding: 5px 8px; border-radius: 6px; }
.menu-sub { font-size: 0.78em; opacity: 0.68; }
.splitbar { padding: 4px 6px; border-bottom: 1px solid alpha(currentColor, 0.1); }
";

/// Apple White & Vercel monochrome toolbar & tab chrome (LITE_UI_POLISH=off keeps the older flat look).
const POLISH_CSS: &str = "
window.lite-win {
  background-color: #f5f5f7; color: #1c1c1e;
  font-family: \"Adwaita Sans\", \"Noto Sans\", sans-serif;
}
.litebar { padding: 6px 10px 5px 10px; background-color: #f5f5f7; }
.litebar > button, .litebar > menubutton > button {
  min-width: 32px; min-height: 32px; padding: 0; border-radius: 9px;
  background-color: transparent; background-image: none; border: none; box-shadow: none;
  color: #52525b;
  transition: background-color 120ms ease-out, color 120ms ease-out, transform 100ms ease-out;
}
.litebar > button:hover, .litebar > menubutton > button:hover {
  background-color: rgba(0, 0, 0, 0.06); color: #111111;
}
.litebar > button:active, .litebar > menubutton > button:active {
  transform: scale(0.94); background-color: rgba(0, 0, 0, 0.10);
}
.litebar > button:disabled, .litebar > menubutton > button:disabled { opacity: 0.30; }
.litebar > button:focus-visible, .litebar > menubutton > button:focus-visible {
  outline: 2px solid rgba(17, 17, 17, 0.45); outline-offset: -1px;
}
.litebar > button.star-on { color: #b45309; }
.litebar > button.star-on:hover { color: #92400e; background-color: rgba(180, 83, 9, 0.10); }
entry.addr {
  min-height: 32px; border-radius: 999px; padding-left: 14px; padding-right: 14px;
  background-color: #ffffff; background-image: none; color: #111111; caret-color: #111111;
  border: 1px solid rgba(0, 0, 0, 0.11);
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.04);
  transition: box-shadow 150ms ease-out, background-color 150ms ease-out, border-color 150ms ease-out;
}
entry.addr:hover { background-color: #ffffff; border-color: rgba(0, 0, 0, 0.20); }
entry.addr:focus-within {
  background-color: #ffffff; border-color: #111111;
  box-shadow: 0 0 0 3px rgba(17, 17, 17, 0.10);
}
entry.addr > text > placeholder { color: #8e8e93; }
entry.addr > progress > trough > progress { min-height: 2px; border-radius: 1px; background-color: #111111; }
.tabstrip { padding: 4px 10px 6px 10px; background-color: #f5f5f7; border-bottom: 1px solid rgba(0, 0, 0, 0.08); }
.tab {
  padding: 4px 8px 4px 11px; border-radius: 9px; min-height: 26px; min-width: 44px;
  background-color: transparent; border: 1px solid transparent; color: #6e6e73;
  transition: background-color 120ms ease-out, color 120ms ease-out, transform 100ms ease-out;
}
.tab:hover { background-color: rgba(0, 0, 0, 0.05); color: #1c1c1e; }
.tab:active { transform: scale(0.97); }
.tab.current {
  background-color: #ffffff; color: #111111; font-weight: 500;
  border: 1px solid rgba(0, 0, 0, 0.10);
  box-shadow: 0 1px 3px rgba(0, 0, 0, 0.06);
}
.tab.current:hover { background-color: #ffffff; }
.tab:focus-visible { outline: 2px solid rgba(17, 17, 17, 0.45); outline-offset: -2px; }
.tab > button {
  min-width: 18px; min-height: 18px; padding: 0; border-radius: 999px;
  background-color: transparent; background-image: none; border: none; color: inherit; opacity: 0.58;
}
.tab > button:hover { opacity: 1.0; background-color: rgba(0, 0, 0, 0.09); }
.mem {
  font-feature-settings: 'tnum'; font-size: 0.82em; font-weight: 600; opacity: 1.0;
  margin: 0 4px; padding: 3px 10px; border-radius: 999px;
  background-color: #ffffff; color: #1c1c1e;
  border: 1px solid rgba(0, 0, 0, 0.10);
}
.bmbar { background-color: #f5f5f7; padding: 3px 10px 5px 10px; border-bottom: 1px solid rgba(0, 0, 0, 0.08); }
.bmchip { color: #52525b; border-radius: 7px; padding: 3px 9px; }
.bmchip:hover { background-color: rgba(0, 0, 0, 0.06); color: #111111; }
.splitbar { background-color: #f5f5f7; padding: 5px 10px; border-bottom: 1px solid rgba(0, 0, 0, 0.08); }
.incognito-badge {
  background-color: #1c1c1e; color: #ffffff;
  border: 1px solid #1c1c1e;
  border-radius: 999px; padding: 3px 10px; font-size: 0.78em; font-weight: 700; margin: 0 4px;
}
popover > contents {
  background-color: #ffffff; color: #1c1c1e;
  border: 1px solid rgba(0, 0, 0, 0.12); border-radius: 14px;
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.14);
}
popover entry, popover searchentry {
  background-color: #f5f5f7; color: #111111; border: 1px solid rgba(0, 0, 0, 0.10);
}
popover list, popover listview {
  background-color: transparent; color: #1c1c1e;
}
popover row {
  background-color: transparent; color: #1c1c1e;
  border-radius: 8px; padding: 6px 10px;
}
popover row label { color: #1c1c1e; }
popover row label.dim-label { color: #6e6e73; opacity: 1.0; }
popover row:hover { background-color: #f5f5f7; color: #111111; }
popover row:selected { background-color: #ececef; color: #111111; }
popover row:selected label { color: #111111; }
popover row:selected label.dim-label { color: #52525b; }
.sidebar {
  background-color: #efeff2;
  border-right: 1px solid rgba(0, 0, 0, 0.08);
  padding: 6px;
}
.sidebar-head { padding: 2px 4px 6px 6px; border-bottom: 1px solid rgba(0, 0, 0, 0.08); }
.sidebar-title { font-size: 0.78em; font-weight: 700; color: #6e6e73; letter-spacing: 0.05em; }
.sidebar-btn {
  min-width: 24px; min-height: 24px; padding: 0; border-radius: 7px;
  color: #6e6e73; background: transparent; border: none;
}
.sidebar-btn:hover { background-color: rgba(0, 0, 0, 0.07); color: #111111; }
.sidebar-btn.active { background-color: #111111; color: #ffffff; }
.tabstrip.vertical {
  border-bottom: none; padding: 6px 0 6px 0; background-color: transparent;
}
.tabstrip.vertical .tab {
  padding: 6px 8px 6px 10px; min-height: 30px; margin-bottom: 2px;
}
.tab.tab-asleep { opacity: 0.62; }
.tab.tab-frozen { opacity: 0.78; }
.stack-head {
  padding: 4px 8px; border-radius: 7px; font-size: 0.75em; font-weight: 700;
  color: #1c1c1e; background-color: #ffffff;
  border: 1px solid rgba(0, 0, 0, 0.10); margin: 4px 0 2px 0;
}
.stack-head:hover { background-color: rgba(0, 0, 0, 0.04); }
.palette-row { padding: 7px 10px; border-radius: 8px; }
.palette-row-sub { font-size: 0.76em; color: #6e6e73; }
.palette-row-end {
  font-size: 0.72em; color: #3f3f46; background-color: #f0f0f3;
  border: 1px solid rgba(0, 0, 0, 0.08);
  border-radius: 6px; padding: 2px 7px;
}
";

/// prod9 (H5): LITE_UI_POLISH=off (or LITE_PROD9=off) keeps the prod8 look.
pub fn polish_on() -> bool {
    crate::tabs::prod9("LITE_UI_POLISH")
}

pub fn build() -> Ui {
    let title = if is_incognito() { "lite — Incognito" } else { "lite" };
    let win = gtk4::Window::builder().title(title).default_width(1280).default_height(800).build();
    win.add_css_class("lite-win");
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(CSS);
    if let Some(d) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(&d, &provider, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
    if polish_on() {
        let p2 = gtk4::CssProvider::new();
        p2.load_from_string(POLISH_CSS);
        if let Some(d) = gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(&d, &p2, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
        }
    }
    let back = gtk4::Button::from_icon_name("go-previous-symbolic");
    back.set_tooltip_text(Some("Back (Alt+Left · Right-click for recent sites)"));
    let fwd = gtk4::Button::from_icon_name("go-next-symbolic");
    fwd.set_tooltip_text(Some("Forward (Alt+Right)"));
    let reload = gtk4::Button::from_icon_name("view-refresh-symbolic");
    reload.set_tooltip_text(Some("Reload (F5)"));
    let addr = gtk4::Entry::builder().hexpand(true).placeholder_text("Search or enter address").build();
    let mem_label = gtk4::Label::new(Some("- MB"));
    mem_label.add_css_class("mem");
    mem_label.set_tooltip_text(Some("lite's total memory (see litectl mem for what it counts)"));
    // Keep DropDown hidden in the toolbar so existing internal tests stay 100% compatible;
    // users control site scripts and tracker blocking from the clean ⋮ menu.
    let mode = gtk4::DropDown::from_strings(&["Full", "Light", "No scripts"]);
    if !crate::signed::agent_only() {
        if let Some(l) = mode.model().and_then(|m| m.downcast::<gtk4::StringList>().ok()) {
            l.append(BLOCK_TEXT[0]);
        }
    }
    mode.set_visible(false);
    let new_tab = gtk4::Button::from_icon_name("tab-new-symbolic");
    new_tab.set_tooltip_text(Some("New tab (Ctrl+T)"));
    let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    bar.add_css_class("litebar");
    addr.add_css_class("addr");
    // Spacer keeps right-side toolbar icons aligned when the address bar is hidden on the Home page.
    let addr_spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    addr_spacer.set_hexpand(true);
    addr_spacer.set_visible(false);
    ADDR_SPACER.with(|s| *s.borrow_mut() = Some(addr_spacer.clone()));
    for w in [back.upcast_ref::<gtk4::Widget>(), fwd.upcast_ref(), reload.upcast_ref(), addr.upcast_ref(), addr_spacer.upcast_ref(), mode.upcast_ref(), mem_label.upcast_ref(), new_tab.upcast_ref()] {
        bar.append(w);
    }
    if is_incognito() {
        let badge = gtk4::Label::new(Some("Incognito"));
        badge.add_css_class("incognito-badge");
        badge.set_tooltip_text(Some("No history, cookies, cache, or bookmarks are saved in this window"));
        bar.insert_child_after(&badge, Some(&reload));
    }
    let strip = gtk4::Box::new(gtk4::Orientation::Horizontal, 3);
    strip.set_hexpand(true);
    strip.add_css_class("tabstrip");
    let strip_scroll = gtk4::ScrolledWindow::builder()
        .child(&strip)
        .vscrollbar_policy(gtk4::PolicyType::Never)
        .hscrollbar_policy(gtk4::PolicyType::Automatic)
        .hexpand(true)
        .build();
    let bmbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    bmbar.add_css_class("bmbar");
    bmbar.set_visible(false);
    BMBAR.with(|b| *b.borrow_mut() = Some(bmbar.clone()));

    let top_strip_slot = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
    top_strip_slot.append(&strip_scroll);
    let strip_new = gtk4::Button::from_icon_name("list-add-symbolic");
    strip_new.add_css_class("flat");
    strip_new.add_css_class("sidebar-btn");
    strip_new.set_tooltip_text(Some("New tab (Ctrl+T)"));
    strip_new.set_valign(gtk4::Align::Center);
    strip_new.set_margin_end(6);
    top_strip_slot.append(&strip_new);

    // Phase 2 (#28): Vertical sidebar container (hidden in horizontal mode).
    let sidebar = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    sidebar.add_css_class("sidebar");
    sidebar.set_vexpand(true);
    sidebar.set_size_request(236, -1);
    sidebar.set_visible(false);

    let side_hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    side_hdr.add_css_class("sidebar-head");
    let side_title = gtk4::Label::new(Some("TABS"));
    side_title.set_xalign(0.0);
    side_title.set_hexpand(true);
    side_title.add_css_class("sidebar-title");
    let stack_btn = gtk4::Button::from_icon_name("view-list-symbolic");
    stack_btn.add_css_class("sidebar-btn");
    stack_btn.set_tooltip_text(Some("Group tabs by site"));
    let side_new = gtk4::Button::from_icon_name("list-add-symbolic");
    side_new.add_css_class("sidebar-btn");
    side_new.set_tooltip_text(Some("New tab (Ctrl+T)"));
    let side_collapse = gtk4::Button::from_icon_name("sidebar-show-symbolic");
    side_collapse.add_css_class("sidebar-btn");
    side_collapse.set_tooltip_text(Some("Switch back to horizontal tabs (Ctrl+B)"));
    side_hdr.append(&side_title);
    side_hdr.append(&stack_btn);
    side_hdr.append(&side_new);
    side_hdr.append(&side_collapse);
    sidebar.append(&side_hdr);

    let side_slot = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    side_slot.set_vexpand(true);
    sidebar.append(&side_slot);

    let stack = gtk4::Stack::new();
    stack.set_vexpand(true);
    stack.set_hexpand(true);
    let paned = gtk4::Paned::new(gtk4::Orientation::Horizontal);
    paned.set_start_child(Some(&stack));
    paned.set_shrink_start_child(true);
    paned.set_resize_start_child(true);
    paned.set_shrink_end_child(true);
    paned.set_resize_end_child(true);
    paned.set_vexpand(true);
    paned.set_hexpand(true);
    SPLIT_PANED.with(|p| *p.borrow_mut() = Some(paned.clone()));

    let content_col = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content_col.set_hexpand(true);
    content_col.set_vexpand(true);
    content_col.append(&top_strip_slot);
    content_col.append(&mark_signin(&win, &stack));
    content_col.append(&paned);

    let body = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    body.set_vexpand(true);
    body.set_hexpand(true);
    body.append(&sidebar);
    body.append(&content_col);

    LAYOUT_UI.with(|l| {
        *l.borrow_mut() = Some(LayoutUi {
            strip_scroll,
            strip: strip.clone(),
            top_slot: top_strip_slot,
            strip_new,
            side_slot,
            sidebar: sidebar.clone(),
            side_title,
            stack_btn,
            side_new,
            side_collapse,
        });
    });

    let col = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    col.append(&bar);
    col.append(&bmbar);
    col.append(&body);
    win.set_child(Some(&col));
    Ui { win, stack, strip, addr, mem_label, back, fwd, reload, new_tab, mode }
}

#[derive(Clone)]
struct LayoutUi {
    strip_scroll: gtk4::ScrolledWindow,
    strip: gtk4::Box,
    top_slot: gtk4::Box,
    strip_new: gtk4::Button,
    side_slot: gtk4::Box,
    sidebar: gtk4::Box,
    side_title: gtk4::Label,
    stack_btn: gtk4::Button,
    side_new: gtk4::Button,
    side_collapse: gtk4::Button,
}

thread_local! {
    static BMBAR: std::cell::RefCell<Option<gtk4::Box>> = const { std::cell::RefCell::new(None) };
    static STAR_BTN: std::cell::RefCell<Option<gtk4::Button>> = const { std::cell::RefCell::new(None) };
    static READER_BTN: std::cell::RefCell<Option<gtk4::Button>> = const { std::cell::RefCell::new(None) };
    static ADDR_SPACER: std::cell::RefCell<Option<gtk4::Box>> = const { std::cell::RefCell::new(None) };
    static SPLIT_PANED: std::cell::RefCell<Option<gtk4::Paned>> = const { std::cell::RefCell::new(None) };
    static SPLIT_VIEW: std::cell::RefCell<Option<(gtk4::Box, webkit6::WebView, gtk4::Entry)>> = const { std::cell::RefCell::new(None) };
    static LAYOUT_UI: std::cell::RefCell<Option<LayoutUi>> = const { std::cell::RefCell::new(None) };
    static SIDEBAR_HOVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static COLLAPSED_DOMAINS: std::cell::RefCell<std::collections::HashSet<String>> = std::cell::RefCell::new(std::collections::HashSet::new());
    static PALETTE_STATE: std::cell::RefCell<Option<(gtk4::Popover, gtk4::SearchEntry, gtk4::ListBox)>> = const { std::cell::RefCell::new(None) };
}

/// The page of a sign-in window has this and the site as its widget name.
pub const SIGNIN_PAGE: &str = "lite-signin:";

/// The coloured strip over a sign-in window (signed.rs), and the window's title with it. It
/// follows the page the stack shows, so it cannot stand over a person's own tab, or be missing.
fn mark_signin(win: &gtk4::Window, stack: &gtk4::Stack) -> gtk4::Label {
    let l = gtk4::Label::new(None);
    l.add_css_class("signin");
    l.set_wrap(true);
    l.set_visible(false);
    let (lw, w) = (l.downgrade(), win.downgrade());
    stack.connect_visible_child_notify(move |s| {
        let (Some(l), Some(w)) = (lw.upgrade(), w.upgrade()) else { return };
        let site = s.visible_child().and_then(|c| c.widget_name().strip_prefix(SIGNIN_PAGE).map(String::from));
        l.set_visible(site.is_some());
        match site {
            Some(site) => {
                l.set_text(&format!("Agents' sign-in: {site}. Agents will use the account you sign in to here (Google sign-in is wiped when you close this tab). Close this tab when you are done."));
                w.set_title(Some(&format!("Agents' sign-in: {site} - lite")));
            }
            None => {
                l.set_text("");
                w.set_title(Some(if is_incognito() { "lite — Incognito" } else { "lite" }));
            }
        }
    });
    l
}

/// prod6 (LITE_ADDR_GUARD): text an agent gave as an address that is not one lite may
/// load, and that must not go to the search engine either: a non-web scheme
/// (`javascript:alert(1)`, `mailto:`, `data:`) or a mistyped web one (`htp:/broken`,
/// `http:/x`). Plain words (with spaces) and bare hosts (`example.com`, `host:8080`)
/// are not touched. Returns the error to give.
pub fn bad_address(s: &str) -> Option<String> {
    
    let s = s.trim();
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return None;
    }
    let (scheme, rest) = s.split_once(':')?;
    let sl = scheme.to_ascii_lowercase();
    if !sl.starts_with(|c: char| c.is_ascii_alphabetic()) || !sl.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
        return None;
    }
    // host:port[/path] is a bare host with a port.
    if rest.split('/').next().map(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())).unwrap_or(false) {
        return None;
    }
    // A host with dots before the colon and no slashes after it (`example.com:x`) is left alone.
    if sl.contains('.') {
        return None;
    }
    match sl.as_str() {
        "http" | "https" if rest.starts_with("//") && rest.len() > 2 => None,
        "http" | "https" => Some(format!("\"{s}\" is not a whole web address (it needs ://host after {scheme}:); nothing was loaded")),
        "about" | "file" => None,
        _ => {
            let near = ["http", "https"].iter().any(|w| close(&sl, w));
            if near {
                Some(format!("\"{s}\" looks like a mistyped web address ({scheme}: is not http: or https:); nothing was loaded or searched"))
            } else {
                Some(format!("\"{s}\" is not a web address ({scheme}: addresses are not opened by lite); nothing was loaded or searched"))
            }
        }
    }
}

/// Is `a` one typing slip (a letter left out, added or changed) from `b`?
fn close(a: &str, b: &str) -> bool {
    let (x, y): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if x.len().abs_diff(y.len()) > 1 {
        return false;
    }
    let (mut i, mut j, mut d) = (0, 0, 0);
    while i < x.len() && j < y.len() {
        if x[i] == y[j] {
            i += 1;
            j += 1;
            continue;
        }
        d += 1;
        if x.len() > y.len() { i += 1 } else if y.len() > x.len() { j += 1 } else { i += 1; j += 1 }
    }
    d + (x.len() - i) + (y.len() - j) <= 1
}

/// Convert a local filesystem path into a properly percent-encoded `file:///` URI.
fn path_to_file_uri(path: &std::path::Path) -> String {
    gtk4::gio::File::for_path(path).uri().to_string()
}

/// Resolve a local path or `file:` reference into a `file:///` URI when `s` refers to one.
/// Strips one pair of matching outer quotes only if the inner text looks like a local path or `file:`.
fn local_file_url(s: &str) -> Option<String> {
    let mut s = s.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        let inner = s[1..s.len() - 1].trim();
        let inner_file = inner.len() >= 5
            && inner.as_bytes()[..5].eq_ignore_ascii_case(b"file:");
        if inner.starts_with('/')
            || inner.starts_with("~/")
            || inner == "~"
            || inner.starts_with("./")
            || inner.starts_with("../")
            || inner_file
        {
            s = inner;
        }
    }

    // Case 1: explicit `file:` scheme (including accidental 2-slash `file://home/...`).
    if s.len() >= 5 && s.as_bytes()[..5].eq_ignore_ascii_case(b"file:") {
        let after = &s[5..];
        if let Some(rest) = after.strip_prefix("//") {
            if !rest.starts_with('/') {
                let (host, tail) = rest.split_once('/').unwrap_or((rest, ""));
                if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                    let cand = if tail.is_empty() {
                        format!("/{host}")
                    } else {
                        format!("/{host}/{tail}")
                    };
                    return Some(path_to_file_uri(std::path::Path::new(&cand)));
                }
            }
        }
        if !s.chars().any(char::is_whitespace) && glib::Uri::parse(s, glib::UriFlags::NONE).is_ok() {
            return Some(s.to_string());
        }
        if after.starts_with("///") {
            return Some(path_to_file_uri(std::path::Path::new(&s[7..])));
        }
        return Some(s.to_string());
    }

    // Case 2: absolute filesystem path (ignore protocol-relative `//host`).
    if s.starts_with('/') && !s.starts_with("//") {
        return Some(path_to_file_uri(std::path::Path::new(s)));
    }

    // Case 3: home-relative path (`~` or `~/...`).
    if s == "~" || s.starts_with("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            let mut p = std::path::PathBuf::from(home);
            if let Some(rest) = s.strip_prefix("~/") {
                if !rest.is_empty() {
                    p.push(rest);
                }
            }
            return Some(path_to_file_uri(&p));
        }
    }

    // Case 4: explicit relative path (`./...` or `../...`).
    if s.starts_with("./") || s.starts_with("../") {
        if let Ok(cwd) = std::env::current_dir() {
            let joined = cwd.join(s);
            let abs = std::fs::canonicalize(&joined).unwrap_or(joined);
            return Some(path_to_file_uri(&abs));
        }
    }

    None
}

/// Turn what the user typed into a URL: resolve local file paths, keep URLs,
/// add https:// to bare hosts, send everything else to a search page.
pub fn to_url(s: &str) -> String {
    let s = s.trim();
    if let Some(u) = local_file_url(s) {
        return u;
    }
    if s.contains("://") || s.starts_with("about:") {
        return s.to_string();
    }
    if !s.contains(' ') && (s.contains('.') || s.starts_with("localhost")) {
        let scheme = if s.starts_with("localhost") || s.starts_with("127.") { "http" } else { "https" };
        return format!("{scheme}://{s}");
    }
    crate::prefs::search_url(s)
}

/// Resolve a CLI argument into a URL, also treating an existing relative path as a local file.
pub fn cli_to_url(s: &str) -> String {
    let t = s.trim();
    if let Some(u) = local_file_url(t) {
        return u;
    }
    if !t.is_empty() && !t.contains("://") && !t.starts_with("about:") {
        let p = std::path::Path::new(t);
        if p.exists() {
            let abs = std::fs::canonicalize(p)
                .or_else(|_| std::env::current_dir().map(|cwd| cwd.join(p)))
                .unwrap_or_else(|_| p.to_path_buf());
            return path_to_file_uri(&abs);
        }
    }
    to_url(t)
}

/// Widgets for one tab: stack page (overlay with crash box) and strip button.
/// A few plain words over a tab's page, until the person closes them.
pub fn say_on_page(page: &gtk4::Overlay, text: &str) {
    let mut c = page.first_child();
    while let Some(w) = c {
        c = w.next_sibling();
        if w.widget_name() == "lite-said" {
            page.remove_overlay(&w);
        }
    }
    let b = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    b.set_widget_name("lite-said");
    b.add_css_class("crash");
    b.set_halign(gtk4::Align::Center);
    b.set_valign(gtk4::Align::Center);
    let l = gtk4::Label::new(Some(text));
    l.set_wrap(true);
    b.append(&l);
    let ok = gtk4::Button::with_label("Close");
    let (p, w) = (page.downgrade(), b.downgrade());
    ok.connect_clicked(move |_| {
        if let (Some(p), Some(w)) = (p.upgrade(), w.upgrade()) {
            p.remove_overlay(&w);
        }
    });
    b.append(&ok);
    page.add_overlay(&b);
}

pub fn tab_widgets(app: &App, id: u32) -> (gtk4::Overlay, gtk4::Box, gtk4::Box, gtk4::Label, gtk4::Box) {
    let page = gtk4::Overlay::new();
    let crash_box = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    crash_box.add_css_class("crash");
    crash_box.set_halign(gtk4::Align::Center);
    crash_box.set_valign(gtk4::Align::Center);
    let l = gtk4::Label::new(None);
    l.set_justify(gtk4::Justification::Center);
    l.set_wrap(true);
    crash_box.append(&l);
    let rb = gtk4::Button::with_label("Reload");
    let me = app.me.clone();
    rb.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() {
            a.reload(id)
        }
    });
    crash_box.append(&rb);
    let ub = gtk4::Button::with_label("Reload without tracker blocking");
    ub.set_widget_name("lite-unblock");
    let me = app.me.clone();
    ub.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() {
            a.reload_unblocked(id)
        }
    });
    crash_box.append(&ub);
    crash_box.set_visible(false);
    page.add_overlay(&crash_box);

    // Work item 2: shown when lite refused to send a form again.
    let note_box = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    note_box.add_css_class("crash");
    note_box.set_halign(gtk4::Align::Center);
    note_box.set_valign(gtk4::Align::Center);
    note_box.append(&gtk4::Label::new(Some("This page is the answer to a form you sent.\nlite did not send the form again.")));
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let again = gtk4::Button::with_label("Send again");
    let me = app.me.clone();
    again.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() {
            a.resend(id)
        }
    });
    let hide = gtk4::Button::with_label("Close");
    let nb = note_box.downgrade();
    hide.connect_clicked(move |_| {
        if let Some(b) = nb.upgrade() {
            b.set_visible(false)
        }
    });
    row.append(&again);
    row.append(&hide);
    note_box.append(&row);
    note_box.set_visible(false);
    page.add_overlay(&note_box);

    // prod1 (problem 1): a bar along the top, shown when the page has stopped drawing
    // (tabs.rs `show_stall` finds it by its widget name). It only explains; the page
    // itself cannot be revived from inside lite.
    let stall = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    stall.set_widget_name("lite-stall");
    stall.add_css_class("crash");
    stall.set_halign(gtk4::Align::Fill);
    stall.set_valign(gtk4::Align::Start);
    let msg = gtk4::Label::new(Some(
        "This page has stopped drawing. It is a fault in WebKit, the page engine, that starts after a tab has been put to sleep. Closing lite and opening it again fixes it for a while.",
    ));
    msg.set_wrap(true);
    msg.set_hexpand(true);
    stall.append(&msg);
    let ok = gtk4::Button::with_label("Hide");
    let sb = stall.downgrade();
    ok.connect_clicked(move |_| {
        if let Some(b) = sb.upgrade() {
            b.set_visible(false)
        }
    });
    stall.append(&ok);
    stall.set_visible(false);
    page.add_overlay(&stall);

    let button = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
    button.add_css_class("tab");
    button.set_hexpand(true);
    button.set_size_request(44, -1);
    let label = gtk4::Label::new(Some("…"));
    label.set_width_chars(1);
    label.set_max_width_chars(22);
    label.set_hexpand(true);
    label.set_xalign(0.0);
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let x = gtk4::Button::from_icon_name("window-close-symbolic");
    x.add_css_class("flat");
    let me = app.me.clone();
    x.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() {
            a.close(id);
        }
    });
    button.append(&label);
    button.append(&x);
    let click = gtk4::GestureClick::new();
    let me = app.me.clone();
    click.connect_released(move |_, _, _, _| {
        if let Some(a) = me.upgrade() {
            a.show(id, None)
        }
    });
    label.add_controller(click);
    app.strip.append(&button);
    (page, crash_box, button, label, note_box)
}

/// Round 3: ask before a mode change reloads a page with typed text. `done(true)` =
/// reload. Cancel (the default, also Escape or closing) keeps the page as it is.
/// LITE_TEST_ANSWER=cancel|reload presses that button after 300 ms (tests only).
pub fn confirm_reload(parent: &gtk4::Window, done: impl Fn(bool) + 'static) {
    let d = gtk4::Window::builder().transient_for(parent).modal(true).title("Reload this page?").resizable(false).build();
    let col = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    col.set_margin_top(16);
    col.set_margin_bottom(16);
    col.set_margin_start(16);
    col.set_margin_end(16);
    col.append(&gtk4::Label::new(Some("This page has text you typed.\nChanging the script mode reloads the page and the text will be lost.")));
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.set_halign(gtk4::Align::End);
    let cancel = gtk4::Button::with_label("Cancel");
    let go = gtk4::Button::with_label("Reload");
    go.add_css_class("destructive-action");
    row.append(&cancel);
    row.append(&go);
    col.append(&row);
    d.set_child(Some(&col));
    d.set_default_widget(Some(&cancel));
    let done = Rc::new(done);
    let answered = Rc::new(std::cell::Cell::new(false));
    for (b, val) in [(&cancel, false), (&go, true)] {
        let (dd, done, answered) = (d.downgrade(), done.clone(), answered.clone());
        b.connect_clicked(move |_| {
            if !answered.replace(true) {
                done(val);
            }
            if let Some(d) = dd.upgrade() {
                d.close();
            }
        });
    }
    let (done2, answered2) = (done.clone(), answered.clone());
    d.connect_close_request(move |_| {
        if !answered2.replace(true) {
            done2(false);
        }
        glib::Propagation::Proceed
    });
    d.present();
    cancel.grab_focus();
    if let Ok(ans) = std::env::var("LITE_TEST_ANSWER") {
        let b = if ans == "reload" { go } else { cancel };
        glib::timeout_add_local_once(std::time::Duration::from_millis(300), crate::control::g0("ui.rs:295", move || b.emit_clicked()));
    }
}

/// "Block trackers" in the Full / Light menu: its place, and its words without and with the tick.
pub const BLOCK_ITEM: u32 = 3;
const BLOCK_TEXT: [&str; 2] = ["☐ Block trackers", "☑ Block trackers"];

/// The tick as it stands. Later, not now: the list may be the one being chosen from.
fn show_block(a: &App) {
    let me = a.me.clone();
    glib::idle_add_local_once(crate::control::g0("ui.rs show_block", move || {
        let Some(a) = me.upgrade() else { return };
        let Some(l) = a.mode_switch.model().and_then(|m| m.downcast::<gtk4::StringList>().ok()) else { return };
        let want = BLOCK_TEXT[usize::from(a.modes.borrow().block)];
        if l.string(BLOCK_ITEM).map(|s| s != want).unwrap_or(false) {
            l.splice(BLOCK_ITEM, 1, &[want]);
        }
    }));
}

/// Show a crashed tab's page: what happened, "Reload" and, with `unblock`, "Reload without
/// tracker blocking" (tab_widgets makes both).
pub fn crash_show(b: &gtk4::Box, text: &str, unblock: bool) {
    let mut c = b.first_child();
    while let Some(w) = c {
        c = w.next_sibling();
        if let Some(l) = w.downcast_ref::<gtk4::Label>() {
            l.set_text(text);
        } else if w.widget_name() == "lite-unblock" {
            w.set_visible(unblock);
        }
    }
    b.set_visible(true);
}

/// Tests only: the shown tab's crash page: is it there, its words, and each button with its
/// middle in the window.
pub fn test_crash(a: &App) -> serde_json::Value {
    let Some(b) = a.current.get().and_then(|id| a.with(id, |t| t.crash_box.clone())) else { return serde_json::json!({"ok":false,"error":"no tab"}) };
    let (mut text, mut buttons) = (String::new(), vec![]);
    let mut c = b.first_child();
    while let Some(w) = c {
        c = w.next_sibling();
        if let Some(l) = w.downcast_ref::<gtk4::Label>() {
            text = l.text().to_string();
        } else if let Some(x) = w.downcast_ref::<gtk4::Button>().filter(|x| x.is_visible()) {
            let at = x.compute_bounds(&a.win).map(|r| (r.x() + r.width() / 2.0, r.y() + r.height() / 2.0));
            buttons.push(serde_json::json!({"text": x.label().map(|l| l.to_string()), "at": at}));
        }
    }
    let menu: Vec<String> = a.mode_switch.model().and_then(|m| m.downcast::<gtk4::StringList>().ok()).map(|l| (0..l.n_items()).filter_map(|i| l.string(i)).map(|s| s.to_string()).collect()).unwrap_or_default();
    serde_json::json!({"ok":true,"open":b.is_visible(),"text":text,"buttons":buttons,"menu":menu,"mode":a.mode_switch.selected()})
}

/// Wire buttons, address bar and keys to the app.
pub fn connect(app: &Rc<App>, ui_reload: &gtk4::Button, new_tab: &gtk4::Button) {
    let me = Rc::downgrade(app);
    app.back.connect_clicked(move |_| {
        if let Some(v) = me.upgrade().and_then(|a| a.current_view()) {
            v.go_back()
        }
    });
    let me = Rc::downgrade(app);
    app.fwd.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() {
            if let Some(id) = a.current.get() {
                a.person_nav(id, "Forward button");
            }
            if let Some(v) = a.current_view() {
                v.go_forward()
            }
        }
    });
    let me = Rc::downgrade(app);
    ui_reload.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() {
            if let Some(id) = a.current.get() {
                a.person_nav(id, "Reload button");
                a.reload(id)
            }
        }
    });
    let me = Rc::downgrade(app);
    new_tab.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() {
            open_new_tab(&a);
        }
    });
    let me = Rc::downgrade(app);
    app.mode_switch.connect_selected_notify(move |dd| {
        let Some(a) = me.upgrade() else { return };
        if !a.mode_sync.get() && dd.selected() == BLOCK_ITEM {
            // A tick, not a mode: the switch goes back to the site's mode.
            a.toggle_block();
            a.refresh_mode_switch();
            return show_block(&a);
        }
        if !a.mode_sync.get() {
            a.ui_switch_mode(crate::modes::Mode::from_index(dd.selected()));
        }
    });
    show_block(app);
    let me = Rc::downgrade(app);
    app.addr.connect_activate(move |e| {
        let Some(a) = me.upgrade() else { return };
        // prod1: one place for "go where the address bar says" (also used by suggestions).
        submit(&a, &e.text());
    });
    // prod1 (problem 2): suggestions from history while typing.
    if crate::history::enabled() {
        suggest_setup(app);
    }
    back_history_menu(app);
    sidebar_controls(app);
    if !is_incognito() {
        bookmark_star(app);
    }
    reader_button(app);
    split_toolbar_button(app);
    menu_button(app);
    if !crate::signed::agent_only() && crate::tabs::setting("LITE_PROFILE_BUTTON", true) {
        onepass_button(app);
        profile_button(app);
    }
    refresh_bookmarks_bar(app);
    apply_tab_layout(app);
    click_selects_all(app);
    // Keys: Ctrl+T new tab, Ctrl+W close, Ctrl+L address, Ctrl+O open file, Ctrl+Tab next tab, Ctrl+M mute,
    // Ctrl+R and F5 reload, Alt+Left/Right. Taken before the page or the address bar sees them.
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let me = Rc::downgrade(app);
    keys.connect_key_pressed(move |_, key, _, mods| {
        let Some(a) = me.upgrade() else { return glib::Propagation::Proceed };
        // Mac: Command does what Ctrl does.
        let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK) || (cfg!(target_os = "macos") && mods.contains(gdk::ModifierType::META_MASK));
        let alt = mods.contains(gdk::ModifierType::ALT_MASK);
        let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
        // With Caps Lock on the key comes as a capital letter, and is meant all the same.
        let key = if shift { key } else { key.to_lower() };
        match key {
            gdk::Key::t if ctrl => new_tab_key(&a),
            gdk::Key::Tab | gdk::Key::ISO_Left_Tab | gdk::Key::KP_Tab if ctrl => {
                let next = {
                    let tabs = a.tabs.borrow();
                    let n = tabs.len();
                    tabs.iter().position(|t| Some(t.id) == a.current.get()).filter(|_| n > 1).map(|i| tabs[(i + if shift { n - 1 } else { 1 }) % n].id)
                };
                if let Some(id) = next {
                    a.show(id, None);
                }
            }
            gdk::Key::w if ctrl => {
                if let Some(id) = a.current.get() {
                    a.close(id);
                }
            }
            // prod9 (H2): Ctrl+L and Alt+D focus the bar with the whole address selected.
            gdk::Key::l if ctrl => select_bar(&a),
            gdk::Key::d if alt => select_bar(&a),
            // Round 9 (LITE_MUTE): Ctrl+M mutes or unmutes the shown tab.
            gdk::Key::m if ctrl => {
                if let (Some(id), Some(v)) = (a.current.get(), a.current_view()) {
                    v.set_is_muted(!v.is_muted());
                    a.refresh_label(id);
                }
            }
            gdk::Key::r if ctrl && alt => toggle_reader_mode(&a),
            gdk::Key::F5 | gdk::Key::r if key == gdk::Key::F5 || ctrl => {
                if let Some(id) = a.current.get() {
                    a.reload(id)
                }
            }
            // Global Ctrl+K: on Home toggle central search options; on web pages open Command Palette (#27).
            gdk::Key::k if ctrl && !shift => handle_ctrl_k(&a),
            gdk::Key::b if ctrl && !shift => toggle_vertical_sidebar(&a),
            // prod1 (problem 2): Ctrl+H opens the history window.
            gdk::Key::h if ctrl && crate::history::enabled() => history_window(&a),
            gdk::Key::o if ctrl && !shift => open_file_dialog(&a),
            gdk::Key::d if ctrl && !shift && !is_incognito() => toggle_current_bookmark(&a),
            gdk::Key::n | gdk::Key::N if ctrl && shift => launch_incognito(),
            gdk::Key::s | gdk::Key::S if ctrl && shift => toggle_split(&a, None),
            gdk::Key::p | gdk::Key::P if ctrl && shift && !crate::signed::agent_only() => open_onepass_popover(),
            gdk::Key::Left if alt => {
                if let Some(v) = a.current_view() {
                    v.go_back()
                }
            }
            gdk::Key::Right if alt => {
                if let Some(v) = a.current_view() {
                    v.go_forward()
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    app.win.add_controller(keys);
    let me = Rc::downgrade(app);
    app.win.connect_close_request(move |_| {
        if let Some(a) = me.upgrade() {
            a.quit_soon();
        }
        glib::Propagation::Stop
    });
}

pub fn open_new_tab(a: &App) {
    let u = crate::home::new_tab_url();
    let id = a.open(&u);
    if crate::home::enabled() && crate::prefs::focus_main_search() && u != "about:blank" {
        a.with(id, |t| t.focus_home_search = true);
    } else {
        // Shown first: the tab left behind may have been Home with the bar hidden.
        a.addr.set_visible(true);
        a.addr.grab_focus();
    }
}

fn new_tab_key(a: &App) {
    open_new_tab(a);
}

fn select_bar(a: &App) {
    if current_is_home(a) {
        focus_page(a);
        if let Some(v) = a.current_view() {
            v.evaluate_javascript(
                "window.liteHome && window.liteHome.focusSearch();",
                None,
                None,
                None::<&gtk4::gio::Cancellable>,
                |_| {},
            );
        }
        return;
    }
    a.addr.grab_focus();
    addr_fresh();
    a.addr.select_region(0, -1);
}

/// Open a native file picker and load the chosen file in the current tab.
pub fn open_file_dialog(a: &App) {
    let dialog = gtk4::FileDialog::builder()
        .title("Open local file")
        .modal(true)
        .build();
    let me = a.me.clone();
    dialog.open(Some(&a.win), None::<&gtk4::gio::Cancellable>, move |res| {
        if let Ok(file) = res {
            let uri = file.uri().to_string();
            if let Some(a) = me.upgrade() {
                submit(&a, &uri);
            }
        }
    });
}

thread_local! {
    /// The next click in the bar is a first click, though the bar may have the focus: a page
    /// began or came, another tab was shown, the keys (Ctrl+L) or another window went before.
    static NEW_ADDR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A page began to load, or came, in the shown tab.
pub fn addr_fresh() {
    NEW_ADDR.with(|n| n.set(true));
}

/// The keys go to the shown page.
fn focus_page(a: &App) {
    if let Some(v) = a.current_view() {
        v.grab_focus();
    }
}

/// Is a person's typing in the bar, not yet sent off?
pub(crate) fn bar_typed() -> bool {
    SUGGEST.with(|s| s.borrow().as_ref().map(|s| s.typed).unwrap_or(false))
}

/// True strictly when the shown tab is Lite's local Home page (not about:blank).
pub fn current_is_home(a: &App) -> bool {
    let (u, _) = current_url_title(a);
    crate::home::is_home_url(&u)
}

/// Hide the top address bar, bookmark star, reader button, and bookmark strip on the Home page.
pub fn sync_home_chrome(a: &App, on_home: bool) {
    // With "new tab focus: address bar" chosen the bar stays on Home: it is where the
    // cursor is put (open_new_tab), and Home leaves its own search box unfocused then.
    let hide_addr = on_home && crate::prefs::focus_main_search();
    a.addr.set_visible(!hide_addr);
    ADDR_SPACER.with(|s| {
        if let Some(w) = s.borrow().as_ref() {
            w.set_visible(hide_addr);
        }
    });
    STAR_BTN.with(|s| {
        if let Some(b) = s.borrow().as_ref() {
            b.set_visible(!on_home && !is_incognito());
        }
    });
    READER_BTN.with(|s| {
        if let Some(b) = s.borrow().as_ref() {
            b.set_visible(!on_home);
        }
    });
    if on_home {
        hide_suggestions();
        BMBAR.with(|bb| {
            if let Some(bar) = bb.borrow().as_ref() {
                bar.set_visible(false);
            }
        });
    }
}

/// Ctrl+K: on Home toggle options right inside the central search bar; elsewhere open the Command Palette.
pub fn handle_ctrl_k(a: &App) {
    if current_is_home(a) {
        PALETTE_STATE.with(|s| {
            if let Some((pop, _, _)) = s.borrow().as_ref() {
                pop.popdown();
            }
        });
        focus_page(a);
        if let Some(v) = a.current_view() {
            v.evaluate_javascript(
                "window.liteHome && window.liteHome.toggleCommands();",
                None,
                None,
                None::<&gtk4::gio::Cancellable>,
                |_| {},
            );
        }
        return;
    }
    open_command_palette(a);
}

/// Show tab `id`'s address `text` in the bar. What a person is typing there is not written
/// over by a page that is still loading, and an address selected whole stays selected.
pub fn show_in_bar(a: &App, id: u32, text: &str) {
    thread_local! { static LAST: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    let other_tab = LAST.with(|l| l.replace(id)) != id;
    if other_tab {
        hide_suggestions();
        NEW_ADDR.with(|n| n.set(true));
    }
    let on_home = current_is_home(a);
    sync_home_chrome(a, on_home);
    let focused = bar_focused(a);
    if focused && bar_typed() {
        return;
    }
    if a.addr.text() == text {
        return;
    }
    let all = focused && a.addr.selection_bounds() == Some((0, a.addr.text().chars().count() as i32));
    set_addr_text_programmatic(&a.addr, text);
    if all {
        a.addr.select_region(0, -1);
    }
    refresh_star(a);
    refresh_bookmarks_bar(a);
}

// ---------------------------------------------------------------- prod1: history

/// The words of a search, if `typed` is a search rather than an address (the same rule
/// as `to_url`).
pub fn search_words(typed: &str) -> Option<String> {
    let s = typed.trim();
    if s.is_empty() || !crate::prefs::is_search_url(&to_url(s)) || s.contains("://") {
        return None;
    }
    Some(s.to_string())
}

/// Go where the address bar text says, in the shown tab (or a new one). A search is
/// also recorded in the history (prod1).
fn submit(a: &App, typed: &str) {
    if let Some(w) = search_words(typed) {
        crate::history::search(&w);
    } else if let Some(w) = crate::history::search_words_of(&to_url(typed)).filter(|_| crate::tabs::prod4("LITE_PROD4_SEARCHES")) {
        // prod4 (fault 5Q): a search engine's results address pasted in the bar.
        crate::history::search(&w);
    }
    hide_suggestions();
    NEW_ADDR.with(|n| n.set(true));
    let u = to_url(typed);
    let u = crate::localmedia::maybe_serve_file_uri(&u).unwrap_or(u);
    // prod6: an agent session's tab loaded from the address bar: its session is told.
    if let Some(id) = a.current.get() {
        a.person_nav(id, "address bar");
    }
    match a.current_view() {
        // prod8: a tab still queued for its first load gets this address as that load.
        Some(v) => match a.current.get() {
            Some(id) => a.load_in(id, &v, &u),
            None => v.load_uri(&u),
        },
        None => {
            if !a.current.get().map(|id| a.load_unloaded(id, &u)).unwrap_or(false) {
                a.open(&u);
            }
        }
    }
    // As in other browsers, so that keys scroll the page and a click in the bar is a first one.
    focus_page(a);
}

/// The suggestion list under the address bar.
struct Suggest {
    pop: gtk4::Popover,
    list: gtk4::ListBox,
    items: Vec<crate::history::Suggestion>,
    /// True once the person has typed into the bar (so the bar being filled in by lite
    /// itself, after a page loads, never opens the list).
    typed: bool,
}

thread_local! {
    static SUGGEST: std::cell::RefCell<Option<Suggest>> = const { std::cell::RefCell::new(None) };
    /// True while Lite itself updates `app.addr` (page loads, tab switches, picking a row).
    static ADDR_PROGRAMMATIC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn set_addr_text_programmatic(addr: &gtk4::Entry, text: &str) {
    ADDR_PROGRAMMATIC.with(|p| p.set(true));
    addr.set_text(text);
    ADDR_PROGRAMMATIC.with(|p| p.set(false));
}

fn hide_suggestions() {
    SUGGEST.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.typed = false;
            s.pop.popdown();
        }
    });
}

/// Build the suggestion popover and wire it to the address bar.
fn suggest_setup(app: &Rc<App>) {
    let pop = gtk4::Popover::new();
    pop.set_parent(&app.addr);
    // Not modal: typing goes on in the address bar while the list is open.
    pop.set_autohide(false);
    pop.set_has_arrow(false);
    pop.set_position(gtk4::PositionType::Bottom);
    pop.set_halign(gtk4::Align::Start);
    pop.set_can_focus(false);
    let list = gtk4::ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::Single);
    list.set_can_focus(false);
    pop.set_child(Some(&list));
    // A click on a suggestion goes there.
    let me = app.me.clone();
    list.connect_row_activated(move |_, row| {
        if let Some(a) = me.upgrade() {
            take_suggestion(&a, row.index());
        }
    });
    SUGGEST.with(|s| *s.borrow_mut() = Some(Suggest { pop, list, items: vec![], typed: false }));

    // Arrow keys, Enter and Escape, before the entry itself sees them.
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let me = app.me.clone();
    keys.connect_key_pressed(move |_, key, _, mods| {
        let Some(a) = me.upgrade() else { return glib::Propagation::Proceed };
        if suggest_key(&a, key, mods) {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    app.addr.add_controller(keys);
    // Text changed: refresh suggestions for any user-driven edit (typing, paste, IME),
    // ignoring programmatic address updates from page loads or tab switches.
    let me = app.me.clone();
    app.addr.connect_changed(move |e| {
        if ADDR_PROGRAMMATIC.with(|p| p.get()) {
            return;
        }
        let Some(a) = me.upgrade() else { return };
        if bar_focused(&a) {
            SUGGEST.with(|s| {
                if let Some(s) = s.borrow_mut().as_mut() {
                    s.typed = true;
                }
            });
            fill_suggestions(&a, &e.text());
        }
    });
    // Leaving the bar closes the list (a little later, so a click on a row still lands).
    let focus = gtk4::EventControllerFocus::new();
    let me = app.me.clone();
    focus.connect_leave(move |_| {
        let me = me.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(250), crate::control::g0("ui.rs:523", move || {
            if let Some(a) = me.upgrade() {
                if !bar_focused(&a) {
                    hide_suggestions();
                }
            }
        }));
    });
    app.addr.add_controller(focus);
}

/// prod9 (owner H2): one click on the address bar when it is not focused focuses it and
/// selects the whole address, so typing replaces it. GTK selects all on focus, then the
/// same click places the caret and drops the selection. A click while it is focused places
/// the caret as normal; a double click selects a word; a drag selects what it covers.
/// The raw button events are watched: a click gesture here was cancelled by the entry's own
/// (which claims the click), so its `released` never came with a real mouse.
fn click_selects_all(app: &Rc<App>) {
    let ev = gtk4::EventControllerLegacy::new();
    ev.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let me = app.me.clone();
    // Where the first press was: the bar had no focus, or shows a new address.
    let from = std::cell::Cell::new(None::<(f64, f64)>);
    ev.connect_event(move |_, e| {
        let kind = e.event_type();
        if !matches!(kind, gdk::EventType::ButtonPress | gdk::EventType::ButtonRelease) {
            return glib::Propagation::Proceed;
        }
        let Some(a) = me.upgrade() else { return glib::Propagation::Proceed };
        let left = e.downcast_ref::<gdk::ButtonEvent>().map(|b| b.button() == gdk::BUTTON_PRIMARY).unwrap_or(false);
        if kind == gdk::EventType::ButtonPress {
            let new = NEW_ADDR.with(|n| n.replace(false)) && !bar_typed();
            from.set(e.position().filter(|_| left && (new || !bar_focused(&a))));
        } else if let (Some((x, y)), Some((x2, y2))) = (from.take(), e.position()) {
            // Less than GTK's own drag distance: a hand that slips a little still clicks.
            if (x - x2).abs() < 8.0 && (y - y2).abs() < 8.0 {
                // After GTK's own handling of this release.
                let me = me.clone();
                glib::idle_add_local_once(crate::control::g0("ui.rs click_selects_all", move || {
                    if let Some(a) = me.upgrade().filter(|a| bar_focused(a)) {
                        a.addr.select_region(0, -1);
                    }
                }));
            }
        }
        glib::Propagation::Proceed
    });
    app.addr.add_controller(ev);
    // The cursor moved with the keys: the person is at work inside the address.
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    keys.connect_key_pressed(|_, key, _, _| {
        if matches!(key, gdk::Key::Left | gdk::Key::Right | gdk::Key::Home | gdk::Key::End) {
            NEW_ADDR.with(|n| n.set(false));
        }
        glib::Propagation::Proceed
    });
    app.addr.add_controller(keys);
    // Another window had the keys meanwhile (the bar keeps its focus inside this one).
    app.win.connect_is_active_notify(|w| {
        if !w.is_active() {
            addr_fresh();
        }
    });
}

/// prod9 (owner H1, LITE_ADDR_EMPTY; `off` = as before): the text the address bar shows
/// for address `u`. lite's own new-tab page (a file: address of home.html) and
/// about:blank show nothing, so the bar is empty with its placeholder and ready to type.
pub fn shown_addr(u: &str) -> String {
    if let Some(orig) = crate::localmedia::display_uri(u) {
        return orig;
    }
    let home = crate::home::url().map(|h| crate::tabs::same_addr(h, u)).unwrap_or(false);
    if u.is_empty() || u == "about:blank" || home || (u.starts_with("file:") && u.ends_with("/home.html")) {
        return String::new();
    }
    u.to_string()
}

/// Is the keyboard focus in the address bar? (An Entry passes focus to a text widget
/// inside it, and `has_focus` is also false while the window is not the active one.)
pub(crate) fn bar_focused(a: &App) -> bool {
    gtk4::prelude::GtkWindowExt::focus(&a.win).map(|f| f == *a.addr.upcast_ref::<gtk4::Widget>() || f.is_ancestor(&a.addr)).unwrap_or(false)
}

/// Put the suggestions for `text` in the list and show it (or hide it when none).
fn fill_suggestions(a: &App, text: &str) {
    let items = crate::history::suggest(text, 8);
    SUGGEST.with(|s| {
        let mut b = s.borrow_mut();
        let Some(s) = b.as_mut() else { return };
        while let Some(r) = s.list.row_at_index(0) {
            s.list.remove(&r);
        }
        for it in &items {
            let (main, small) = match it {
                crate::history::Suggestion::Page { url, title } => {
                    (if title.is_empty() { url.clone() } else { title.clone() }, url.clone())
                }
                crate::history::Suggestion::Search { words } => (format!("Search: {words}"), "earlier search".to_string()),
            };
            let row = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            let l1 = gtk4::Label::new(Some(&main));
            l1.set_xalign(0.0);
            l1.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            l1.set_max_width_chars(80);
            let l2 = gtk4::Label::new(Some(&small));
            l2.set_xalign(0.0);
            l2.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
            l2.set_max_width_chars(80);
            l2.add_css_class("dim-label");
            row.append(&l1);
            row.append(&l2);
            s.list.append(&row);
        }
        s.list.unselect_all();
        s.items = items;
        if s.items.is_empty() {
            s.pop.popdown();
        } else {
            s.pop.set_size_request(a.addr.width().max(300), -1);
            if !s.pop.is_visible() {
                s.pop.popup();
            } else {
                s.pop.present();
            }
        }
    });
}

/// Handle a key in the address bar. Returns true when the suggestion list used it.
/// Any other key marks the text as typed by the person.
fn suggest_key(a: &App, key: gdk::Key, mods: gdk::ModifierType) -> bool {
    let open = SUGGEST.with(|s| s.borrow().as_ref().map(|s| s.pop.is_visible() && !s.items.is_empty()).unwrap_or(false));
    match key {
        gdk::Key::Down | gdk::Key::Up if open => {
            SUGGEST.with(|s| {
                let b = s.borrow();
                let s = b.as_ref().unwrap();
                let n = s.items.len() as i32;
                let cur = s.list.selected_row().map(|r| r.index()).unwrap_or(-1);
                let next = if key == gdk::Key::Down { (cur + 1).min(n - 1) } else { cur - 1 };
                match s.list.row_at_index(next) {
                    Some(r) if next >= 0 => s.list.select_row(Some(&r)),
                    _ => s.list.unselect_all(),
                }
            });
            true
        }
        gdk::Key::Return | gdk::Key::KP_Enter if open => {
            let sel = SUGGEST.with(|s| s.borrow().as_ref().and_then(|s| s.list.selected_row()).map(|r| r.index()));
            match sel {
                Some(i) => {
                    take_suggestion(a, i);
                    true
                }
                // Nothing chosen: the bar's own Enter (its text) goes ahead.
                None => {
                    hide_suggestions();
                    false
                }
            }
        }
        gdk::Key::Escape if open => {
            hide_suggestions();
            true
        }
        _ => {
            // Plain typing (not shortcuts, nor Alt or Ctrl going down) means the text is the person's.
            let types = key.to_unicode().is_some();
            if types && !mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
                SUGGEST.with(|s| {
                    if let Some(s) = s.borrow_mut().as_mut() {
                        s.typed = true;
                    }
                });
            }
            false
        }
    }
}

/// Go to suggestion number `i`.
fn take_suggestion(a: &App, i: i32) {
    let it = SUGGEST.with(|s| s.borrow().as_ref().and_then(|s| s.items.get(i.max(0) as usize).cloned()));
    let Some(it) = it else { return };
    match it {
        crate::history::Suggestion::Page { url, .. } => {
            set_addr_text_programmatic(&a.addr, &url);
            submit(a, &url);
        }
        crate::history::Suggestion::Search { words } => {
            set_addr_text_programmatic(&a.addr, &words);
            submit(a, &words);
        }
    }
}

// --------------------------------------------------- bookmarks, back menu, ⋮ menu, split & incognito

fn current_url_title(a: &App) -> (String, String) {
    let Some(v) = a.current_view() else { return (String::new(), String::new()) };
    let u = v.uri().map(|s| s.to_string()).unwrap_or_default();
    let t = v.title().map(|s| s.to_string()).unwrap_or_default();
    (u, t)
}

fn bookmark_star(app: &Rc<App>) {
    let b = gtk4::Button::with_label("☆");
    b.set_tooltip_text(Some("Bookmark this page (Ctrl+D)"));
    b.add_css_class("flat");
    let me = app.me.clone();
    b.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() {
            toggle_current_bookmark(&a);
        }
    });
    if let Some(bar) = app.addr.parent().and_then(|p| p.downcast::<gtk4::Box>().ok()) {
        bar.insert_child_after(&b, Some(&app.addr));
    }
    STAR_BTN.with(|s| *s.borrow_mut() = Some(b));
}

pub fn toggle_current_bookmark(a: &App) {
    if is_incognito() {
        return;
    }
    let (u, t) = current_url_title(a);
    if !(u.starts_with("http://") || u.starts_with("https://")) || crate::localmedia::is_media_url(&u) {
        return;
    }
    crate::bookmarks::toggle(&t, &u);
    refresh_star(a);
    refresh_bookmarks_bar(a);
}

pub fn refresh_star(a: &App) {
    let (u, _) = current_url_title(a);
    let starred = !is_incognito() && !u.is_empty() && crate::bookmarks::contains(&u);
    STAR_BTN.with(|s| {
        if let Some(b) = s.borrow().as_ref() {
            b.set_label(if starred { "★" } else { "☆" });
            if starred {
                b.add_css_class("star-on");
            } else {
                b.remove_css_class("star-on");
            }
            b.set_tooltip_text(Some(if starred { "Remove bookmark (Ctrl+D)" } else { "Bookmark this page (Ctrl+D)" }));
        }
    });
}

pub fn refresh_bookmarks_bar(a: &App) {
    let (u, _) = current_url_title(a);
    let on_home = crate::home::is_home_url(&u);
    let show = !is_incognito() && !on_home && match crate::bookmarks::bar_mode() {
        crate::bookmarks::BarMode::Always => true,
        crate::bookmarks::BarMode::NewTab => u == "about:blank",
        crate::bookmarks::BarMode::Hidden => false,
    };
    let items = crate::bookmarks::list();
    BMBAR.with(|bb| {
        let Some(bar) = bb.borrow().clone() else { return };
        while let Some(c) = bar.first_child() {
            bar.remove(&c);
        }
        if !show || items.is_empty() {
            bar.set_visible(false);
            return;
        }
        for bm in items.into_iter().take(18) {
            let short: String = if bm.title.chars().count() > 22 {
                bm.title.chars().take(21).collect::<String>() + "…"
            } else {
                bm.title.clone()
            };
            let btn = gtk4::Button::with_label(&short);
            btn.add_css_class("flat");
            btn.add_css_class("bmchip");
            btn.set_tooltip_text(Some(&bm.url));
            let me = a.me.clone();
            let url = bm.url;
            btn.connect_clicked(move |_| {
                if let Some(a) = me.upgrade() {
                    submit(&a, &url);
                }
            });
            bar.append(&btn);
        }
        bar.set_visible(true);
    });
}

/// Right-click Back button: last 10 visited sites + Full History (Ctrl+H).
fn back_history_menu(app: &Rc<App>) {
    let pop = gtk4::Popover::new();
    pop.set_parent(&app.back);
    let click = gtk4::GestureClick::new();
    click.set_button(3); // secondary / right click
    let me = app.me.clone();
    let pw = pop.downgrade();
    click.connect_released(move |_, _, _, _| {
        let (Some(a), Some(pop)) = (me.upgrade(), pw.upgrade()) else { return };
        let col = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        col.set_width_request(280);
        for set in [gtk4::Widget::set_margin_top, gtk4::Widget::set_margin_bottom, gtk4::Widget::set_margin_start, gtk4::Widget::set_margin_end] {
            set(col.upcast_ref(), 6);
        }
        let head = gtk4::Label::new(Some("Recent sites"));
        head.set_xalign(0.0);
        head.add_css_class("menu-section");
        col.append(&head);

        let mut added = 0usize;
        if let Some(v) = a.current_view() {
            if let Some(bfl) = v.back_forward_list() {
                for item in bfl.back_list_with_limit(10) {
                    let uri = item.uri().map(|s| s.to_string()).unwrap_or_default();
                    let title = item.title().map(|s| s.to_string()).unwrap_or_else(|| uri.clone());
                    let row = gtk4::Button::with_label(&title.chars().take(38).collect::<String>());
                    row.add_css_class("flat");
                    row.add_css_class("menu-item");
                    if let Some(l) = row.child().and_then(|c| c.downcast::<gtk4::Label>().ok()) {
                        l.set_xalign(0.0);
                        l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                    }
                    row.set_tooltip_text(Some(&uri));
                    let vw = v.downgrade();
                    let pw2 = pop.downgrade();
                    row.connect_clicked(move |_| {
                        if let Some(v) = vw.upgrade() {
                            v.go_to_back_forward_list_item(&item);
                        }
                        if let Some(p) = pw2.upgrade() {
                            p.popdown();
                        }
                    });
                    col.append(&row);
                    added += 1;
                }
            }
        }
        if added == 0 && crate::history::enabled() {
            for p in crate::history::pages(10, "") {
                let title = if p.title.is_empty() { p.url.clone() } else { p.title.clone() };
                let row = gtk4::Button::with_label(&title.chars().take(38).collect::<String>());
                row.add_css_class("flat");
                row.add_css_class("menu-item");
                if let Some(l) = row.child().and_then(|c| c.downcast::<gtk4::Label>().ok()) {
                    l.set_xalign(0.0);
                    l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                }
                row.set_tooltip_text(Some(&p.url));
                let me2 = a.me.clone();
                let pw2 = pop.downgrade();
                let u = p.url;
                row.connect_clicked(move |_| {
                    if let Some(a) = me2.upgrade() {
                        submit(&a, &u);
                    }
                    if let Some(p) = pw2.upgrade() {
                        p.popdown();
                    }
                });
                col.append(&row);
                added += 1;
            }
        }
        if added == 0 {
            let empty = gtk4::Label::new(Some("No previous sites yet."));
            empty.set_xalign(0.0);
            empty.add_css_class("dim-label");
            col.append(&empty);
        }
        if crate::history::enabled() {
            col.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
            let full = gtk4::Button::with_label("Full history (Ctrl+H)");
            full.add_css_class("flat");
            full.add_css_class("menu-item");
            if let Some(l) = full.child().and_then(|c| c.downcast::<gtk4::Label>().ok()) {
                l.set_xalign(0.0);
            }
            let me2 = a.me.clone();
            let pw2 = pop.downgrade();
            full.connect_clicked(move |_| {
                if let Some(p) = pw2.upgrade() {
                    p.popdown();
                }
                if let Some(a) = me2.upgrade() {
                    history_window(&a);
                }
            });
            col.append(&full);
        }
        pop.set_child(Some(&col));
        pop.popup();
    });
    app.back.add_controller(click);
}

/// Clean ⋮ menu: History, Incognito, Split view, Bookmarks bar mode, plain-English scripts & tracker blocking.
fn menu_button(app: &Rc<App>) {
    let Some(bar) = app.addr.parent().and_then(|p| p.downcast::<gtk4::Box>().ok()) else { return };
    let pop = gtk4::Popover::new();
    let btn = gtk4::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text("Menu (History, Incognito, Split view, Site privacy)")
        .popover(&pop)
        .build();
    btn.add_css_class("flat");
    bar.append(&btn);

    let me = app.me.clone();
    let pw = pop.downgrade();
    pop.connect_show(move |_| {
        let (Some(a), Some(pop)) = (me.upgrade(), pw.upgrade()) else { return };
        let col = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        col.set_width_request(310);
        for set in [gtk4::Widget::set_margin_top, gtk4::Widget::set_margin_bottom, gtk4::Widget::set_margin_start, gtk4::Widget::set_margin_end] {
            set(col.upcast_ref(), 8);
        }

        let add_btn = |col: &gtk4::Box, text: &str, f: Box<dyn Fn()>| {
            let b = gtk4::Button::with_label(text);
            b.add_css_class("flat");
            b.add_css_class("menu-item");
            if let Some(l) = b.child().and_then(|c| c.downcast::<gtk4::Label>().ok()) {
                l.set_xalign(0.0);
            }
            let pw2 = pop.downgrade();
            b.connect_clicked(move |_| {
                if let Some(p) = pw2.upgrade() {
                    p.popdown();
                }
                f();
            });
            col.append(&b);
        };

        let m = a.me.clone();
        add_btn(&col, "Open file… (Ctrl+O)", Box::new(move || {
            if let Some(a) = m.upgrade() { open_file_dialog(&a); }
        }));
        if crate::history::enabled() {
            let m = a.me.clone();
            add_btn(&col, "History (Ctrl+H)", Box::new(move || {
                if let Some(a) = m.upgrade() { history_window(&a); }
            }));
        }
        add_btn(&col, "Reader mode (Ctrl+Alt+R)", Box::new({
            let m = a.me.clone();
            move || { if let Some(a) = m.upgrade() { toggle_reader_mode(&a); } }
        }));
        add_btn(&col, "Command palette (Ctrl+K)", Box::new({
            let m = a.me.clone();
            move || { if let Some(a) = m.upgrade() { open_command_palette(&a); } }
        }));
        add_btn(&col, "New Incognito window (Ctrl+Shift+N)", Box::new(launch_incognito));
        let m = a.me.clone();
        add_btn(&col, "Toggle split view (Ctrl+Shift+S)", Box::new(move || {
            if let Some(a) = m.upgrade() { toggle_split(&a, None); }
        }));
        let split_hdr = gtk4::Label::new(Some("Split workspaces"));
        split_hdr.set_xalign(0.0);
        split_hdr.add_css_class("menu-section");
        col.append(&split_hdr);
        for p in crate::bookmarks::split_presets() {
            let pid = p.id.clone();
            let pid_del = p.id.clone();
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
            let open_btn = gtk4::Button::with_label(&format!("  {}  — {} + {}", p.name, short_host(&p.left), short_host(&p.right)));
            open_btn.add_css_class("flat");
            open_btn.add_css_class("menu-item");
            open_btn.set_hexpand(true);
            if let Some(l) = open_btn.child().and_then(|c| c.downcast::<gtk4::Label>().ok()) {
                l.set_xalign(0.0);
                l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            }
            let pw_o = pop.downgrade();
            let m = a.me.clone();
            open_btn.connect_clicked(move |_| {
                if let Some(p) = pw_o.upgrade() { p.popdown(); }
                if let Some(a) = m.upgrade() { open_split_by_id(&a, &pid); }
            });
            let del_btn = gtk4::Button::with_label("×");
            del_btn.add_css_class("flat");
            del_btn.add_css_class("bmchip");
            del_btn.set_tooltip_text(Some("Delete split preset"));
            let pw_d = pop.downgrade();
            let m_d = a.me.clone();
            del_btn.connect_clicked(move |_| {
                crate::bookmarks::remove_split_preset(&pid_del);
                if let Some(p) = pw_d.upgrade() { p.popdown(); }
                if let Some(a) = m_d.upgrade() { push_home_update(&a); }
            });
            row.append(&open_btn);
            row.append(&del_btn);
            col.append(&row);
        }

        if !is_incognito() {
            col.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
            let h = gtk4::Label::new(Some("Bookmarks bar"));
            h.set_xalign(0.0);
            h.add_css_class("menu-section");
            col.append(&h);
            let cur_bar = crate::bookmarks::bar_mode();
            for (mode, label) in [
                (crate::bookmarks::BarMode::NewTab, "Show on new tab only"),
                (crate::bookmarks::BarMode::Always, "Always show"),
                (crate::bookmarks::BarMode::Hidden, "Hide"),
            ] {
                let tick = if cur_bar == mode { "● " } else { "○ " };
                let m = a.me.clone();
                add_btn(&col, &format!("{tick}{label}"), Box::new(move || {
                    crate::bookmarks::set_bar_mode(mode);
                    if let Some(a) = m.upgrade() { refresh_bookmarks_bar(&a); }
                }));
            }
        }

        col.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
        let sh = gtk4::Label::new(Some("Protection & Safety"));
        sh.set_xalign(0.0);
        sh.add_css_class("menu-section");
        col.append(&sh);

        let cur_mode = a.mode_switch.selected();
        for (idx, label) in [
            (0u32, "Scripts: All (normal — best compatibility)"),
            (1u32, "Scripts: Site only (blocks third-party)"),
            (2u32, "Scripts: None (fastest, may break apps)"),
        ] {
            let tick = if cur_mode == idx { "● " } else { "○ " };
            let m = a.me.clone();
            add_btn(&col, &format!("{tick}{label}"), Box::new(move || {
                if let Some(a) = m.upgrade() {
                    a.ui_switch_mode(crate::modes::Mode::from_index(idx));
                }
            }));
        }

        if !crate::signed::agent_only() {
            let block_on = a.modes.borrow().block;
            let cb = gtk4::CheckButton::with_label("Block adverts & trackers");
            cb.set_active(block_on);
            let sub = gtk4::Label::new(Some("Blocks known advert and tracking domains on the next page load."));
            sub.set_xalign(0.0);
            sub.set_wrap(true);
            sub.set_max_width_chars(34);
            sub.add_css_class("menu-sub");
            let m = a.me.clone();
            cb.connect_toggled(move |_| {
                if let Some(a) = m.upgrade() {
                    a.toggle_block();
                    a.refresh_mode_switch();
                    show_block(&a);
                }
            });
            col.append(&cb);
            col.append(&sub);

            let pcfg = crate::plugins::config();
            let ck_cb = gtk4::CheckButton::with_label("Auto-reject cookie banners");
            ck_cb.set_active(pcfg.cookie_killer);
            ck_cb.connect_toggled(move |cb| {
                crate::plugins::set_cookie_killer_enabled(cb.is_active());
            });
            col.append(&ck_cb);

            let as_cb = gtk4::CheckButton::with_label("Anti-Slop (hide AI slop on social feeds)");
            as_cb.set_active(pcfg.antislop.enabled);
            let m = a.me.clone();
            as_cb.connect_toggled(move |cb| {
                let on = cb.is_active();
                crate::plugins::set_antislop_enabled(on);
                if let Some(a) = m.upgrade() {
                    if let (Some(id), Some(v)) = (a.current.get(), a.current_view()) {
                        let u = v.uri().map(|s| s.to_string()).unwrap_or_default();
                        if crate::plugins::is_antislop_url(&u) {
                            a.reload(id);
                        }
                    }
                }
            });
            col.append(&as_cb);

            let sens_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
            for (lvl, name) in [(2u8, "Strict (2)"), (3u8, "Normal (3)"), (5u8, "Relaxed (5)")] {
                let label = if pcfg.antislop.threshold == lvl { format!("● {name}") } else { name.to_string() };
                let b = gtk4::Button::with_label(&label);
                b.add_css_class("flat");
                b.add_css_class("bmchip");
                let m = a.me.clone();
                let pw2 = pop.downgrade();
                b.connect_clicked(move |_| {
                    crate::plugins::set_antislop_threshold(lvl);
                    if let Some(p) = pw2.upgrade() { p.popdown(); }
                    if let Some(a) = m.upgrade() {
                        if let (Some(id), Some(v)) = (a.current.get(), a.current_view()) {
                            let u = v.uri().map(|s| s.to_string()).unwrap_or_default();
                            if crate::plugins::is_antislop_url(&u) {
                                a.reload(id);
                            }
                        }
                    }
                });
                sens_row.append(&b);
            }
            col.append(&sens_row);

            let as_rm = gtk4::CheckButton::with_label("Hide slop completely (no placeholder bar)");
            as_rm.set_active(pcfg.antislop.remove);
            let m_rm = a.me.clone();
            as_rm.connect_toggled(move |cb| {
                crate::plugins::set_antislop_remove(cb.is_active());
                if let Some(a) = m_rm.upgrade() {
                    if let (Some(id), Some(v)) = (a.current.get(), a.current_view()) {
                        let u = v.uri().map(|s| s.to_string()).unwrap_or_default();
                        if crate::plugins::is_antislop_url(&u) {
                            a.reload(id);
                        }
                    }
                }
            });
            col.append(&as_rm);

            let user_plugins = crate::plugins::list_user_plugins();
            for plugin in user_plugins {
                let pid = plugin.id.clone();
                let ucb = gtk4::CheckButton::with_label(&plugin.name);
                ucb.set_active(crate::plugins::is_user_plugin_enabled(&pid));
                ucb.connect_toggled(move |cb| {
                    crate::plugins::set_user_plugin_enabled(&pid, cb.is_active());
                });
                col.append(&ucb);
            }

            let st = crate::stats::snapshot();
            let stats_lbl = gtk4::Label::new(Some(&format!(
                "Blocked totals: {} trackers · {} slop · {} cookies · {} scripts",
                st.trackers, st.slop, st.cookies, st.scripts
            )));
            stats_lbl.set_xalign(0.0);
            stats_lbl.set_wrap(true);
            stats_lbl.set_max_width_chars(34);
            stats_lbl.add_css_class("menu-sub");
            col.append(&stats_lbl);
        }

        if !is_incognito() {
            col.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
            let dh = gtk4::Label::new(Some("Defaults"));
            dh.set_xalign(0.0);
            dh.add_css_class("menu-section");
            col.append(&dh);

            let prefs = crate::prefs::get();
            let focus_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
            let fl = gtk4::Label::new(Some("New tab focus:"));
            fl.add_css_class("menu-sub");
            focus_row.append(&fl);
            for (val, label) in [("search", "Main search"), ("address", "Address bar")] {
                let text = if prefs.new_tab_focus == val { format!("● {label}") } else { label.to_string() };
                let b = gtk4::Button::with_label(&text);
                b.add_css_class("flat");
                b.add_css_class("bmchip");
                let pw2 = pop.downgrade();
                let m = a.me.clone();
                b.connect_clicked(move |_| {
                    crate::prefs::set_new_tab_focus(val);
                    if let Some(p) = pw2.upgrade() { p.popdown(); }
                    if let Some(a) = m.upgrade() {
                        push_home_update(&a);
                        // The address bar shows or hides on Home with this choice, at once.
                        sync_home_chrome(&a, current_is_home(&a));
                    }
                });
                focus_row.append(&b);
            }
            col.append(&focus_row);

            let eng_lbl = gtk4::Label::new(Some("Default search engine"));
            eng_lbl.set_xalign(0.0);
            eng_lbl.add_css_class("menu-sub");
            col.append(&eng_lbl);
            let eng_row1 = gtk4::Box::new(gtk4::Orientation::Horizontal, 3);
            let eng_row2 = gtk4::Box::new(gtk4::Orientation::Horizontal, 3);
            for (i, (id, label)) in crate::prefs::SEARCH_ENGINES.iter().enumerate() {
                let text = if prefs.search_engine == *id { format!("● {label}") } else { (*label).to_string() };
                let b = gtk4::Button::with_label(&text);
                b.add_css_class("flat");
                b.add_css_class("bmchip");
                let id_s = (*id).to_string();
                let pw2 = pop.downgrade();
                let m = a.me.clone();
                b.connect_clicked(move |_| {
                    crate::prefs::set_search_engine(&id_s);
                    if let Some(p) = pw2.upgrade() { p.popdown(); }
                    if let Some(a) = m.upgrade() { push_home_update(&a); }
                });
                if i < 3 { eng_row1.append(&b); } else { eng_row2.append(&b); }
            }
            col.append(&eng_row1);
            col.append(&eng_row2);

            let ntp_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
            let nl = gtk4::Label::new(Some("New tab page:"));
            nl.add_css_class("menu-sub");
            ntp_row.append(&nl);
            for (val, label) in [("home", "Home"), ("blank", "Blank")] {
                let text = if prefs.new_tab_page == val { format!("● {label}") } else { label.to_string() };
                let b = gtk4::Button::with_label(&text);
                b.add_css_class("flat");
                b.add_css_class("bmchip");
                let pw2 = pop.downgrade();
                b.connect_clicked(move |_| {
                    crate::prefs::set_new_tab_page(val);
                    if let Some(p) = pw2.upgrade() { p.popdown(); }
                });
                ntp_row.append(&b);
            }
            col.append(&ntp_row);

            let lay_lbl = gtk4::Label::new(Some("Tab layout (Ctrl+B toggles vertical)"));
            lay_lbl.set_xalign(0.0);
            lay_lbl.add_css_class("menu-sub");
            col.append(&lay_lbl);
            let lay_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 3);
            for (val, label) in [("horizontal", "Horizontal"), ("vertical", "Vertical"), ("compact", "Compact")] {
                let text = if prefs.tab_layout == val { format!("● {label}") } else { label.to_string() };
                let b = gtk4::Button::with_label(&text);
                b.add_css_class("flat");
                b.add_css_class("bmchip");
                let pw2 = pop.downgrade();
                let m = a.me.clone();
                b.connect_clicked(move |_| {
                    crate::prefs::set_tab_layout(val);
                    if let Some(p) = pw2.upgrade() { p.popdown(); }
                    if let Some(a) = m.upgrade() { apply_tab_layout(&a); }
                });
                lay_row.append(&b);
            }
            col.append(&lay_row);

            let st_cb = gtk4::CheckButton::with_label("Group vertical tabs by site");
            st_cb.set_active(prefs.tab_stacks);
            let m = a.me.clone();
            st_cb.connect_toggled(move |cb| {
                crate::prefs::set_tab_stacks(cb.is_active());
                if let Some(a) = m.upgrade() { sync_tab_stacks(&a); }
            });
            col.append(&st_cb);
        }

        pop.set_child(Some(&col));
    });
}

fn short_host(u: &str) -> String {
    glib::Uri::parse(u, glib::UriFlags::NONE)
        .ok()
        .and_then(|p| p.host().map(|h| h.to_string()))
        .map(|h| h.strip_prefix("www.").unwrap_or(&h).to_string())
        .unwrap_or_else(|| u.to_string())
}

pub fn push_home_update(a: &App) {
    if let (Some(home), Some(v)) = (crate::home::url(), a.current_view()) {
        if v.uri().as_deref() == Some(home) {
            let (n, awake) = {
                let t = a.tabs.borrow();
                (t.len(), t.iter().filter(|t| t.state == crate::tabs::State::Awake).count())
            };
            let mb: u64 = a
                .mem_label
                .text()
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            v.evaluate_javascript(&crate::home::memory_js(mb, n, awake), None, None, None::<&gtk4::gio::Cancellable>, |_| {});
        }
    }
}

/// Create a private (0700), non-symlink runtime directory for an Incognito window
/// under the user's private runtime base (`$XDG_RUNTIME_DIR` on Linux, `$TMPDIR` on macOS).
pub(crate) fn make_incognito_runtime_dir() -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let pid = std::process::id();
    let base = crate::plat::runtime_base()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(format!("/tmp/lite-uid-{}", unsafe { libc::getuid() })));
    if let Ok(m) = std::fs::symlink_metadata(&base) {
        if m.file_type().is_symlink() || !m.is_dir() || m.uid() != unsafe { libc::getuid() } {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "unsafe runtime base directory"));
        }
    } else {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&base)?;
    }
    for attempt in 0..8u32 {
        let dir = base.join(format!("lite-incognito-{pid}-{stamp}-{attempt}"));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "could not allocate unique incognito runtime dir"))
}

/// Spawn a fresh Incognito blank-canvas window in its own transient systemd cgroup unit
/// so its startup sweep never kills the parent window's tabs. Falls back to LITE_CG_DISABLE=1.
pub fn launch_incognito() {
    let Ok(exe) = std::env::current_exe() else { return };
    let Ok(rt_path) = make_incognito_runtime_dir() else { return };
    let rt = rt_path.to_string_lossy().to_string();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let pid = std::process::id();

    #[cfg(target_os = "linux")]
    {
        let unit = format!("lite-incog-{pid}-{stamp}");
        let mut cmd = std::process::Command::new("systemd-run");
        cmd.arg("--user")
            .arg("--unit")
            .arg(&unit)
            .arg("--quiet")
            .arg("--property=Delegate=yes")
            .arg("--property=MemoryMax=2G")
            .arg("--property=MemorySwapMax=512M")
            .arg(format!("--setenv=LITE_RUNTIME_DIR={rt}"))
            .arg(format!("--setenv=LITE_CG_UNIT={unit}"));
        for k in ["WAYLAND_DISPLAY", "GDK_BACKEND", "XDG_RUNTIME_DIR", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "HOME", "PATH"] {
            if let Ok(v) = std::env::var(k) {
                cmd.arg(format!("--setenv={k}={v}"));
            }
        }
        cmd.arg("--").arg(&exe).arg("--incognito");
        // A started launcher is not a started window: systemd-run exits with an error
        // when there is no user manager or the unit is refused. It is waited for off the
        // GTK thread (and so collected), and the plain start is used if it failed.
        if let Ok(mut launcher) = cmd.spawn() {
            let (exe2, rt2) = (exe.clone(), rt.clone());
            std::thread::spawn(move || {
                if !launcher.wait().map(|st| st.success()).unwrap_or(false) {
                    launch_incognito_direct(&exe2, &rt2);
                }
            });
            return;
        }
    }

    launch_incognito_direct(&exe, &rt);
}

/// Start the Incognito window as a plain child, with no unit and no memory cap of its own.
fn launch_incognito_direct(exe: &std::path::Path, rt: &str) {
    let _ = std::process::Command::new(exe)
        .arg("--incognito")
        .env("LITE_RUNTIME_DIR", rt)
        .env("LITE_CG_DISABLE", "1")
        .env_remove("LITE_SESSION")
        .env_remove("LITE_CG_UNIT")
        .spawn();
}

/// Current Split View secondary WebView, if Split View is open.
pub fn split_web_view() -> Option<webkit6::WebView> {
    SPLIT_VIEW.with(|s| s.borrow().as_ref().map(|x| x.1.clone()))
}

/// Toggle side-by-side split pane using a secondary WebView that shares the window's session.
/// Closing destroys the WebView and frees its memory immediately.
pub fn toggle_split(a: &App, url: Option<&str>) {
    let Some(paned) = SPLIT_PANED.with(|p| p.borrow().clone()) else { return };
    let existing = SPLIT_VIEW.with(|s| s.borrow().clone());
    if let Some((box_w, wv, entry)) = existing {
        if let Some(u) = url {
            let target = to_url(u);
            entry.set_text(&target);
            wv.load_uri(&target);
            return;
        }
        paned.set_end_child(None::<&gtk4::Widget>);
        let _ = box_w;
        SPLIT_VIEW.with(|s| *s.borrow_mut() = None);
        a.clear_split_sweep();
        return;
    }
    let start_url = url.map(to_url).unwrap_or_else(|| crate::bookmarks::split_preset()[1].clone());
    let start_url = crate::localmedia::maybe_serve_file_uri(&start_url).unwrap_or(start_url);
    let right = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let sbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    sbar.add_css_class("splitbar");
    let entry = gtk4::Entry::builder().hexpand(true).text(&start_url).placeholder_text("Split pane address").build();
    entry.add_css_class("addr");
    let swap_btn = gtk4::Button::from_icon_name("object-flip-horizontal-symbolic");
    swap_btn.add_css_class("flat");
    swap_btn.set_tooltip_text(Some("Swap left and right panes"));
    let save_pop = gtk4::Popover::new();
    let save_col = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    save_col.set_width_request(250);
    for set in [gtk4::Widget::set_margin_top, gtk4::Widget::set_margin_bottom, gtk4::Widget::set_margin_start, gtk4::Widget::set_margin_end] {
        set(save_col.upcast_ref(), 8);
    }
    let save_lbl = gtk4::Label::new(Some("Name this split"));
    save_lbl.set_xalign(0.0);
    save_lbl.add_css_class("menu-section");
    let save_name = gtk4::Entry::builder().placeholder_text("e.g. Docs + Claude").build();
    save_name.add_css_class("addr");
    let save_go = gtk4::Button::with_label("Save");
    save_col.append(&save_lbl);
    save_col.append(&save_name);
    save_col.append(&save_go);
    save_pop.set_child(Some(&save_col));

    let save_btn = gtk4::MenuButton::builder()
        .label("Save split")
        .popover(&save_pop)
        .tooltip_text("Name and save current left and right URLs as a split preset")
        .build();
    save_btn.add_css_class("flat");
    save_btn.add_css_class("bmchip");
    let close = gtk4::Button::from_icon_name("window-close-symbolic");
    close.add_css_class("flat");
    close.set_tooltip_text(Some("Close split view (Ctrl+Shift+S)"));
    sbar.append(&entry);
    sbar.append(&swap_btn);
    sbar.append(&save_btn);
    sbar.append(&close);

    let ucm = webkit6::UserContentManager::new();
    let split_human = !crate::signed::agent_only();
    crate::plugins::apply_to_ucm(&ucm, split_human);
    if split_human {
        ucm.register_script_message_handler("lite", Some(crate::tabs::WORLD));
        ucm.add_script(&webkit6::UserScript::for_world(
            crate::onepass::INLINE_JS,
            // Top frame only: see the note in tabs.rs where the same script is added.
            webkit6::UserContentInjectedFrames::TopFrame,
            webkit6::UserScriptInjectionTime::End,
            crate::tabs::WORLD,
            &[],
            &[],
        ));
    }
    let wv = webkit6::WebView::builder()
        .web_context(&a.ctx)
        .network_session(&a.ses)
        .settings(&a.settings)
        .user_content_manager(&ucm)
        .build();
    if split_human {
        let wv_weak = wv.downgrade();
        ucm.connect_script_message_received(Some("lite"), move |_, v| {
            let s = v.to_str().to_string();
            let m: serde_json::Value = serde_json::from_str(&s).unwrap_or_default();
            // The pane carries the same plugin scripts as a tab (Anti-Slop, cookie banner):
            // what they hide here counts on the Protection Scorecard too.
            if m["t"] == "blocked" {
                crate::stats::count_message(&m);
                return;
            }
            if let Some(wv) = wv_weak.upgrade() {
                let _ = crate::onepass::handle_inline_message(&wv, true, &m);
            }
        });
    }
    wv.set_vexpand(true);
    wv.set_hexpand(true);
    wv.set_can_focus(true);
    wheel_setup(&wv);
    // Allow OAuth popups (e.g. "Continue with Google" on claude.ai or x.com) to open
    // a real related popup tab so window.opener, postMessage, and window.close() work.
    // Do NOT intercept NewWindowAction here — let WebKit invoke connect_create directly.
    #[cfg(target_os = "linux")]
    {
        let me = a.me.clone();
        wv.connect_create(move |opener_wv, nav| {
            let a = me.upgrade()?;
            let n = nav.clone();
            let u = n.request().and_then(|r| r.uri()).map(|s| s.to_string()).unwrap_or_default();
            a.popup_from_view(opener_wv, &u)
        });
    }
    let e2 = entry.downgrade();
    wv.connect_uri_notify(move |w| {
        if let (Some(e), Some(u)) = (e2.upgrade(), w.uri()) {
            let shown = crate::localmedia::display_uri(&u).unwrap_or_else(|| u.to_string());
            if !shown.is_empty() {
                e.set_text(&shown);
            }
        }
    });
    let wv2 = wv.downgrade();
    entry.connect_activate(move |e| {
        if let Some(w) = wv2.upgrade() {
            let u = to_url(&e.text());
            let u = crate::localmedia::maybe_serve_file_uri(&u).unwrap_or(u);
            w.load_uri(&u);
        }
    });
    let me = a.me.clone();
    let e_swap = entry.downgrade();
    swap_btn.connect_clicked(move |_| {
        let (Some(a), Some(e)) = (me.upgrade(), e_swap.upgrade()) else { return };
        let (left_url, _) = current_url_title(&a);
        let right_url = e.text().to_string();
        if !right_url.is_empty() {
            submit(&a, &right_url);
        }
        if !left_url.is_empty() && left_url != "about:blank" && !crate::home::is_home_url(&left_url) {
            toggle_split(&a, Some(&left_url));
        }
    });
    let me_pop = a.me.clone();
    let e_pop = entry.downgrade();
    let n_pop = save_name.downgrade();
    save_pop.connect_show(move |_| {
        let (Some(a), Some(e), Some(n)) = (me_pop.upgrade(), e_pop.upgrade(), n_pop.upgrade()) else { return };
        let (left_raw, _) = current_url_title(&a);
        let right_raw = e.text().to_string();
        let default_name = format!("{} + {}", short_host(&to_url(&left_raw)), short_host(&to_url(&right_raw)));
        n.set_text(&default_name);
        n.grab_focus();
        n.select_region(0, -1);
    });
    let do_save = {
        let me = a.me.clone();
        let e_save = entry.downgrade();
        let n_save = save_name.downgrade();
        let p_save = save_pop.downgrade();
        let b_save = save_btn.downgrade();
        Rc::new(move || {
            let (Some(a), Some(e), Some(n)) = (me.upgrade(), e_save.upgrade(), n_save.upgrade()) else { return };
            let (left_raw, _) = current_url_title(&a);
            let right_raw = e.text().to_string();
            let left = to_url(&left_raw);
            let right = to_url(&right_raw);
            let typed = n.text().to_string();
            let name = if typed.trim().is_empty() {
                format!("{} + {}", short_host(&left), short_host(&right))
            } else {
                typed
            };
            // "Saved!" only when the preset is on disk; otherwise say so on the button
            // (its tooltip gives the reason) and keep the pop-over open with what was typed.
            let res = crate::bookmarks::add_split_preset(&name, &left, &right);
            if res.is_ok() {
                if let Some(p) = p_save.upgrade() { p.popdown(); }
                push_home_update(&a);
            }
            if let Some(b) = b_save.upgrade() {
                match &res {
                    Ok(_) => { b.set_label("Saved!"); b.set_tooltip_text(None); }
                    Err(e) => { b.set_label("Not saved"); b.set_tooltip_text(Some(e.message())); }
                }
                let bw = b.downgrade();
                glib::timeout_add_local_once(std::time::Duration::from_secs(if res.is_ok() { 2 } else { 4 }), crate::control::g0("ui.rs save_split", move || {
                    if let Some(b) = bw.upgrade() { b.set_label("Save split"); b.set_tooltip_text(None); }
                }));
            }
        })
    };
    let ds1 = do_save.clone();
    save_go.connect_clicked(move |_| ds1());
    let ds2 = do_save.clone();
    save_name.connect_activate(move |_| ds2());
    let me = a.me.clone();
    close.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() {
            toggle_split(&a, None);
        }
    });
    let overlay = gtk4::Overlay::new();
    overlay.set_child(Some(&wv));
    overlay.set_vexpand(true);
    overlay.set_hexpand(true);

    let crash_box = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    crash_box.add_css_class("crash");
    crash_box.set_halign(gtk4::Align::Center);
    crash_box.set_valign(gtk4::Align::Center);
    crash_box.append(&gtk4::Label::new(Some("This split pane stopped responding.")));
    let crash_reload = gtk4::Button::with_label("Reload");
    let wv_cr = wv.downgrade();
    let cb_cr = crash_box.downgrade();
    crash_reload.connect_clicked(move |_| {
        if let Some(cb) = cb_cr.upgrade() { cb.set_visible(false); }
        if let Some(w) = wv_cr.upgrade() { w.reload(); }
    });
    crash_box.append(&crash_reload);
    crash_box.set_visible(false);
    overlay.add_overlay(&crash_box);

    let cb_term = crash_box.downgrade();
    wv.connect_web_process_terminated(move |_, _| {
        if let Some(cb) = cb_term.upgrade() { cb.set_visible(true); }
    });
    let cb_load = crash_box.downgrade();
    wv.connect_load_changed(move |_, ev| {
        if matches!(ev, webkit6::LoadEvent::Started | webkit6::LoadEvent::Committed) {
            if let Some(cb) = cb_load.upgrade() { cb.set_visible(false); }
        }
    });

    right.append(&sbar);
    right.append(&overlay);
    paned.set_end_child(Some(&right));
    let width = a.win.width();
    if width > 200 {
        paned.set_position(width / 2);
    }
    wv.load_uri(&start_url);
    SPLIT_VIEW.with(|s| *s.borrow_mut() = Some((right, wv, entry)));
}

/// Load the saved split preset (default: x.com left, claude.ai right).
pub fn open_split_preset(a: &App) {
    let pair = crate::bookmarks::split_preset();
    submit(a, &pair[0]);
    toggle_split(a, Some(&pair[1]));
}

/// Open a built-in or custom split preset by its ID.
pub fn open_split_by_id(a: &App, id: &str) {
    if let Some(p) = crate::bookmarks::find_split_preset(id) {
        submit(a, &p.left);
        toggle_split(a, Some(&p.right));
    }
}

/// Toggle Reader Mode (#25, Ctrl+Alt+R) inside lite's isolated script world.
pub fn toggle_reader_mode(a: &App) {
    if let Some(v) = a.current_view() {
        v.evaluate_javascript(
            crate::reader::toggle_js(),
            Some(crate::tabs::WORLD),
            None,
            None::<&gtk4::gio::Cancellable>,
            |_| {},
        );
    }
}

fn reader_button(app: &Rc<App>) {
    let Some(bar) = app.addr.parent().and_then(|p| p.downcast::<gtk4::Box>().ok()) else { return };
    let b = gtk4::Button::from_icon_name("accessories-dictionary-symbolic");
    b.add_css_class("flat");
    b.set_tooltip_text(Some("Reader mode (Ctrl+Alt+R)"));
    let me = app.me.clone();
    b.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() { toggle_reader_mode(&a); }
    });
    bar.append(&b);
    READER_BTN.with(|r| *r.borrow_mut() = Some(b));
}

fn split_toolbar_button(app: &Rc<App>) {
    let Some(bar) = app.addr.parent().and_then(|p| p.downcast::<gtk4::Box>().ok()) else { return };
    let b = gtk4::Button::from_icon_name("view-dual-symbolic");
    b.add_css_class("flat");
    b.set_tooltip_text(Some("Toggle split view (Ctrl+Shift+S)"));
    let me = app.me.clone();
    b.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() { toggle_split(&a, None); }
    });
    bar.append(&b);
}

// ------------------------------------------------ Phase 2 (#28): Vertical sidebar & tab stacks

fn sidebar_controls(app: &Rc<App>) {
    if let Some(bar) = app.addr.parent().and_then(|p| p.downcast::<gtk4::Box>().ok()) {
        let toggle = gtk4::Button::from_icon_name("sidebar-show-symbolic");
        toggle.add_css_class("flat");
        toggle.set_tooltip_text(Some("Toggle vertical sidebar (Ctrl+B)"));
        let me = app.me.clone();
        toggle.connect_clicked(move |_| {
            if let Some(a) = me.upgrade() { toggle_vertical_sidebar(&a); }
        });
        bar.prepend(&toggle);
    }

    let Some(lui) = LAYOUT_UI.with(|l| l.borrow().clone()) else { return };
    let me = app.me.clone();
    lui.strip_new.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() { open_new_tab(&a); }
    });
    let me = app.me.clone();
    lui.side_new.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() { open_new_tab(&a); }
    });
    let me = app.me.clone();
    lui.side_collapse.connect_clicked(move |_| {
        if let Some(a) = me.upgrade() { toggle_vertical_sidebar(&a); }
    });
    let me = app.me.clone();
    lui.stack_btn.connect_clicked(move |btn| {
        let next = !crate::prefs::tab_stacks();
        crate::prefs::set_tab_stacks(next);
        if next { btn.add_css_class("active"); } else { btn.remove_css_class("active"); }
        if let Some(a) = me.upgrade() { sync_tab_stacks(&a); }
    });
    if crate::prefs::tab_stacks() {
        lui.stack_btn.add_css_class("active");
    }

    // Hover auto-expand / collapse in compact mode.
    let motion = gtk4::EventControllerMotion::new();
    let me_in = app.me.clone();
    motion.connect_enter(move |_, _, _| {
        SIDEBAR_HOVER.with(|h| h.set(true));
        if crate::prefs::tab_layout() == "compact" {
            if let Some(a) = me_in.upgrade() { apply_sidebar_width(&a); }
        }
    });
    let me_out = app.me.clone();
    motion.connect_leave(move |_| {
        SIDEBAR_HOVER.with(|h| h.set(false));
        if crate::prefs::tab_layout() == "compact" {
            if let Some(a) = me_out.upgrade() { apply_sidebar_width(&a); }
        }
    });
    lui.sidebar.add_controller(motion);
}

pub fn toggle_vertical_sidebar(a: &App) {
    let next = if crate::prefs::tab_layout() == "horizontal" { "vertical" } else { "horizontal" };
    crate::prefs::set_tab_layout(next);
    apply_tab_layout(a);
}

fn apply_sidebar_width(a: &App) {
    let Some(lui) = LAYOUT_UI.with(|l| l.borrow().clone()) else { return };
    let layout = crate::prefs::tab_layout();
    let compact_collapsed = layout == "compact" && !SIDEBAR_HOVER.with(|h| h.get());
    let w = if compact_collapsed { 48 } else { 236 };
    lui.sidebar.set_size_request(w, -1);
    lui.side_title.set_visible(!compact_collapsed);
    lui.stack_btn.set_visible(!compact_collapsed);
    lui.side_collapse.set_visible(!compact_collapsed);
    let _ = a;
}

pub fn apply_tab_layout(a: &App) {
    let Some(lui) = LAYOUT_UI.with(|l| l.borrow().clone()) else { return };
    let layout = crate::prefs::tab_layout();
    let is_vert = layout != "horizontal";

    if let Some(parent) = lui.strip_scroll.parent().and_then(|p| p.downcast::<gtk4::Box>().ok()) {
        if (is_vert && parent != lui.side_slot) || (!is_vert && parent != lui.top_slot) {
            parent.remove(&lui.strip_scroll);
        }
    }
    if is_vert {
        if lui.strip_scroll.parent().is_none() {
            lui.side_slot.append(&lui.strip_scroll);
        }
        lui.strip.set_orientation(gtk4::Orientation::Vertical);
        lui.strip.add_css_class("vertical");
        lui.strip_scroll.set_vexpand(true);
        lui.strip_scroll.set_hexpand(true);
        lui.strip_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        lui.sidebar.set_visible(true);
        lui.top_slot.set_visible(false);
        apply_sidebar_width(a);
    } else {
        if lui.strip_scroll.parent().is_none() {
            lui.top_slot.prepend(&lui.strip_scroll);
        }
        lui.strip.set_orientation(gtk4::Orientation::Horizontal);
        lui.strip.remove_css_class("vertical");
        lui.strip_scroll.set_vexpand(false);
        lui.strip_scroll.set_hexpand(true);
        lui.strip_scroll.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Never);
        lui.sidebar.set_visible(false);
        lui.top_slot.set_visible(true);
    }
    if crate::prefs::tab_stacks() {
        lui.stack_btn.add_css_class("active");
    } else {
        lui.stack_btn.remove_css_class("active");
    }
    sync_tab_stacks(a);
}

/// Remove stack headers and optionally re-group vertical tabs sharing the same domain (>= 2 tabs).
pub fn sync_tab_stacks(a: &App) {
    let strip = &a.strip;
    // Always remove old stack header widgets first.
    let mut old_headers = vec![];
    let mut child = strip.first_child();
    while let Some(w) = child {
        child = w.next_sibling();
        if w.widget_name().starts_with("lite-stack-hdr:") {
            old_headers.push(w);
        }
    }
    for h in old_headers {
        strip.remove(&h);
    }

    let tabs_snapshot: Vec<(u32, String, gtk4::Box)> = a
        .tabs
        .borrow()
        .iter()
        .map(|t| (t.id, short_host(&t.uri), t.button.clone()))
        .collect();

    let enabled = crate::prefs::tab_layout() != "horizontal" && crate::prefs::tab_stacks();
    if !enabled {
        for (_, _, btn) in tabs_snapshot {
            btn.set_visible(true);
        }
        return;
    }

    // Group tabs by domain preserving first-seen order.
    let mut order: Vec<String> = vec![];
    let mut groups: std::collections::HashMap<String, Vec<(u32, gtk4::Box)>> = std::collections::HashMap::new();
    for (id, host, btn) in tabs_snapshot {
        let key = if host.is_empty() || host.starts_with("file:") || host == "about:blank" {
            "other".to_string()
        } else {
            host
        };
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push((id, btn));
    }

    let cur = a.current.get();
    for domain in order {
        let Some(items) = groups.remove(&domain) else { continue };
        if items.len() < 2 || domain == "other" {
            for (_, btn) in items {
                btn.set_visible(true);
                strip.reorder_child_after(&btn, strip.last_child().as_ref());
            }
            continue;
        }
        let collapsed = COLLAPSED_DOMAINS.with(|c| c.borrow().contains(&domain));
        let arrow = if collapsed { "▸" } else { "▾" };
        let hdr = gtk4::Button::with_label(&format!("{arrow} {domain} ({})", items.len()));
        hdr.set_widget_name(&format!("lite-stack-hdr:{domain}"));
        hdr.add_css_class("flat");
        hdr.add_css_class("stack-head");
        if let Some(l) = hdr.child().and_then(|c| c.downcast::<gtk4::Label>().ok()) {
            l.set_xalign(0.0);
        }
        let d_clone = domain.clone();
        let me = a.me.clone();
        hdr.connect_clicked(move |_| {
            COLLAPSED_DOMAINS.with(|c| {
                let mut set = c.borrow_mut();
                if !set.remove(&d_clone) {
                    set.insert(d_clone.clone());
                }
            });
            if let Some(a) = me.upgrade() { sync_tab_stacks(&a); }
        });
        strip.append(&hdr);
        for (id, btn) in items {
            // Keep the active tab visible even when its stack is collapsed.
            btn.set_visible(!collapsed || Some(id) == cur);
            strip.reorder_child_after(&btn, strip.last_child().as_ref());
        }
    }
}

pub fn test_layout(a: &App, args: &[String]) -> serde_json::Value {
    match args.first().map(|s| s.as_str()) {
        Some("horizontal") | Some("vertical") | Some("compact") => {
            let mode = args[0].as_str();
            crate::prefs::set_tab_layout(mode);
            apply_tab_layout(a);
        }
        Some("stacks-on") => {
            crate::prefs::set_tab_stacks(true);
            sync_tab_stacks(a);
        }
        Some("stacks-off") => {
            crate::prefs::set_tab_stacks(false);
            sync_tab_stacks(a);
        }
        _ => {}
    }
    let mut stack_headers = 0usize;
    let mut c = a.strip.first_child();
    while let Some(w) = c {
        c = w.next_sibling();
        if w.widget_name().starts_with("lite-stack-hdr:") {
            stack_headers += 1;
        }
    }
    serde_json::json!({
        "ok": true,
        "tab_layout": crate::prefs::tab_layout(),
        "tab_stacks": crate::prefs::tab_stacks(),
        "stack_headers": stack_headers,
        "sidebar_visible": LAYOUT_UI.with(|l| l.borrow().as_ref().map(|x| x.sidebar.is_visible()).unwrap_or(false)),
    })
}

// ------------------------------------------------ Phase 1 (#27): Global Ctrl+K Command Palette

#[derive(Clone)]
struct PaletteItem {
    title: String,
    sub: String,
    badge: String,
    run: std::rc::Rc<dyn Fn(&App)>,
}

fn build_palette_items(a: &App, query: &str) -> Vec<PaletteItem> {
    let ql = query.trim().to_ascii_lowercase();
    let mut out: Vec<PaletteItem> = vec![];

    // 1. Open tabs
    let tabs: Vec<(u32, String, String, crate::tabs::State)> = a
        .tabs
        .borrow()
        .iter()
        .map(|t| (t.id, t.title.clone(), t.uri.clone(), t.state))
        .collect();
    for (id, title, uri, st) in tabs {
        let label = if title.trim().is_empty() { uri.clone() } else { title };
        let badge = match st {
            crate::tabs::State::Asleep => "☾ 0 MB".to_string(),
            crate::tabs::State::Frozen => "❄ Frozen".to_string(),
            crate::tabs::State::Crashed => "Crashed".to_string(),
            crate::tabs::State::Awake => "Tab".to_string(),
        };
        out.push(PaletteItem {
            title: label,
            sub: short_host(&uri),
            badge,
            run: std::rc::Rc::new(move |a| a.show(id, None)),
        });
    }

    // 2. Split presets
    for p in crate::bookmarks::split_presets() {
        let pid = p.id.clone();
        out.push(PaletteItem {
            title: format!("Split: {}", p.name),
            sub: format!("{} + {}", short_host(&p.left), short_host(&p.right)),
            badge: if p.builtin { "Split".into() } else { "Custom".into() },
            run: std::rc::Rc::new(move |a| open_split_by_id(a, &pid)),
        });
    }

    // 3. Quick commands
    let cmds: Vec<(&str, &str, &str, std::rc::Rc<dyn Fn(&App)>)> = vec![
        ("Reader mode", "Clean distraction-free article view", "Ctrl+Alt+R", std::rc::Rc::new(toggle_reader_mode)),
        ("Toggle vertical sidebar", "Switch between horizontal and vertical tabs", "Ctrl+B", std::rc::Rc::new(toggle_vertical_sidebar)),
        ("Cycle tab layout", "Horizontal → Vertical → Compact auto-hide", "Layout", std::rc::Rc::new(|a| {
            crate::prefs::cycle_tab_layout();
            apply_tab_layout(a);
        })),
        ("Toggle split view", "Open or close the side-by-side split pane", "Ctrl+Shift+S", std::rc::Rc::new(|a| toggle_split(a, None))),
        ("New Incognito window", "Isolated window — nothing saved", "Ctrl+Shift+N", std::rc::Rc::new(|_| launch_incognito())),
        ("Open local file…", "HTML, MP4 video, image, or PDF", "Ctrl+O", std::rc::Rc::new(open_file_dialog)),
        ("Open full history", "Browse saved history", "Ctrl+H", std::rc::Rc::new(|a| {
            if crate::history::enabled() { history_window(a); }
        })),
        ("Toggle Anti-Slop filter", "Hide AI slop on social feeds", "Shield", std::rc::Rc::new(|_| {
            let cur = crate::plugins::config().antislop.enabled;
            crate::plugins::set_antislop_enabled(!cur);
        })),
        ("Toggle Cookie Banner Auto-Reject", "Auto-dismiss cookie consent walls", "Shield", std::rc::Rc::new(|_| {
            let cur = crate::plugins::config().cookie_killer;
            crate::plugins::set_cookie_killer_enabled(!cur);
        })),
        ("Toggle Block adverts & trackers", "Toggle network-level tracker blocking", "Shield", std::rc::Rc::new(|a| {
            a.toggle_block();
            a.refresh_mode_switch();
            show_block(a);
        })),
    ];
    for (t, s, b, f) in cmds {
        out.push(PaletteItem { title: t.into(), sub: s.into(), badge: b.into(), run: f });
    }

    // 4. Bookmarks
    for bm in crate::bookmarks::list() {
        let u = bm.url.clone();
        out.push(PaletteItem {
            title: bm.title,
            sub: short_host(&u),
            badge: "Bookmark".into(),
            run: std::rc::Rc::new(move |a| submit(a, &u)),
        });
    }

    if ql.is_empty() {
        return out.into_iter().take(16).collect();
    }
    let mut filtered: Vec<PaletteItem> = out
        .into_iter()
        .filter(|it| {
            it.title.to_ascii_lowercase().contains(&ql)
                || it.sub.to_ascii_lowercase().contains(&ql)
                || it.badge.to_ascii_lowercase().contains(&ql)
        })
        .take(12)
        .collect();

    // Search / open fallback at the bottom when user typed text.
    let q_owned = query.trim().to_string();
    let eng_label = crate::prefs::search_engine_label(&crate::prefs::search_engine());
    let target = to_url(&q_owned);
    filtered.push(PaletteItem {
        title: if crate::prefs::is_search_url(&target) {
            format!("Search {eng_label} for “{q_owned}”")
        } else {
            format!("Open {q_owned}")
        },
        sub: target.clone(),
        badge: "Enter".into(),
        run: std::rc::Rc::new(move |a| submit(a, &q_owned)),
    });
    filtered
}

pub fn open_command_palette(a: &App) {
    let pop = PALETTE_STATE.with(|s| s.borrow().as_ref().map(|x| x.0.clone()));
    if let Some((pop, entry, list)) = PALETTE_STATE.with(|s| s.borrow().clone()) {
        entry.set_text("");
        refill_palette(a, &list, "");
        pop.popup();
        entry.grab_focus();
        return;
    }
    let _ = pop;
    let pop = gtk4::Popover::new();
    if let Some(parent) = a.addr.parent() {
        pop.set_parent(&parent);
    } else {
        pop.set_parent(&a.addr);
    }
    pop.set_autohide(true);
    pop.set_has_arrow(false);
    pop.set_position(gtk4::PositionType::Bottom);
    pop.set_halign(gtk4::Align::Center);

    let col = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    col.set_width_request(540);
    for set in [gtk4::Widget::set_margin_top, gtk4::Widget::set_margin_bottom, gtk4::Widget::set_margin_start, gtk4::Widget::set_margin_end] {
        set(col.upcast_ref(), 8);
    }

    let entry = gtk4::SearchEntry::new();
    entry.set_placeholder_text(Some("Search tabs, bookmarks, splits, or commands…"));
    let list = gtk4::ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::Single);
    let scroll = gtk4::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(380)
        .build();
    col.append(&entry);
    col.append(&scroll);
    pop.set_child(Some(&col));

    let items_ref: std::rc::Rc<std::cell::RefCell<Vec<PaletteItem>>> = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let me = a.me.clone();
    let ir = items_ref.clone();
    let lw = list.downgrade();
    let refill = std::rc::Rc::new(move |a: &App, q: &str| {
        let Some(list) = lw.upgrade() else { return };
        while let Some(r) = list.row_at_index(0) {
            list.remove(&r);
        }
        let items = build_palette_items(a, q);
        for it in &items {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            row.add_css_class("palette-row");
            let txt = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
            txt.set_hexpand(true);
            let l1 = gtk4::Label::new(Some(&it.title));
            l1.set_xalign(0.0);
            l1.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            let l2 = gtk4::Label::new(Some(&it.sub));
            l2.set_xalign(0.0);
            l2.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            l2.add_css_class("palette-row-sub");
            txt.append(&l1);
            txt.append(&l2);
            let badge = gtk4::Label::new(Some(&it.badge));
            badge.add_css_class("palette-row-end");
            badge.set_valign(gtk4::Align::Center);
            row.append(&txt);
            row.append(&badge);
            list.append(&row);
        }
        if let Some(first) = list.row_at_index(0) {
            list.select_row(Some(&first));
        }
        *ir.borrow_mut() = items;
    });

    // Save refill target items in PALETTE_STATE via simple closure-free rebuild on activate.
    let me_c = a.me.clone();
    let refill_c = refill.clone();
    entry.connect_search_changed(move |se| {
        if let Some(a) = me_c.upgrade() {
            refill_c(&a, &se.text());
        }
    });

    let pw_act = pop.downgrade();
    let me_act = a.me.clone();
    let ir_act = items_ref.clone();
    list.connect_row_activated(move |_, row| {
        let idx = row.index().max(0) as usize;
        let run = ir_act.borrow().get(idx).map(|x| x.run.clone());
        if let Some(p) = pw_act.upgrade() { p.popdown(); }
        if let (Some(a), Some(f)) = (me_act.upgrade(), run) { f(&a); }
    });

    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let lw_k = list.downgrade();
    let pw_k = pop.downgrade();
    let me_k = a.me.clone();
    let ir_k = items_ref.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        let (Some(list), Some(pop)) = (lw_k.upgrade(), pw_k.upgrade()) else {
            return glib::Propagation::Proceed;
        };
        match key {
            gdk::Key::Escape => {
                pop.popdown();
                glib::Propagation::Stop
            }
            gdk::Key::Down | gdk::Key::Up => {
                let n = list.observe_children().n_items() as i32;
                if n > 0 {
                    let cur = list.selected_row().map(|r| r.index()).unwrap_or(0);
                    let next = if key == gdk::Key::Down { (cur + 1).min(n - 1) } else { (cur - 1).max(0) };
                    if let Some(r) = list.row_at_index(next) {
                        list.select_row(Some(&r));
                    }
                }
                glib::Propagation::Stop
            }
            gdk::Key::Return | gdk::Key::KP_Enter => {
                let idx = list.selected_row().map(|r| r.index()).unwrap_or(0).max(0) as usize;
                let run = ir_k.borrow().get(idx).map(|x| x.run.clone());
                pop.popdown();
                if let (Some(a), Some(f)) = (me_k.upgrade(), run) { f(&a); }
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    entry.add_controller(keys);

    let refill_open = refill.clone();
    let ew_open = entry.downgrade();
    pop.connect_show(move |_| {
        if let (Some(a), Some(e)) = (me.upgrade(), ew_open.upgrade()) {
            refill_open(&a, &e.text());
        }
    });

    PALETTE_STATE.with(|s| *s.borrow_mut() = Some((pop.clone(), entry.clone(), list.clone())));
    refill(a, "");
    pop.popup();
    entry.grab_focus();
}

fn refill_palette(a: &App, list: &gtk4::ListBox, q: &str) {
    let _ = (a, list, q);
    // The connect_show handler refreshes items cleanly when the popover opens.
}

pub fn test_chrome(a: &App) -> serde_json::Value {
    let on_home = current_is_home(a);
    let star_visible = STAR_BTN.with(|s| s.borrow().as_ref().map(|w| w.is_visible()).unwrap_or(false));
    let reader_visible = READER_BTN.with(|s| s.borrow().as_ref().map(|w| w.is_visible()).unwrap_or(false));
    let bmbar_visible = BMBAR.with(|s| s.borrow().as_ref().map(|w| w.is_visible()).unwrap_or(false));
    serde_json::json!({
        "ok": true,
        "on_home": on_home,
        "addr_visible": gtk4::prelude::WidgetExt::is_visible(&a.addr),
        "star_visible": star_visible,
        "reader_visible": reader_visible,
        "bmbar_visible": bmbar_visible,
    })
}

pub fn test_palette(a: &App, args: &[String]) -> serde_json::Value {
    match args.first().map(|s| s.as_str()) {
        Some("close") => {
            PALETTE_STATE.with(|s| {
                if let Some((pop, _, _)) = s.borrow().as_ref() { pop.popdown(); }
            });
        }
        Some("ctrl-k") => handle_ctrl_k(a),
        _ => open_command_palette(a),
    }
    let query = args.get(1).map(|s| s.as_str()).unwrap_or("");
    let (open, count) = PALETTE_STATE.with(|s| match s.borrow().as_ref() {
        Some((pop, entry, list)) => {
            if !query.is_empty() {
                entry.set_text(query);
            }
            (pop.is_visible(), list.observe_children().n_items())
        }
        None => (false, 0),
    });
    serde_json::json!({ "ok": true, "open": open, "items": count })
}

thread_local! {
    static HISTORY_WIN: std::cell::RefCell<Option<(gtk4::Window, gtk4::ListBox, gtk4::SearchEntry)>> = const { std::cell::RefCell::new(None) };
}

/// The history window: a search box, "Clear all", and one row per page or search,
/// newest first, each with "Remove". Clicking a row opens it in the shown tab.
pub fn history_window(a: &App) {
    let existing = HISTORY_WIN.with(|h| h.borrow().as_ref().map(|x| x.0.clone()));
    if let Some(w) = existing {
        refresh_history_window(a);
        w.present();
        return;
    }
    // No transient_for: prevents Hyprland/tiling WMs from pinning History as an undismissable modal.
    let w = gtk4::Window::builder().title("History").default_width(760).default_height(620).build();
    let col = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    col.set_margin_top(8);
    col.set_margin_bottom(8);
    col.set_margin_start(8);
    col.set_margin_end(8);
    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let find = gtk4::SearchEntry::new();
    find.set_hexpand(true);
    find.set_placeholder_text(Some("Find in history"));
    let clear = gtk4::Button::with_label("Clear all");
    top.append(&find);
    top.append(&clear);
    let note = gtk4::Label::new(Some("Kept only on this computer, in lite's profile folder. Pages older than 90 days, and beyond the newest 5,000, are dropped."));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("dim-label");
    let list = gtk4::ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::None);
    let scroll = gtk4::ScrolledWindow::builder().child(&list).vexpand(true).build();
    col.append(&top);
    col.append(&note);
    col.append(&scroll);
    w.set_child(Some(&col));
    // Clear all asks once more on the button itself (no extra dialog).
    let me = a.me.clone();
    clear.connect_clicked(move |b| {
        let Some(a) = me.upgrade() else { return };
        if b.label().as_deref() == Some("Clear all") {
            b.set_label("Click again to clear all");
            let bw = b.downgrade();
            glib::timeout_add_local_once(std::time::Duration::from_secs(4), crate::control::g0("ui.rs:707", move || {
                if let Some(b) = bw.upgrade() {
                    b.set_label("Clear all");
                }
            }));
        } else {
            crate::history::clear();
            b.set_label("Clear all");
            refresh_history_window(&a);
        }
    });
    let me = a.me.clone();
    find.connect_search_changed(move |_| {
        if let Some(a) = me.upgrade() {
            refresh_history_window(&a);
        }
    });
    // Ctrl+T and Ctrl+L work from here too: they go to the main window.
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let me = a.me.clone();
    let ww = w.downgrade();
    keys.connect_key_pressed(move |_, key, _, mods| {
        if key == gdk::Key::Escape {
            if let Some(win) = ww.upgrade() {
                win.close();
            }
            return glib::Propagation::Stop;
        }
        let Some(a) = me.upgrade().filter(|_| mods.contains(gdk::ModifierType::CONTROL_MASK) && !mods.contains(gdk::ModifierType::SHIFT_MASK)) else { return glib::Propagation::Proceed };
        match key.to_lower() {
            gdk::Key::t => new_tab_key(&a),
            gdk::Key::l => select_bar(&a),
            _ => return glib::Propagation::Proceed,
        }
        a.win.present();
        glib::Propagation::Stop
    });
    w.add_controller(keys);
    w.connect_close_request(|_| {
        HISTORY_WIN.with(|h| *h.borrow_mut() = None);
        glib::Propagation::Proceed
    });
    HISTORY_WIN.with(|h| *h.borrow_mut() = Some((w.clone(), list, find)));
    refresh_history_window(a);
    w.present();
}

/// Fill the history window's list again (after a change or a new search text).
fn refresh_history_window(a: &App) {
    let Some((_, list, find)) = HISTORY_WIN.with(|h| h.borrow().clone()) else { return };
    while let Some(r) = list.row_at_index(0) {
        list.remove(&r);
    }
    let words = find.text().to_string();
    let mut rows: Vec<(u64, String, String, String)> = crate::history::pages(500, &words)
        .into_iter()
        .map(|p| (p.last, if p.title.is_empty() { p.url.clone() } else { p.title.clone() }, format!("{} · {} visit{} · {}", crate::history::when(p.last), p.visits, if p.visits == 1 { "" } else { "s" }, p.url), p.url))
        .collect();
    rows.extend(crate::history::searches(500, &words).into_iter().map(|s| {
        (s.last, format!("Search: {}", s.words), format!("{} · searched {} time{}", crate::history::when(s.last), s.count, if s.count == 1 { "" } else { "s" }), s.words)
    }));
    rows.sort_by(|x, y| y.0.cmp(&x.0));
    if rows.is_empty() {
        list.append(&gtk4::Label::new(Some("Nothing in the history.")));
    }
    for (_, main, small, key) in rows {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let text = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        text.set_hexpand(true);
        let l1 = gtk4::Label::new(Some(&main));
        l1.set_xalign(0.0);
        l1.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let l2 = gtk4::Label::new(Some(&small));
        l2.set_xalign(0.0);
        l2.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        l2.add_css_class("dim-label");
        text.append(&l1);
        text.append(&l2);
        // The whole text part is a flat button: click to open.
        let open = gtk4::Button::new();
        open.set_child(Some(&text));
        open.add_css_class("flat");
        open.set_hexpand(true);
        let (me, k) = (a.me.clone(), key.clone());
        open.connect_clicked(move |_| {
            if let Some(a) = me.upgrade() {
                submit(&a, &k);
            }
        });
        let rm = gtk4::Button::with_label("Remove");
        let (me, k) = (a.me.clone(), key.clone());
        rm.connect_clicked(move |_| {
            if let Some(a) = me.upgrade() {
                crate::history::remove(&k);
                refresh_history_window(&a);
            }
        });
        row.append(&open);
        row.append(&rm);
        list.append(&row);
    }
}

/// Tests only (prod1): type `text` into the address bar as a person would (focus, mark
/// as typed, set the text) and report the suggestion list.
pub fn test_type(a: &App, text: &str) -> serde_json::Value {
    a.addr.grab_focus();
    SUGGEST.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.typed = true;
        }
    });
    a.addr.set_text(text);
    test_state(a)
}

/// Tests only (prod1): press Down, Up, Return or Escape in the address bar (through the
/// same function the real key handler calls; Return without a chosen suggestion does
/// what the bar's own Enter does).
pub fn test_key(a: &App, key: &str) -> serde_json::Value {
    let k = match key {
        "Down" => gdk::Key::Down,
        "Up" => gdk::Key::Up,
        "Return" => gdk::Key::Return,
        "Escape" => gdk::Key::Escape,
        _ => return serde_json::json!({"ok":false,"error":"key: Down, Up, Return or Escape"}),
    };
    let used = suggest_key(a, k, gdk::ModifierType::empty());
    if k == gdk::Key::Return && !used {
        submit(a, &a.addr.text());
    }
    let mut v = test_state(a);
    v["used"] = used.into();
    v
}

/// Tests only: what the suggestion list shows now.
fn test_state(a: &App) -> serde_json::Value {
    let _ = a;
    SUGGEST.with(|s| match s.borrow().as_ref() {
        None => serde_json::json!({"ok":true,"open":false,"items":[],"note":"suggestions off"}),
        Some(s) => {
            let items: Vec<String> = s
                .items
                .iter()
                .map(|i| match i {
                    crate::history::Suggestion::Page { url, .. } => url.clone(),
                    crate::history::Suggestion::Search { words } => format!("search: {words}"),
                })
                .collect();
            serde_json::json!({"ok":true,"open": s.pop.is_visible(),"items": items,
                "selected": s.list.selected_row().map(|r| r.index()).unwrap_or(-1),"rows": s.list.observe_children().n_items()})
        }
    })
}

/// Tests only: open the history window (as Ctrl+H does) and report its rows.
pub fn test_history_window(a: &App, action: Option<&str>) -> serde_json::Value {
    if !crate::history::enabled() {
        return serde_json::json!({"ok":false,"error":"history is off"});
    }
    history_window(a);
    let Some((w, list, _)) = HISTORY_WIN.with(|h| h.borrow().clone()) else { return serde_json::json!({"ok":false}) };
    if action == Some("close") {
        w.close();
        return serde_json::json!({"ok":true,"did":"closed"});
    }
    serde_json::json!({"ok":true,"open": w.is_visible(),"rows": list.observe_children().n_items()})
}

// ------------------------------------------------------------------ the profile button

/// The profile button's menu (LITE_PROFILE_BUTTON): a person's window only.
#[derive(Clone)]
struct Profiles {
    button: gtk4::MenuButton,
    pop: gtk4::Popover,
    list: gtk4::Box,
    entry: gtk4::Entry,
    say: gtk4::Label,
}

thread_local! {
    static PROFILES: std::cell::RefCell<Option<Profiles>> = const { std::cell::RefCell::new(None) };
}

thread_local! {
    static ONEPASS_BTN: std::cell::RefCell<Option<(gtk4::MenuButton, gtk4::Popover)>> = const { std::cell::RefCell::new(None) };
    /// Bumped each time the 1Password popover is populated so stale fill callbacks cannot close a reopened menu.
    static ONEPASS_POP_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(crate) fn open_onepass_popover() {
    ONEPASS_BTN.with(|o| {
        if let Some((_, pop)) = o.borrow().as_ref() {
            pop.popup();
        }
    });
}

fn active_target_view(a: &App) -> Option<webkit6::WebView> {
    if let Some((_, wv, _)) = SPLIT_VIEW.with(|s| s.borrow().clone()) {
        if wv.has_focus() || gtk4::prelude::GtkWindowExt::focus(&a.win).map(|f| f == *wv.upcast_ref::<gtk4::Widget>() || f.is_ancestor(&wv)).unwrap_or(false) {
            return Some(wv);
        }
    }
    a.current_view()
}

fn populate_onepass_popover(a: &Rc<App>, pop: &gtk4::Popover, force: bool) {
    populate_onepass_popover_opts(a, pop, force, false);
}

fn populate_onepass_popover_opts(a: &Rc<App>, pop: &gtk4::Popover, force: bool, include_all_vaults: bool) {
    ONEPASS_POP_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    let col = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    col.set_width_request(340);
    for set in [gtk4::Widget::set_margin_top, gtk4::Widget::set_margin_bottom, gtk4::Widget::set_margin_start, gtk4::Widget::set_margin_end] {
        set(col.upcast_ref(), 8);
    }

    let hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let head = gtk4::Label::new(Some("1Password"));
    head.set_xalign(0.0);
    head.set_hexpand(true);
    head.add_css_class("heading");
    let refresh = gtk4::Button::with_label("↻");
    refresh.add_css_class("flat");
    refresh.set_tooltip_text(Some("Refresh logins and vaults from 1Password"));
    hdr.append(&head);
    hdr.append(&refresh);
    col.append(&hdr);

    let local_note = gtk4::Label::new(Some("Zero passwords saved locally or shown to AI."));
    local_note.set_xalign(0.0);
    local_note.add_css_class("menu-sub");
    col.append(&local_note);

    let me_ref = a.me.clone();
    let pw_ref = pop.downgrade();
    refresh.connect_clicked(move |_| {
        crate::onepass::invalidate_meta_cache();
        if let (Some(a), Some(pop)) = (me_ref.upgrade(), pw_ref.upgrade()) {
            populate_onepass_popover_opts(&a, &pop, true, true);
        }
    });

    let target_wv = active_target_view(a);
    let target_uri = target_wv.as_ref().and_then(|w| w.uri()).map(|s| s.to_string()).unwrap_or_default();
    let host = crate::onepass::host_of(&target_uri);

    let search = gtk4::SearchEntry::new();
    search.set_placeholder_text(Some("Filter logins…"));
    col.append(&search);

    let status = gtk4::Label::new(Some("Loading from 1Password…"));
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.set_max_width_chars(38);
    status.add_css_class("dim-label");
    col.append(&status);

    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    let scroll = gtk4::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(220)
        .build();
    col.append(&scroll);

    col.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    let cur_saved = crate::onepass::load_config().agent_vault;
    let vh = gtk4::Label::new(Some(&format!(
        "Agent vault (active: {})",
        cur_saved.as_deref().unwrap_or("Off")
    )));
    vh.set_xalign(0.0);
    vh.add_css_class("menu-section");
    col.append(&vh);
    if matches!(cur_saved.as_deref().map(|s| s.to_ascii_lowercase()).as_deref(), Some("personal" | "private")) {
        let warn = gtk4::Label::new(Some("Warning: Personal vault selected for AI agents — use a separate Agents vault or turn Off."));
        warn.set_xalign(0.0);
        warn.set_wrap(true);
        warn.set_max_width_chars(38);
        warn.add_css_class("menu-sub");
        col.append(&warn);
    }
    let vnote = gtk4::Label::new(Some("Agents can autofill logins only from the vault you pick here — they never see passwords."));
    vnote.set_xalign(0.0);
    vnote.set_wrap(true);
    vnote.set_max_width_chars(38);
    vnote.add_css_class("dim-label");
    col.append(&vnote);
    let vault_box = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    col.append(&vault_box);

    if !include_all_vaults {
        let all_v_btn = gtk4::Button::with_label("Load all vaults…");
        all_v_btn.add_css_class("flat");
        all_v_btn.add_css_class("menu-item");
        if let Some(l) = all_v_btn.child().and_then(|c| c.downcast::<gtk4::Label>().ok()) {
            l.set_xalign(0.0);
        }
        let me_v = a.me.clone();
        let pw_v = pop.downgrade();
        all_v_btn.connect_clicked(move |_| {
            if let (Some(a), Some(pop)) = (me_v.upgrade(), pw_v.upgrade()) {
                populate_onepass_popover_opts(&a, &pop, true, true);
            }
        });
        col.append(&all_v_btn);
    }

    pop.set_child(Some(&col));

    let fill_list = Rc::new({
        let list_w = list.downgrade();
        let st_w = status.downgrade();
        let pop_w = pop.downgrade();
        let wv_w = target_wv.as_ref().map(|w| w.downgrade());
        let host_c = host.clone();
        move |all_items: &[crate::onepass::LoginItem], query: &str| {
            let (Some(list), Some(status)) = (list_w.upgrade(), st_w.upgrade()) else { return };
            while let Some(c) = list.first_child() {
                list.remove(&c);
            }
            let q = query.trim().to_ascii_lowercase();
            let shown: Vec<crate::onepass::LoginItem> = if !q.is_empty() {
                all_items
                    .iter()
                    .filter(|i| {
                        i.title.to_ascii_lowercase().contains(&q)
                            || i.vault.to_ascii_lowercase().contains(&q)
                            || i.urls.iter().any(|u| u.to_ascii_lowercase().contains(&q))
                    })
                    .take(20)
                    .cloned()
                    .collect()
            } else if let Some(h) = host_c.as_deref() {
                crate::onepass::filter_logins_for_host(all_items, h)
            } else {
                vec![]
            };
            if shown.is_empty() {
                status.set_visible(true);
                status.set_text(&if !q.is_empty() {
                    format!("No logins match “{query}”.")
                } else if let Some(h) = host_c.as_deref() {
                    format!("No 1Password logins found for {h}. Type above to search all.")
                } else {
                    "Open a website or type above to search logins.".into()
                });
                return;
            }
            status.set_visible(false);
            for it in shown {
                let row_label = if !it.subtitle.is_empty() {
                    format!("{} · {}  ({})", it.title, it.subtitle, it.vault)
                } else {
                    format!("{}  ({})", it.title, it.vault)
                };
                let b = gtk4::Button::with_label(&row_label);
                b.add_css_class("flat");
                b.add_css_class("menu-item");
                if let Some(l) = b.child().and_then(|c| c.downcast::<gtk4::Label>().ok()) {
                    l.set_xalign(0.0);
                }
                let id = it.id.clone();
                let vname = it.vault.clone();
                let pop_w2 = pop_w.clone();
                let wv_w2 = wv_w.clone();
                let st_w2 = st_w.clone();
                b.connect_clicked(move |_| {
                    // Bound to the page shown at the click: if the tab has moved on by the
                    // time 1Password answers, nothing is filled.
                    let target = wv_w2.as_ref().and_then(|w| w.upgrade()).and_then(|wv| crate::onepass::bind_fill(&wv));
                    let (tx2, rx2) = std::sync::mpsc::channel::<Result<crate::onepass::Credentials, String>>();
                    let id_bg = id.clone();
                    let v_bg = vname.clone();
                    std::thread::spawn(move || {
                        let _ = tx2.send(crate::onepass::get_credentials(&id_bg, Some(&v_bg)));
                    });
                    let pop_gen = ONEPASS_POP_GEN.with(|g| g.get());
                    let pop_w3 = pop_w2.clone();
                    let wv_w3 = wv_w2.clone();
                    let st_w3 = st_w2.clone();
                    glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
                        let Ok(res) = rx2.try_recv() else { return glib::ControlFlow::Continue };
                        if ONEPASS_POP_GEN.with(|g| g.get()) != pop_gen {
                            return glib::ControlFlow::Break;
                        }
                        match res {
                            Ok(creds) => {
                                let wv = wv_w3.as_ref().and_then(|w| w.upgrade());
                                match (wv, target.as_ref()) {
                                    (Some(wv), Some(t)) if t.still_current(&wv) => {
                                        let js = crate::onepass::build_fill_js(&creds, t);
                                        drop(creds);
                                        let pop_w4 = pop_w3.clone();
                                        let st_w4 = st_w3.clone();
                                        wv.evaluate_javascript(&js, Some(crate::tabs::WORLD), None, None::<&gtk4::gio::Cancellable>, move |res| {
                                            if ONEPASS_POP_GEN.with(|g| g.get()) != pop_gen {
                                                return;
                                            }
                                            match res {
                                                Ok(val) => {
                                                    let p: serde_json::Value = serde_json::from_str(&val.to_str()).unwrap_or(serde_json::json!({}));
                                                    let any = p["filled_user"] == true || p["filled_pass"] == true || p["filled_otp"] == true;
                                                    if p["filled_user"] == true && p["has_pw_field"] == true && p["filled_pass"] == false && p["has_pass"] == false {
                                                        if let Some(st) = st_w4.upgrade() {
                                                            st.set_visible(true);
                                                            st.set_text("Filled username — this 1Password item has no saved password.");
                                                        }
                                                    } else if any {
                                                        if let Some(p) = pop_w4.upgrade() { p.popdown(); }
                                                    } else if p["stale"] == true {
                                                        if let Some(st) = st_w4.upgrade() {
                                                            st.set_visible(true);
                                                            st.set_text(crate::onepass::STALE_FILL);
                                                        }
                                                    } else if p["active_is_pw"] == true && p["has_pass"] == false {
                                                        if let Some(st) = st_w4.upgrade() {
                                                            st.set_visible(true);
                                                            st.set_text("This 1Password item has no saved password (e.g. Sign in with Google / Passkey).");
                                                        }
                                                    } else if p["has_user"] == false && p["has_pass"] == false {
                                                        if let Some(st) = st_w4.upgrade() {
                                                            st.set_visible(true);
                                                            st.set_text("This 1Password item has no saved username or password.");
                                                        }
                                                    } else if let Some(st) = st_w4.upgrade() {
                                                        st.set_visible(true);
                                                        st.set_text("No visible login field found.");
                                                    }
                                                }
                                                Err(e) => {
                                                    if let Some(st) = st_w4.upgrade() {
                                                        st.set_visible(true);
                                                        st.set_text(&format!("Autofill failed: {e}"));
                                                    }
                                                }
                                            }
                                        });
                                    }
                                    _ => {
                                        drop(creds);
                                        if let Some(st) = st_w3.upgrade() {
                                            st.set_visible(true);
                                            st.set_text(crate::onepass::STALE_FILL);
                                        }
                                    }
                                }
                            }
                            Err(e) => {
                                if let Some(st) = st_w3.upgrade() {
                                    st.set_visible(true);
                                    st.set_text(&e);
                                }
                            }
                        }
                        glib::ControlFlow::Break
                    });
                });
                list.append(&b);
            }
        }
    });

    let render_vaults = {
        let vb_w = vault_box.downgrade();
        let pop_w = pop.downgrade();
        let me2 = a.me.clone();
        move |vaults: &[crate::onepass::Vault]| {
            let Some(vb) = vb_w.upgrade() else { return };
            while let Some(c) = vb.first_child() {
                vb.remove(&c);
            }
            let cur_agent = crate::onepass::load_config().agent_vault;
            let add_vault_btn = |label_txt: &str, val: Option<String>, selected: bool| {
                let tick = if selected { "● " } else { "○ " };
                let btn = gtk4::Button::with_label(&format!("{tick}{label_txt}"));
                btn.add_css_class("flat");
                btn.add_css_class("menu-item");
                if let Some(l) = btn.child().and_then(|c| c.downcast::<gtk4::Label>().ok()) {
                    l.set_xalign(0.0);
                }
                let pw2 = pop_w.clone();
                let me3 = me2.clone();
                btn.connect_clicked(move |_| {
                    let _ = crate::onepass::save_agent_vault(val.as_deref());
                    if let Some(a) = me3.upgrade() {
                        a.note(format!("1Password agent vault set to {}", val.as_deref().unwrap_or("off")));
                    }
                    if let Some(p) = pw2.upgrade() { p.popdown(); }
                });
                vb.append(&btn);
            };
            add_vault_btn("Off (agents blocked)", None, cur_agent.is_none());
            for v in vaults {
                let sel = cur_agent.as_deref() == Some(v.name.as_str());
                add_vault_btn(&v.name, Some(v.name.clone()), sel);
            }
        }
    };

    let cached_items: Rc<std::cell::RefCell<Vec<crate::onepass::LoginItem>>> = Rc::new(std::cell::RefCell::new(vec![]));
    {
        let ci = cached_items.clone();
        let fl = fill_list.clone();
        search.connect_search_changed(move |se| {
            let items = ci.borrow();
            if !items.is_empty() {
                fl(&items, &se.text());
            }
        });
    }

    // Fast path: warm 15-minute metadata cache renders instantaneously.
    if !force && !include_all_vaults {
        if let Some((logins, vaults)) = crate::onepass::cached_meta() {
            *cached_items.borrow_mut() = logins;
            fill_list(&cached_items.borrow(), &search.text());
            render_vaults(&vaults);
            return;
        }
    }

    // Single-call path: derive vaults from login items unless user explicitly asks for all vaults.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(crate::onepass::fetch_meta(force, include_all_vaults));
    });

    let st_w = status.downgrade();
    let search_w = search.downgrade();
    glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
        let Ok((logins_res, vaults_res)) = rx.try_recv() else {
            return glib::ControlFlow::Continue;
        };
        match logins_res {
            Ok(items) => {
                *cached_items.borrow_mut() = items;
                let q = search_w.upgrade().map(|s| s.text().to_string()).unwrap_or_default();
                fill_list(&cached_items.borrow(), &q);
            }
            Err(e) => {
                if let Some(st) = st_w.upgrade() {
                    st.set_visible(true);
                    st.set_text(&e);
                }
            }
        }
        if let Ok(vaults) = vaults_res {
            render_vaults(&vaults);
        } else {
            render_vaults(&[]);
        }
        glib::ControlFlow::Break
    });
}

fn onepass_button(app: &Rc<App>) {
    let Some(bar) = app.addr.parent().and_then(|p| p.downcast::<gtk4::Box>().ok()) else { return };
    let pop = gtk4::Popover::new();
    pop.add_css_class("profiles");
    let button = gtk4::MenuButton::builder()
        .icon_name("dialog-password-symbolic")
        .tooltip_text("1Password autofill (Ctrl+Shift+P)")
        .popover(&pop)
        .build();
    button.add_css_class("flat");
    button.update_property(&[gtk4::accessible::Property::Label("1Password autofill")]);
    bar.append(&button);
    ONEPASS_BTN.with(|o| *o.borrow_mut() = Some((button.clone(), pop.clone())));

    let me = app.me.clone();
    let pw = pop.downgrade();
    pop.connect_show(move |_| {
        if let (Some(a), Some(pop)) = (me.upgrade(), pw.upgrade()) {
            populate_onepass_popover(&a, &pop, false);
        }
    });
}

/// At the right of the toolbar: whose window this is, the sites agents are signed in to (each
/// with Remove), and "Add a site...". What it does is in signed.rs, as for `litectl signin`.
fn profile_button(app: &Rc<App>) {
    let Some(bar) = app.addr.parent().and_then(|p| p.downcast::<gtk4::Box>().ok()) else { return };
    let label = |text: &str, class: Option<&str>| {
        let l = gtk4::Label::new(Some(text));
        l.set_xalign(0.0);
        l.set_wrap(true);
        l.set_max_width_chars(32);
        if let Some(c) = class { l.add_css_class(c) }
        l
    };
    let col = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    col.set_width_request(300);
    for set in [gtk4::Widget::set_margin_top, gtk4::Widget::set_margin_bottom, gtk4::Widget::set_margin_start, gtk4::Widget::set_margin_end] {
        set(col.upcast_ref(), 8);
    }
    let mine = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    mine.append(&gtk4::Image::from_icon_name("object-select-symbolic"));
    mine.append(&label("Mine", None));
    col.append(&mine);
    col.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    col.append(&label("Agents' sign-ins", Some("heading")));
    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    col.append(&gtk4::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk4::PolicyType::Never).propagate_natural_width(true).propagate_natural_height(true).max_content_height(300).build());
    let add = gtk4::Button::with_label("Add a site...");
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let entry = gtk4::Entry::builder().hexpand(true).placeholder_text("example.org").build();
    entry.update_property(&[gtk4::accessible::Property::Label("Site to sign agents in to")]);
    let go = gtk4::Button::with_label("Sign in");
    row.append(&entry);
    row.append(&go);
    row.set_visible(false);
    col.append(&add);
    col.append(&row);
    let say = label("", None);
    say.set_visible(false);
    col.append(&say);
    col.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    col.append(&label("Agents never see passwords. Accounts keep a 30-day timer — auto-renew, extend (+3d), or delete here.", Some("dim-label")));
    let pop = gtk4::Popover::new();
    pop.add_css_class("profiles");
    pop.set_halign(gtk4::Align::End);
    pop.set_child(Some(&col));
    let button = gtk4::MenuButton::builder().icon_name("avatar-default-symbolic").tooltip_text("Profiles and agents' sign-ins").popover(&pop).build();
    button.update_property(&[gtk4::accessible::Property::Label("Profiles and agents' sign-ins")]);
    bar.append(&button);
    PROFILES.with(|p| *p.borrow_mut() = Some(Profiles { button, pop: pop.clone(), list, entry: entry.clone(), say }));

    let me = app.me.clone();
    let (a2, r2) = (add.downgrade(), row.downgrade());
    pop.connect_show(move |_| {
        let (Some(a), Some(add), Some(row)) = (me.upgrade(), a2.upgrade(), r2.upgrade()) else { return };
        add.set_visible(true);
        row.set_visible(false);
        profile_say("");
        profile_list(&a);
    });
    let (e2, r2) = (entry.downgrade(), row.downgrade());
    add.connect_clicked(move |b| {
        let (Some(e), Some(row)) = (e2.upgrade(), r2.upgrade()) else { return };
        e.set_text("");
        row.set_visible(true);
        e.grab_focus();
        b.set_visible(false);
        profile_say("");
    });
    let me = app.me.clone();
    entry.connect_activate(move |_| { if let Some(a) = me.upgrade() { profile_add(&a) } });
    let me = app.me.clone();
    go.connect_clicked(move |_| { if let Some(a) = me.upgrade() { profile_add(&a) } });
}

fn profiles() -> Option<Profiles> {
    PROFILES.with(|p| p.borrow().clone())
}

/// A sentence under the list; "" takes it away.
fn profile_say(text: &str) {
    let Some(p) = profiles() else { return };
    let mut c = text.chars();
    let text: String = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
    p.say.set_visible(!text.is_empty());
    p.say.set_text(&if text.is_empty() || text.ends_with('.') { text } else { text + "." });
}

fn profile_add(a: &App) {
    let Some(p) = profiles() else { return };
    let v = a.signin_open(&p.entry.text());
    match v["error"].as_str() {
        Some(e) => profile_say(e),
        None => p.pop.popdown(),
    }
}

fn profile_list(a: &App) {
    let Some(p) = profiles() else { return };
    while let Some(w) = p.list.first_child() {
        p.list.remove(&w);
    }
    let leases = match crate::signed::list_leases() {
        Ok(l) => l,
        Err(e) => {
            // Unreadable lease file: say so instead of showing an empty list as if none existed.
            let l = gtk4::Label::new(Some(&format!("Sign-ins could not be listed: {e}")));
            l.set_xalign(0.0);
            l.set_wrap(true);
            l.add_css_class("dim-label");
            p.list.append(&l);
            return;
        }
    };
    let now = crate::signed::now_secs();
    if leases.is_empty() {
        let l = gtk4::Label::new(Some("None yet"));
        l.set_xalign(0.0);
        l.add_css_class("dim-label");
        p.list.append(&l);
    }
    for lease in leases {
        let site = lease.site.clone();
        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        card.set_margin_bottom(4);

        let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let l = gtk4::Label::new(Some(&site));
        l.set_xalign(0.0);
        l.set_hexpand(true);
        l.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        l.set_tooltip_text(Some(&site));
        top.append(&l);
        if lease.provider {
            let tag = gtk4::Label::new(Some("OAuth"));
            tag.add_css_class("dim-label");
            top.append(&tag);
        }
        let timer = gtk4::Label::new(Some(&crate::signed::remaining_label(lease.expires_at, now)));
        timer.add_css_class("dim-label");
        top.append(&timer);

        let ctrls = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let auto = gtk4::CheckButton::with_label("Auto-renew");
        auto.set_active(lease.auto_renew);
        auto.set_hexpand(true);
        let site_auto = site.clone();
        let me_auto = a.me.clone();
        auto.connect_toggled(move |cb| {
            let on = cb.is_active();
            match crate::signed::set_auto_renew(&site_auto, on) {
                Ok(_) => {
                    if let Some(a) = me_auto.upgrade() {
                        a.note(format!("signed-in store: auto-renew {} for {site_auto}", if on { "on" } else { "off" }));
                    }
                }
                Err(e) => profile_say(&format!("Auto-renew was not changed: {e}")),
            }
        });

        let ext = gtk4::Button::with_label("+3d");
        ext.set_tooltip_text(Some("Extend sign-in lease by 3 days"));
        let site_ext = site.clone();
        let me_ext = a.me.clone();
        ext.connect_clicked(move |_| {
            match crate::signed::extend_lease(&site_ext, crate::signed::EXTEND_LEASE_SECS / 86_400) {
                Ok(updated) => {
                    if let Some(a) = me_ext.upgrade() {
                        profile_list(&a);
                        profile_say(&format!("Extended {} ({})", updated.site, crate::signed::remaining_label(updated.expires_at, crate::signed::now_secs())));
                    }
                }
                Err(e) => profile_say(&format!("Not extended: {e}")),
            }
        });

        let del = gtk4::Button::with_label("Delete");
        del.update_property(&[gtk4::accessible::Property::Label(&format!("Delete {site}: sign agents out"))]);
        let me = a.me.clone();
        let site_del = site.clone();
        // Asked once more on the button itself, like "Clear all" in the history window.
        del.connect_clicked(move |b| {
            let Some(a) = me.upgrade() else { return };
            if b.label().as_deref() == Some("Delete") {
                b.set_label("Delete?");
                let bw = b.downgrade();
                glib::timeout_add_local_once(std::time::Duration::from_secs(4), crate::control::g0("ui.rs profile", move || {
                    if let Some(b) = bw.upgrade().filter(|b| b.is_sensitive()) {
                        b.set_label("Delete");
                    }
                }));
                return;
            }
            b.set_sensitive(false);
            b.set_label("Deleting...");
            let me = a.me.clone();
            a.signin_remove(&site_del, move |v| {
                if let Some(a) = me.upgrade() {
                    profile_list(&a);
                    profile_say(v["error"].as_str().or(v["did"].as_str()).unwrap_or(""));
                }
            });
        });

        ctrls.append(&auto);
        ctrls.append(&ext);
        ctrls.append(&del);
        card.append(&top);
        card.append(&ctrls);
        p.list.append(&card);
    }
}

/// Tests only: the button, its menu and the strip, as they stand.
pub fn test_profile(a: &App) -> serde_json::Value {
    let title = a.win.title().map(|t| t.to_string());
    let Some(p) = profiles() else { return serde_json::json!({"ok":true,"button":false,"title":title}) };
    let mut rows = vec![];
    let mut c = p.list.first_child();
    while let Some(w) = c {
        c = w.next_sibling();
        let lbl = w.first_child().and_then(|fc| {
            fc.clone()
                .downcast::<gtk4::Label>()
                .ok()
                .or_else(|| fc.first_child().and_then(|n| n.downcast::<gtk4::Label>().ok()))
        });
        if let Some(l) = lbl {
            rows.push(l.text().to_string());
        }
    }
    let leases: Vec<serde_json::Value> = crate::signed::list_leases()
        .unwrap_or_default()
        .into_iter()
        .map(|x| serde_json::json!({
            "site": x.site,
            "provider": x.provider,
            "auto_renew": x.auto_renew,
            "expires_at": x.expires_at,
        }))
        .collect();
    serde_json::json!({"ok":true,"button":p.button.is_visible(),"open":p.pop.is_visible(),"rows":rows,"leases":leases,"say":p.say.text().to_string(),"typing":p.entry.is_mapped(),"title":title})
}

/// Tests only: click the toolbar's Back or Forward button.
/// Tests only (prod9 H1/H2): the address bar's state.
pub fn test_addr(a: &App) -> serde_json::Value {
    let sel = a.addr.selection_bounds();
    serde_json::json!({"ok":true,"text":a.addr.text().to_string(),"focused":bar_focused(a),
        "selected":sel.map(|(s, e)| (s, e)),"len":a.addr.text().chars().count(),
        "placeholder":a.addr.placeholder_text().map(|p| p.to_string()),
        // prod9 (H5): the loading line's fraction (0 = hidden) and whether the polish is on.
        "progress":a.addr.progress_fraction(),"polish":polish_on(),"classes":a.addr.css_classes().iter().map(|c| c.to_string()).collect::<Vec<_>>()})
}

/// Tests only (prod9 H2): one click on the address bar, as GTK does it without lite's
/// handler (focus, which selects all; then the release places the caret, which drops the
/// selection), followed by lite's own release handling when LITE_ADDR_CLICK_ALL is on.
pub fn test_addr_click(a: &App, blur: bool) -> serde_json::Value {
    if blur {
        if let Some(v) = a.current_view() {
            v.grab_focus();
        }
    }
    let was = bar_focused(a);
    a.addr.grab_focus();
    a.addr.set_position(-1);
    if !was {
        a.addr.select_region(0, -1);
    }
    test_addr(a)
}

pub fn test_click(a: &App, which: &str) -> serde_json::Value {
    match which {
        "back" => a.back.emit_clicked(),
        "forward" => a.fwd.emit_clicked(),
        _ => return serde_json::json!({"ok":false,"error":"ui-click back|forward"}),
    }
    serde_json::json!({"ok":true,"back_sensitive": a.back.is_sensitive(),"forward_sensitive": a.fwd.is_sensitive()})
}

#[cfg(test)]
mod prod6_addr {
    use super::{bad_address, search_words, to_url};
    #[test]
    fn addresses() {
        assert!(bad_address("htp:/broken").is_some());
        assert!(bad_address("javascript:alert(1)").is_some());
        assert!(bad_address("http:/x").is_some());
        assert!(bad_address("https://example.com").is_none());
        assert!(bad_address("example.com").is_none());
        assert!(bad_address("localhost:8080").is_none());
        assert!(bad_address("127.0.0.1:18861/a").is_none());
        assert!(bad_address("weather leeds").is_none());
        assert!(bad_address("about:blank").is_none());
    }

    #[test]
    fn local_file_urls() {
        assert_eq!(to_url("/tmp/video.mp4"), "file:///tmp/video.mp4");
        assert_eq!(to_url("/tmp/my video #1.mp4"), "file:///tmp/my%20video%20%231.mp4");
        assert_eq!(to_url("\"/tmp/my video.mp4\""), "file:///tmp/my%20video.mp4");
        assert_eq!(to_url("'/tmp/clip.mp4'"), "file:///tmp/clip.mp4");
        if std::env::var_os("HOME").is_some() {
            let h = to_url("~/notes/demo.html");
            assert!(h.starts_with("file:///"), "expected file:/// URI, got {h}");
            assert!(h.ends_with("/notes/demo.html"), "expected /notes/demo.html suffix, got {h}");
        }
        assert_eq!(to_url("file://home/user/demo.mp4"), "file:///home/user/demo.mp4");
        assert_eq!(to_url("file://tmp/a b.html"), "file:///tmp/a%20b.html");
        assert_eq!(to_url("file:///tmp/a.html#sec"), "file:///tmp/a.html#sec");
        assert_eq!(to_url("file:///tmp/my clip.mp4"), "file:///tmp/my%20clip.mp4");

        // Existing web and search behaviour stays unchanged.
        assert_eq!(to_url("example.com"), "https://example.com");
        assert_eq!(to_url("localhost:8080"), "http://localhost:8080");
        assert_eq!(to_url("127.0.0.1:8000/a"), "http://127.0.0.1:8000/a");
        assert!(to_url("weather leeds").starts_with("https://duckduckgo.com/html/?q="));
        assert_eq!(to_url("about:blank"), "about:blank");
        assert!(bad_address("/tmp/file:1.mp4").is_none());
        assert!(bad_address("~/file.mp4").is_none());
        assert!(search_words("/tmp/my video.mp4").is_none());
    }

    #[test]
    fn incognito_runtime_dir_is_private_and_safe() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let d = crate::ui::make_incognito_runtime_dir().expect("create incognito dir");
        let meta = std::fs::symlink_metadata(&d).expect("stat incognito dir");
        assert!(meta.is_dir());
        assert!(!meta.file_type().is_symlink());
        assert_eq!(meta.uid(), unsafe { libc::getuid() });
        assert_eq!(meta.permissions().mode() & 0o777, 0o700);
        let _ = std::fs::remove_dir_all(&d);
    }
}

// ------------------------------------------------------------------ wheel (prod9, H3)

/// prod9 (owner H3, LITE_WHEEL; `off` = WebKit's own wheel handling, as before): a mouse
/// wheel notch scrolls LITE_WHEEL_STEP (default 120) CSS pixels at once, with no smooth-
/// scroll animation. The owner found the wheel "snail like" on a plain news page.
/// Only real wheel notches (GDK_SCROLL_UNIT_WHEEL) are taken; touchpad scrolling
/// (surface units, kinetic) and Ctrl+wheel (zoom) go to WebKit unchanged. litectl's
/// scroll commands do not pass through here.
/// The page still sees a `wheel` event first (a map or carousel that handles the wheel
/// itself and calls preventDefault is left alone); otherwise the nearest scrollable box
/// under the pointer scrolls, else the page. With page scripts off ("No scripts") lite's
/// script cannot run, so the notch goes to WebKit as before.
pub fn wheel_setup(v: &webkit6::WebView) {
    
    let pos = Rc::new(std::cell::Cell::new((0.0f64, 0.0f64)));
    let motion = gtk4::EventControllerMotion::new();
    let p = pos.clone();
    motion.connect_motion(move |_, x, y| p.set((x, y)));
    v.add_controller(motion);
    let sc = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
    sc.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let vw = v.downgrade();
    sc.connect_scroll(move |c, dx, dy| {
        let Some(v) = vw.upgrade() else { return glib::Propagation::Proceed };
        if c.unit() != gdk::ScrollUnit::Wheel || c.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) {
            return glib::Propagation::Proceed;
        }
        if !webkit6::prelude::WebViewExt::settings(&v).map(|s| s.enables_javascript()).unwrap_or(false) {
            return glib::Propagation::Proceed;
        }
        let (x, y) = pos.get();
        wheel_scroll(&v, x, y, dx, dy);
        glib::Propagation::Stop
    });
    v.add_controller(sc);
}

/// Scroll the page in view `v` for a wheel of (dx, dy) notches at widget point (x, y).
/// Also used by the test hook `ui-wheel`.
pub fn wheel_scroll(v: &webkit6::WebView, x: f64, y: f64, dx: f64, dy: f64) {
    let step = crate::tabs::env_u64("LITE_WHEEL_STEP", 120) as f64;
    let z = v.zoom_level().max(0.1);
    let js = format!(
        r#"(function(x,y,dx,dy){{
  let el=document.elementFromPoint(x,y)||document.scrollingElement||document.documentElement;
  const ev=new WheelEvent('wheel',{{deltaX:dx,deltaY:dy,deltaMode:0,clientX:x,clientY:y,bubbles:true,cancelable:true,composed:true}});
  el.dispatchEvent(ev); if(ev.defaultPrevented) return 'page';
  for(let e=el;e&&e!==document.documentElement;e=e.parentElement){{
    const cs=getComputedStyle(e), sy=/(auto|scroll|overlay)/.test(cs.overflowY), sx=/(auto|scroll|overlay)/.test(cs.overflowX);
    if((sy&&dy&&e.scrollHeight>e.clientHeight+1)||(sx&&dx&&e.scrollWidth>e.clientWidth+1)){{
      const t=e.scrollTop,l=e.scrollLeft; e.scrollBy({{top:dy,left:dx,behavior:'instant'}});
      if(e.scrollTop!==t||e.scrollLeft!==l) return 'box';
    }}
  }}
  (document.scrollingElement||document.documentElement).scrollBy({{top:dy,left:dx,behavior:'instant'}}); return 'page-scroll';
}})({},{},{},{})"#,
        x / z, y / z, dx * step, dy * step
    );
    v.evaluate_javascript(&js, Some(crate::tabs::WORLD), None, None::<&gtk4::gio::Cancellable>, |_| {});
}

/// prod9 (H5, test hook `ui-shot PATH`): render the window as GTK draws it into a PNG.
/// Only a canonical non-symlink path under the run's own LITE_RUNTIME_DIR or /tmp is accepted.
pub fn test_shot(a: &crate::tabs::App, path: &str) -> serde_json::Value {
    let rt = std::env::var("LITE_RUNTIME_DIR").unwrap_or_default();
    let p = std::path::Path::new(path);
    let is_link = std::fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false);
    let resolved = p.parent().and_then(|d| std::fs::canonicalize(d).ok()).zip(p.file_name())
        .map(|(d, f)| d.join(f));
    let in_allowed = |cand: &std::path::Path| {
        let under_tmp = cand.starts_with("/tmp");
        let under_rt = !rt.is_empty() && std::fs::canonicalize(&rt).map(|r| cand.starts_with(r)).unwrap_or(false);
        under_tmp || under_rt
    };
    let ok_path = p.is_absolute()
        && path.to_ascii_lowercase().ends_with(".png")
        && !path.contains("..")
        && !is_link
        && resolved.as_deref().map(in_allowed).unwrap_or(false);
    if !ok_path {
        return serde_json::json!({"ok": false, "error": "path must be a non-symlink .png under LITE_RUNTIME_DIR or /tmp"});
    }
    let win = a.addr.root().and_downcast::<gtk4::Window>();
    let Some(win) = win else { return serde_json::json!({"ok": false, "error": "no window"}) };
    let (w, h) = (win.width() as f32, win.height() as f32);
    let paint = gtk4::WidgetPaintable::new(Some(&win));
    let snap = gtk4::Snapshot::new();
    gdk::prelude::PaintableExt::snapshot(&paint, &snap, w as f64, h as f64);
    let Some(node) = snap.to_node() else { return serde_json::json!({"ok": false, "error": "nothing drawn"}) };
    let Some(r) = gtk4::prelude::NativeExt::renderer(&win) else { return serde_json::json!({"ok": false, "error": "no renderer"}) };
    let tex = r.render_texture(&node, Some(&gtk4::graphene::Rect::new(0.0, 0.0, w, h)));
    match tex.save_to_png(path) {
        Ok(()) => serde_json::json!({"ok": true, "path": path, "w": w, "h": h}),
        Err(e) => serde_json::json!({"ok": false, "error": e.to_string()}),
    }
}
