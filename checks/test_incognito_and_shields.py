#!/usr/bin/env python3
"""Integration checks for Incognito cgroup isolation, Cookie Banner Auto-Reject (#24),
Anti-Slop + Protection Scorecard metrics, and new-tab Defaults.

Runs locally against a stand-in HTTP server on an isolated headless display.
Zero external network calls, zero personal paths.
"""
import http.server, json, os, shutil, socket, subprocess as sp, sys, tempfile, threading, time

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LITE_BIN = os.environ.get("LITE_BIN", os.path.join(REPO_ROOT, "target/release/lite"))
UNIT = "lite-shields-test"

COOKIE_HTML = """<!doctype html><meta charset="utf-8"><title>Cookie Test</title>
<body>
<div id="status" data-rejected="no">WAITING</div>
<div id="onetrust-consent-sdk" style="position:fixed;bottom:0;left:0;right:0;height:120px;background:#222;color:#fff;display:block;">
  <p>We use cookies to track you.</p>
  <button id="onetrust-reject-all-handler" onclick="document.getElementById('status').dataset.rejected='yes';document.getElementById('status').textContent='REJECTED';document.getElementById('onetrust-consent-sdk').style.display='none';">Reject All</button>
</div>
</body>"""

FEED_HTML = """<!doctype html><meta charset="utf-8"><title>Feed</title>
<body>
<article data-testid="tweet" id="slop-post">
  <div data-testid="User-Name">GrowthBot @bot</div>
  <div data-testid="tweetText">Let's delve into this game-changer! It's not just a tool, it's a paradigm shift — seamless, robust, and truly cutting-edge. Key takeaways:
- Unpack value
- Unlock synergy
- Transform outcomes
Let that sink in. What do you think?</div>
</article>
<article data-testid="tweet" id="human-post">
  <div data-testid="User-Name">Ada @ada</div>
  <div data-testid="tweetText">Fixed the socket buffer leak today. Memory dropped from 840 MB to 510 MB.</div>
</article>
</body>"""

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        body = FEED_HTML if self.path.startswith("/feed") else COOKIE_HTML
        b = body.encode()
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

def list_units(pattern):
    out = sp.run(
        ["systemctl", "--user", "list-units", pattern, "--no-legend", "--state=running,activating"],
        capture_output=True, text=True,
    ).stdout.strip()
    return [line.split()[0] for line in out.splitlines() if line.strip()]

def stop_unit(unit):
    sp.run(["systemctl", "--user", "stop", unit], stderr=sp.DEVNULL)
    for _ in range(25):
        if not list_units(unit):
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
    cookie_url = f"http://127.0.0.1:{port}/cookies"
    feed_url = f"http://127.0.0.1:{port}/feed"

    tmp = tempfile.mkdtemp(prefix="lite-shields-")
    rt, prof, dl = [os.path.join(tmp, d) for d in ("rt", "prof", "dl")]
    for d in (rt, prof, dl):
        os.makedirs(d, exist_ok=True)
    sock = os.path.join(rt, "ctl.sock")

    before_incog = set(list_units("lite-incog-*"))
    stop_unit(f"{UNIT}.service")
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
            "--setenv=LITE_ANTISLOP_MATCHES=http://127.0.0.1/*",
            LITE_BIN, cookie_url,
        ]
        sp.run(cmd, check=True)
        ok = wait_for_sock(sock)
        check("1: Parent lite started in delegated cgroup", ok, sock)
        if not ok:
            return 1

        time.sleep(2.0)
        q_st = sock_call(sock, "query", "#status", "--attrs")
        check(
            "2: Cookie Banner Auto-Reject clicked reject button",
            'data-rejected="yes"' in json.dumps(q_st) or "REJECTED" in json.dumps(q_st) or '"yes"' in json.dumps(q_st),
            q_st,
        )

        # Navigate to feed to exercise Anti-Slop + isolated-world metrics reporting.
        sock_call(sock, "go", feed_url)
        time.sleep(2.5)
        q_slop = sock_call(sock, "query", "#slop-post", "--attrs")
        check(
            "3: Anti-Slop hid slop post inside isolated script world",
            "antislop-hidden" in json.dumps(q_slop),
            q_slop,
        )

        # Verify stats.json and ui-stats recorded both cookies and slop.
        st_reply = sock_call(sock, "ui-stats")
        stats = st_reply.get("stats", {})
        prefs = st_reply.get("prefs", {})
        check(
            "4: stats recorded cookies >= 1 and slop >= 1",
            stats.get("cookies", 0) >= 1 and stats.get("slop", 0) >= 1,
            st_reply,
        )
        check(
            "5: Defaults are search focus, duckduckgo, home, cookie_killer=true",
            prefs.get("new_tab_focus") == "search"
            and prefs.get("search_engine") == "duckduckgo"
            and prefs.get("new_tab_page") == "home"
            and st_reply.get("cookie_killer") is True,
            st_reply,
        )

        stats_path = os.path.join(prof, "stats.json")
        disk_stats = json.load(open(stats_path)) if os.path.exists(stats_path) else {}
        check(
            "6: stats.json persisted to profile dir",
            disk_stats.get("cookies", 0) >= 1 and disk_stats.get("slop", 0) >= 1,
            disk_stats,
        )

        # Check Home page renders scorecard and has NO ⌘ symbol.
        home_path = os.path.join(rt, "home.html")
        sock_call(sock, "open", f"file://{home_path}")
        time.sleep(1.5)
        q_sc = sock_call(sock, "query", "#sc-cookies", "--attrs")
        home_html = open(home_path).read() if os.path.exists(home_path) else ""
        check(
            "7: Home page has Protection Scorecard and zero ⌘ symbols",
            "⌘" not in home_html and "sc-cookies" in home_html and q_sc.get("ok"),
            q_sc,
        )

        # Launch Incognito and prove parent stays completely alive in its own cgroup.
        incog_resp = sock_call(sock, "ui-incognito")
        check("8: ui-incognito launched", incog_resp.get("ok") is True, incog_resp)
        time.sleep(2.5)
        after_incog = set(list_units("lite-incog-*")) - before_incog
        check(
            "9: Incognito spawned in its own lite-incog-* systemd unit",
            len(after_incog) >= 1,
            list(after_incog),
        )
        # Switch back to tab 1 and verify it did NOT crash!
        sock_call(sock, "tab", "1")
        time.sleep(0.5)
        q_alive = sock_call(sock, "query", "#slop-post", "--attrs")
        tabs_info = sock_call(sock, "tabs")
        check(
            "10: Parent tab survived Incognito startup with zero crash",
            q_alive.get("ok") is True and "antislop-hidden" in json.dumps(q_alive)
            and not any(t.get("state") == "crashed" for t in tabs_info.get("tabs", [])),
            (q_alive, tabs_info),
        )
    finally:
        for u in set(list_units("lite-incog-*")) - before_incog:
            stop_unit(u)
        stop_unit(f"{UNIT}.service")
        shutil.rmtree(tmp, ignore_errors=True)

    print(f"\nSUMMARY: {passed}/{passed + failed} passed")
    return 0 if failed == 0 else 1

if __name__ == "__main__":
    sys.exit(main())
