#!/usr/bin/env python3
"""Integration checks for Lite's plugin loader and built-in Anti-Slop filter (#22).

Runs locally against a stand-in HTTP feed on an isolated headless display.
Zero external network calls, zero personal paths.
"""
import http.server, json, os, shutil, socket, subprocess as sp, sys, tempfile, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import launch  # noqa: E402

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LITE_BIN = os.environ.get("LITE_BIN", os.path.join(REPO_ROOT, "target/release/lite"))
UNIT = "lite-plugins-test"

FEED_HTML = """<!doctype html><meta charset="utf-8"><title>Feed</title>
<style>#slop-body { display: flex !important; }</style>
<body>
<article data-testid="tweet" id="slop-post">
  <div id="slop-body">
    <div data-testid="User-Name">GrowthBot @bot</div>
    <div data-testid="tweetText">Let's delve into this game-changer! It's not just a tool, it's a paradigm shift — seamless, robust, and truly cutting-edge. 🚀 Key takeaways:
• Unpack value
• Unlock synergy
• Transform outcomes
Let that sink in. What do you think?</div>
  </div>
  <div id="site-hidden" hidden>Controls the site itself keeps hidden</div>
</article>
<article data-testid="tweet" id="human-post">
  <div data-testid="User-Name">Ada @ada</div>
  <div data-testid="tweetText">Fixed the leaking socket buffer today. Memory dropped from 840 MB to 510 MB on the 15-tab run.</div>
</article>
<div id="plugin-marker">NONE</div>
</body>"""

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        b = FEED_HTML.encode()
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

def one_match(q):
    """The one line `query` found, or None unless it worked and matched exactly one element."""
    found = q.get("found") or []
    if q.get("ok") is not True or q.get("count") != 1 or len(found) != 1:
        return None
    return found[0]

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
    url = f"http://127.0.0.1:{port}/feed"

    tmp = tempfile.mkdtemp(prefix="lite-plugins-")
    rt, prof, dl, pdir = [os.path.join(tmp, d) for d in ("rt", "prof", "dl", "plugins")]
    for d in (rt, prof, dl, pdir):
        os.makedirs(d, exist_ok=True)
    demo_dir = os.path.join(pdir, "demo-marker")
    os.makedirs(demo_dir)
    open(os.path.join(demo_dir, "manifest.json"), "w").write(json.dumps({
        "name": "Demo Marker",
        "matches": ["http://127.0.0.1/*"],
        "js": ["content.js"],
    }))
    open(os.path.join(demo_dir, "content.js"), "w").write(
        "const el = document.getElementById('plugin-marker'); if (el) el.textContent = 'PLUGIN_ACTIVE';"
    )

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
            "--setenv=LITE_HOME=off",
            "--setenv=LITE_PLUGINS_DIR=" + pdir,
            "--setenv=LITE_ANTISLOP_MATCHES=http://127.0.0.1/*",
        ], [LITE_BIN, url])
        ok = wait_for_sock(sock)
        check("lite started with plugin config", ok, sock)
        if not ok:
            return 1

        time.sleep(2.0)
        q_slop = sock_call(sock, "query", "#slop-post", "--attrs")
        q_ph = sock_call(sock, "query", ".antislop-placeholder", "--attrs")
        q_human = sock_call(sock, "query", "#human-post", "--attrs")
        q_mark = sock_call(sock, "query", "#plugin-marker", "--attrs")
        q_body = sock_call(sock, "query", "#slop-body", "--attrs")

        check(
            "1: Anti-Slop marks AI-slop post hidden",
            "antislop-hidden" in json.dumps(q_slop),
            q_slop,
        )
        check(
            "1b: Anti-Slop force-hides post body child despite author !important CSS",
            "display: none !important" in json.dumps(q_body) or "hidden" in json.dumps(q_body),
            q_body,
        )
        check(
            "2: Anti-Slop inserts collapsed placeholder bar with Show button",
            q_ph.get("ok") and (q_ph.get("count", 0) or len(q_ph.get("items") or [])) >= 1,
            q_ph,
        )
        # A negative check only counts once the element was really found: an empty
        # answer (post missing, query failed) holds no "antislop-hidden" either.
        human = one_match(q_human)
        check(
            "3: Human post is found, shown and untouched",
            human is not None and "antislop-hidden" not in human and "(hidden)" not in human,
            q_human,
        )
        check(
            "4: Custom user plugin from LITE_PLUGINS_DIR executed",
            "PLUGIN_ACTIVE" in json.dumps(q_mark),
            q_mark,
        )
        # Clicking Show restores the post body cleanly.
        r_show = sock_call(sock, "click", "Show")
        check("5a: the Show button was pressed", r_show.get("ok") is True, r_show)
        time.sleep(0.4)
        q_restored = sock_call(sock, "query", "#slop-body", "--attrs")
        restored = one_match(q_restored)
        check(
            "5: Clicking Show restores hidden post body (found, and visible)",
            restored is not None and "(hidden)" not in restored and "display: none" not in restored
            and " hidden" not in restored.split('"')[0],
            q_restored,
        )
        # What the site itself had hidden inside the post stays hidden after Show.
        q_site = sock_call(sock, "query", "#site-hidden", "--attrs")
        site_hidden = one_match(q_site)
        check(
            "5b: Show does not reveal a child the site had hidden itself",
            site_hidden is not None and "(hidden)" in site_hidden,
            q_site,
        )
        q_slop2 = one_match(sock_call(sock, "query", "#slop-post", "--attrs"))
        check("5c: the post is no longer marked hidden", q_slop2 is not None and "antislop-hidden" not in q_slop2, q_slop2)
    finally:
        stop_unit()
        launch.reap(launcher)
        shutil.rmtree(tmp, ignore_errors=True)

    print(f"\nSUMMARY: {passed}/{passed + failed} passed")
    return 0 if failed == 0 else 1

if __name__ == "__main__":
    sys.exit(main())
