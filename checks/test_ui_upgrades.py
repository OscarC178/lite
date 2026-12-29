#!/usr/bin/env python3
"""Integration checks for Phase 1 & Phase 2 UI upgrades:
- Recommended & custom Split Workspaces (add / open / delete)
- Global Ctrl+K Command Palette (#27)
- Distraction-free Reader Mode (#25)
- Vertical Sidebar, Compact Auto-Hide & Tab Stacks (#28)

Runs locally against a stand-in HTTP server on an isolated headless display.
Zero external network calls, zero personal paths.
"""
import http.server, json, os, shutil, socket, subprocess as sp, sys, tempfile, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import launch  # noqa: E402

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LITE_BIN = os.environ.get("LITE_BIN", os.path.join(REPO_ROOT, "target/release/lite"))
UNIT = "lite-ui-upgrades-test"

ARTICLE_HTML = """<!doctype html><meta charset="utf-8"><title>Reader Article</title>
<body>
<nav><a href="/">Home</a><a href="/about">About</a></nav>
<article>
  <h1>Quiet Engineering Notes</h1>
  <p>Building a low-memory browser means measuring every megabyte, keeping background tabs asleep or frozen in their own cgroup, and letting people opt into only the interface chrome they actually use.</p>
  <p>Reader Mode strips navigation menus, sidebars, forms, scripts, and tracking widgets so long-form articles stay calm and fast to read in Obsidian, Sepia, or Paper themes.</p>
  <p>Global keyboard launchers like Ctrl+K let you jump across open tabs, split workspaces, bookmarks, and protection toggles without reaching for the mouse.</p>
</article>
<aside>Sidebar promo text to remove in Reader Mode.</aside>
<footer>Copyright footer</footer>
</body>"""

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        b = ARTICLE_HTML.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

passed = 0
failed = 0

def check(name, ok, detail=""):
    global passed, failed
    if ok:
        passed += 1
        print(f"PASS {name}")
    else:
        failed += 1
        print(f"FAIL {name}: {str(detail)[:350]}")

def stop_unit():
    sp.run(["systemctl", "--user", "stop", f"{UNIT}.service"], stderr=sp.DEVNULL)
    for _ in range(25):
        out = sp.run(
            ["systemctl", "--user", "list-units", f"{UNIT}*", "--no-legend", "--state=running,activating"],
            capture_output=True, text=True,
        ).stdout.strip()
        if not out:
            return
        time.sleep(0.2)

def sock_call(sock_path, cmd, *args):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(15)
    s.connect(sock_path)
    s.sendall((json.dumps({"cmd": cmd, "args": list(args)}) + "\n").encode())
    buf = b""
    while b"\n" not in buf:
        c = s.recv(65536)
        if not c:
            break
        buf += c
    s.close()
    return json.loads(buf.decode())

def wait_for_sock(sock_path, timeout=15):
    end = time.time() + timeout
    while time.time() < end:
        if os.path.exists(sock_path):
            try:
                if sock_call(sock_path, "tabs").get("ok"):
                    return True
            except Exception:
                pass
        time.sleep(0.2)
    return False

def main():
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    port = srv.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    article_url = f"http://127.0.0.1:{port}/article"
    article_url_2 = f"http://127.0.0.1:{port}/article-2"

    tmp = tempfile.mkdtemp(prefix="lite-ui-upg-")
    rt, prof, dl = [os.path.join(tmp, d) for d in ("rt", "prof", "dl")]
    for d in (rt, prof, dl):
        os.makedirs(d, exist_ok=True)
    # Seed a bookmark and a past search to prove bookmarks stay out of search & Ctrl+K
    # while matching past searches appear cleanly.
    with open(os.path.join(prof, "bookmarks.json"), "w") as f:
        json.dump({
            "bar": "new_tab",
            "items": [{"title": "HowDoIBookmark", "url": "https://example.org/bm"}],
        }, f)
    now_s = int(time.time())
    with open(os.path.join(prof, "history.json"), "w") as f:
        json.dump({
            "version": 1,
            "pages": [{"url": "https://github.com/example/lite-repo", "title": "Lite Repo History", "first": now_s, "last": now_s, "visits": 4}],
            "searches": [{"words": "how do i screenshot on linux", "first": now_s, "last": now_s, "count": 2}],
        }, f)
    sock = os.path.join(rt, "ctl.sock")

    stop_unit()
    launcher = None
    try:
        launcher = launch.start(UNIT, [
            "--setenv=WAYLAND_DISPLAY=" + os.environ.get("WAYLAND_DISPLAY", ""),
            "--setenv=GDK_BACKEND=" + os.environ.get("GDK_BACKEND", "wayland"),
            "--setenv=XDG_RUNTIME_DIR=" + os.environ.get("XDG_RUNTIME_DIR", ""),
            "--setenv=LITE_RUNTIME_DIR=" + rt,
            "--setenv=LITE_PROFILE=" + prof,
            "--setenv=LITE_DOWNLOAD_DIR=" + dl,
            "--setenv=LITE_CG_UNIT=" + UNIT,
            "--setenv=LITE_HOME=on",
            "--setenv=LITE_OFFLINE_SUGGEST=1",
        ], [LITE_BIN], props=launch.CGROUP_PROPS)
        ok = wait_for_sock(sock)
        check("1: lite started on Home page", ok, sock)
        if not ok:
            return 1

        time.sleep(1.5)
        splits = sock_call(sock, "ui-splits")
        ids = [p["id"] for p in splits.get("presets", [])]
        check(
            "2: Recommended split presets loaded (x-claude, github-claude, hn-perplexity)",
            {"x-claude", "github-claude", "hn-perplexity"}.issubset(set(ids)),
            splits,
        )

        home_path = os.path.join(rt, "home.html")
        home_html = open(home_path).read() if os.path.exists(home_path) else ""
        ui_rs = open(os.path.join(REPO_ROOT, "src", "ui.rs")).read()
        polish_block = ui_rs.split("const POLISH_CSS: &str =")[1].split("pub fn polish_on")[0]
        neon_hits = [h for h in ("#2dd4bf", "#5eead4", "#4ade80", "#0f766e", "#15803d") if h in home_html.lower() or h in polish_block.lower()]
        check(
            "3: Home page removes 'lite' heading, uses Apple White palette (zero neon greens), keeps Split Workspaces",
            "Split Workspaces" in home_html
            and "split-form" in home_html
            and "⌘" not in home_html
            and "<h1>lite</h1>" not in home_html
            and "#f5f5f7" in home_html
            and not neon_hits,
            (neon_hits, "<h1>lite</h1>" in home_html),
        )

        # Verify address bar, star, reader button and bookmarks strip are hidden on Home.
        ch_home = sock_call(sock, "ui-chrome")
        check(
            "3b: Home page hides address bar, star, reader button and bookmarks strip",
            ch_home.get("on_home") is True
            and ch_home.get("addr_visible") is False
            and ch_home.get("star_visible") is False
            and ch_home.get("reader_visible") is False
            and ch_home.get("bmbar_visible") is False,
            ch_home,
        )

        # Verify search dropdown is hidden by default on Home (zero .act buttons visible).
        act_default = sock_call(sock, "query", "#actions.hidden", "--attrs")
        act_rows_default = sock_call(sock, "query", "#actions .act", "--attrs")
        check(
            "3c: Home search dropdown is hidden by default with zero options shown",
            act_default.get("count") == 1 and act_rows_default.get("count", 0) == 0,
            (act_default, act_rows_default),
        )

        # Ctrl+K on Home toggles options inside the central search bar, NOT the GTK address popover,
        # and excludes bookmarks.
        ck_open = sock_call(sock, "ui-palette", "ctrl-k")
        time.sleep(0.35)
        act_ck = sock_call(sock, "query", "#actions .act", "--attrs")
        act_ck_text = " ".join(act_ck.get("found") or []).lower()
        check(
            "3d: Ctrl+K on Home opens central search options (not duplicate GTK popover) and hides bookmarks",
            ck_open.get("open") is False
            and act_ck.get("count", 0) >= 3
            and "howdoibookmark" not in act_ck_text,
            (ck_open, act_ck),
        )
        # Press Ctrl+K again to close Home options.
        sock_call(sock, "ui-palette", "ctrl-k")
        time.sleep(0.3)
        act_ck_closed = sock_call(sock, "query", "#actions.hidden", "--attrs")
        check(
            "3e: Pressing Ctrl+K again on Home closes central search options",
            act_ck_closed.get("count") == 1,
            act_ck_closed,
        )

        # Typing in Home central search bar shows matching past searches and zero bookmarks.
        snap_home = sock_call(sock, "snapshot").get("snap") or ""
        q_ref = None
        for line in snap_home.splitlines():
            if 'textbox' in line and 'Search the web' in line:
                q_ref = line.split('[')[1].split(']')[0]
                break
        if q_ref:
            sock_call(sock, "fill", q_ref, "how do i")
            time.sleep(0.4)
        act_typed = sock_call(sock, "query", "#actions .act", "--attrs")
        act_typed_text = " ".join(act_typed.get("found") or []).lower()
        check(
            "3f: Typing in Home search shows matching past search and zero bookmarks",
            "how do i screenshot on linux" in act_typed_text
            and "howdoibookmark" not in act_typed_text,
            (q_ref, act_typed),
        )
        if q_ref:
            sock_call(sock, "fill", q_ref, "lite-repo")
            time.sleep(0.4)
        act_hist = sock_call(sock, "query", "#actions .act", "--attrs")
        act_hist_text = " ".join(act_hist.get("found") or []).lower()
        check(
            "3g: Typing in Home search shows matching visited page history and zero bookmarks",
            "lite repo history" in act_hist_text
            and "howdoibookmark" not in act_hist_text,
            (q_ref, act_hist),
        )
        if q_ref:
            sock_call(sock, "fill", q_ref, "")
            time.sleep(0.25)

        # Test custom split preset creation, rename & deletion via the REAL Home page UI -> lite-action://.
        r_add = sock_call(sock, "click", "+ Add split")
        time.sleep(0.3)
        name_ref = left_ref = right_ref = None
        for entry in (r_add.get("new") or []):
            if 'Name (e.g.' in entry: name_ref = entry.split('[')[1].split(']')[0]
            elif 'Left URL' in entry: left_ref = entry.split('[')[1].split(']')[0]
            elif 'Right URL' in entry: right_ref = entry.split('[')[1].split(']')[0]
        if name_ref and left_ref and right_ref:
            sock_call(sock, "fill", name_ref, "Docs AI")
            sock_call(sock, "fill", left_ref, "docs.rs")
            sock_call(sock, "fill", right_ref, "claude.ai")
            sock_call(sock, "click", "Save")
            time.sleep(1.0)
        splits_after = sock_call(sock, "ui-splits")
        custom_ids = [p["id"] for p in splits_after.get("presets", [])]
        check(
            "4: Custom split preset added via real Home form (lite-action://split-add)",
            "docs-ai" in custom_ids,
            (r_add, splits_after),
        )
        split_disk = json.load(open(os.path.join(prof, "split.json"))) if os.path.exists(os.path.join(prof, "split.json")) else {}
        check(
            "4b: Custom split preset persisted to split.json",
            any(p.get("id") == "docs-ai" for p in split_disk.get("presets", [])),
            split_disk,
        )

        # Rename starter split preset "X + Claude" via real inline rename button (✎).
        snap0 = sock_call(sock, "snapshot")
        ren_btn_ref = None
        for line in (snap0.get("snap") or "").splitlines():
            if 'button "✎"' in line:
                ren_btn_ref = line.split('[')[1].split(']')[0]
                break
        if ren_btn_ref:
            r_ren = sock_call(sock, "click", ren_btn_ref)
            time.sleep(0.3)
            inp_ref = save_ref = None
            for line in (r_ren.get("new") or []):
                if 'textbox' in line:
                    inp_ref = line.split('[')[1].split(']')[0]
                elif 'button "Save"' in line:
                    save_ref = line.split('[')[1].split(']')[0]
            if inp_ref and save_ref:
                sock_call(sock, "fill", inp_ref, "Social + AI")
                sock_call(sock, "click", save_ref)
                time.sleep(0.8)
        splits_ren = sock_call(sock, "ui-splits")
        x_entry = next((p for p in splits_ren.get("presets", []) if p["id"] == "x-claude"), None)
        check(
            "5: Starter split preset renamed via real Home inline input",
            x_entry is not None and x_entry["name"] == "Social + AI",
            (ren_btn_ref, splits_ren),
        )

        # Delete starter preset "Social + AI" (x-claude) via real Home × button and verify persistence.
        snap1 = sock_call(sock, "snapshot")
        del_btn_ref = None
        for line in (snap1.get("snap") or "").splitlines():
            if 'button "×"' in line:
                del_btn_ref = line.split('[')[1].split(']')[0]
                break
        if del_btn_ref:
            sock_call(sock, "click", del_btn_ref)
            time.sleep(0.8)
        splits_del = sock_call(sock, "ui-splits")
        check(
            "5b: Starter split preset deleted via real Home × button",
            all(p["id"] != "x-claude" for p in splits_del.get("presets", [])),
            (del_btn_ref, splits_del),
        )

        # Test Ctrl+K Command Palette (#27) on a web page (wait — keep check 6/7/8 before article_url? No, check 6-8 already use open_command_palette).
        # Capture Apple White Home screenshot before navigating away if SHOT_PATH is set.
        shot_path = os.environ.get("LITE_HOME_SHOT")
        if shot_path:
            sock_call(sock, "ui-shot", shot_path)
            time.sleep(0.5)
        pal_open = sock_call(sock, "ui-palette", "open")
        check(
            "6: Command Palette opens and populates items",
            pal_open.get("ok") is True and pal_open.get("open") is True and pal_open.get("items", 0) >= 8,
            pal_open,
        )
        pal_filter = sock_call(sock, "ui-palette", "open", "reader")
        check(
            "7: Command Palette filters live for 'reader'",
            pal_filter.get("ok") is True and pal_filter.get("items", 0) >= 1,
            pal_filter,
        )
        pal_close = sock_call(sock, "ui-palette", "close")
        check("8: Command Palette closes cleanly", pal_close.get("open") is False, pal_close)

        # Test Reader Mode (#25) on a real local article page — toolbar chrome must return!
        sock_call(sock, "open", article_url)
        time.sleep(1.5)
        ch_web = sock_call(sock, "ui-chrome")
        check(
            "8b: Navigating to a web page restores address bar, star and reader button",
            ch_web.get("on_home") is False
            and ch_web.get("addr_visible") is True
            and ch_web.get("star_visible") is True
            and ch_web.get("reader_visible") is True,
            ch_web,
        )
        addr_sug = sock_call(sock, "ui-type", "lite-repo")
        time.sleep(0.35)
        addr_items = addr_sug.get("items") or []
        check(
            "8c: Typing in top address bar opens history suggestions popover",
            addr_sug.get("open") is True and "https://github.com/example/lite-repo" in addr_items,
            addr_sug,
        )
        addr_shot = os.environ.get("LITE_ADDR_SHOT")
        if addr_shot:
            sock_call(sock, "ui-shot", addr_shot)
            time.sleep(0.3)
        sock_call(sock, "ui-key", "Escape")
        sock_call(sock, "ui-reader")
        time.sleep(0.8)
        q_on = sock_call(sock, "query", "#lite-reader-overlay", "--attrs")
        check(
            "9: Reader Mode mounts #lite-reader-overlay",
            q_on.get("ok") is True and q_on.get("count") == 1,
            q_on,
        )
        sock_call(sock, "ui-reader")
        time.sleep(0.6)
        q_off = sock_call(sock, "query", "#lite-reader-overlay", "--attrs")
        check(
            "10: Reader Mode toggles cleanly off",
            q_off.get("count", 0) == 0,
            q_off,
        )

        # Test Vertical Sidebar, Compact Auto-Hide & Tab Stacks (#28).
        sock_call(sock, "open", article_url_2)
        time.sleep(1.2)
        lay_v = sock_call(sock, "ui-layout", "vertical")
        check(
            "11: Vertical sidebar activates cleanly",
            lay_v.get("tab_layout") == "vertical" and lay_v.get("sidebar_visible") is True,
            lay_v,
        )
        lay_st = sock_call(sock, "ui-layout", "stacks-on")
        check(
            "12: Tab stacks group same-domain tabs (header rendered)",
            lay_st.get("tab_stacks") is True and lay_st.get("stack_headers", 0) >= 1,
            lay_st,
        )
        lay_c = sock_call(sock, "ui-layout", "compact")
        check(
            "13: Compact auto-hide mode keeps sidebar visible",
            lay_c.get("tab_layout") == "compact" and lay_c.get("sidebar_visible") is True,
            lay_c,
        )
        lay_h = sock_call(sock, "ui-layout", "horizontal")
        check(
            "14: Switching back to horizontal hides sidebar & removes stack headers",
            lay_h.get("tab_layout") == "horizontal"
            and lay_h.get("sidebar_visible") is False
            and lay_h.get("stack_headers", 0) == 0,
            lay_h,
        )

        # Test Split View web process survives sweep past the 8-second window!
        sock_call(sock, "ui-split-ping", article_url)
        time.sleep(2.0)
        # Navigate main tab to trigger sweep_soon().
        sock_call(sock, "go", article_url_2)
        time.sleep(9.0)
        sp_alive = sock_call(sock, "ui-split-ping")
        check(
            "15: Split View web process stays alive & responsive past sweep window",
            sp_alive.get("ok") is True and sp_alive.get("open") is True and sp_alive.get("alive") is True,
            sp_alive,
        )
        sp_closed = sock_call(sock, "ui-split-ping", "close")
        check("16: Split View closes cleanly", sp_closed.get("open") is False, sp_closed)

        # Test new tab opens Lite Home page, and closing all tabs opens Home screen view.
        nt = sock_call(sock, "ui-new-tab")
        time.sleep(1.5)
        nt_q = sock_call(sock, "query", "#q", "--attrs")
        nt_sp = sock_call(sock, "query", ".split-card", "--attrs")
        nt_sc = sock_call(sock, "query", "#sc-trackers", "--attrs")
        check(
            "17: New tab (ui-new-tab) opens Home page with #q, Split Workspaces, and Scorecard",
            nt.get("ok") is True and nt_q.get("count") == 1 and nt_sp.get("count", 0) >= 1 and nt_sc.get("count") == 1,
            (nt, nt_q, nt_sp, nt_sc),
        )

        # Close every open tab down to zero and confirm Home opens automatically.
        all_tabs = sock_call(sock, "tabs").get("tabs", [])
        for t in all_tabs:
            sock_call(sock, "close", str(t["id"]))
        time.sleep(1.5)
        after_tabs = sock_call(sock, "tabs").get("tabs", [])
        last_q = sock_call(sock, "query", "#q", "--attrs")
        check(
            "18: Closing all tabs to final tab automatically opens Home screen view",
            len(after_tabs) == 1
            and "home.html" in (after_tabs[0].get("uri") or after_tabs[0].get("title") or "").lower()
            or (len(after_tabs) == 1 and last_q.get("count") == 1),
            (after_tabs, last_q),
        )
    finally:
        stop_unit()
        launch.reap(launcher)
        shutil.rmtree(tmp, ignore_errors=True)

    print(f"\nSUMMARY: {passed}/{passed + failed} passed")
    return 0 if failed == 0 else 1

if __name__ == "__main__":
    sys.exit(main())
