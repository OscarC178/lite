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
    sock = os.path.join(rt, "ctl.sock")

    stop_unit()
    try:
        cmd = [
            "systemd-run", "--user", "--unit", UNIT, "--quiet",
            "--property=Delegate=yes",
            "--property=MemoryMax=2G",
            "--property=MemorySwapMax=512M",
            "--setenv=WAYLAND_DISPLAY=" + os.environ.get("WAYLAND_DISPLAY", ""),
            "--setenv=GDK_BACKEND=" + os.environ.get("GDK_BACKEND", "wayland"),
            "--setenv=XDG_RUNTIME_DIR=" + os.environ.get("XDG_RUNTIME_DIR", ""),
            "--setenv=LITE_RUNTIME_DIR=" + rt,
            "--setenv=LITE_PROFILE=" + prof,
            "--setenv=LITE_DOWNLOAD_DIR=" + dl,
            "--setenv=LITE_CG_UNIT=" + UNIT,
            "--setenv=LITE_HOME=on",
            LITE_BIN,
        ]
        sp.run(cmd, check=True)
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
        check(
            "3: Home page includes Split Workspaces UI and + Add split form",
            "Split Workspaces" in home_html and "split-form" in home_html and "⌘" not in home_html,
            len(home_html),
        )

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

        # Test Ctrl+K Command Palette (#27).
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

        # Test Reader Mode (#25) on a real local article page.
        sock_call(sock, "open", article_url)
        time.sleep(1.5)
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
        shutil.rmtree(tmp, ignore_errors=True)

    print(f"\nSUMMARY: {passed}/{passed + failed} passed")
    return 0 if failed == 0 else 1

if __name__ == "__main__":
    sys.exit(main())
