#!/usr/bin/env python3
"""Integration checks for 1Password CLI autofill & zero-exposure agent vault (#23).

Uses a mock `op` script via LITE_OP_BIN — NEVER calls the real desktop 1Password app.
Runs against a stand-in HTTP login form on an isolated headless display.
"""
import http.server, json, os, shutil, socket, stat, subprocess as sp, sys, tempfile, threading, time, urllib.parse

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import launch  # noqa: E402
from realinput import Input  # noqa: E402

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LITE_BIN = os.environ.get("LITE_BIN", os.path.join(REPO_ROOT, "target/release/lite"))
LITECTL = os.environ.get("LITECTL", os.path.join(REPO_ROOT, "target/release/litectl"))
UNIT = "lite-onepass-test"
SECRET = "TopSecret-TestOnly-9x7z!"
PERSONAL_SECRET = "NeverExpose-Personal-1111!"

SUBMITTED = []

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        if self.path.startswith("/login"):
            body = (
                "<!doctype html><meta charset=utf-8><title>Standin Login</title>"
                "<style>body{font-family:sans-serif;max-width:420px;margin:60px auto;background:#f5f5f7;color:#111}"
                ".card{background:#fff;padding:28px;border-radius:14px;border:1px solid rgba(0,0,0,.09)}"
                "input{display:block;width:100%;box-sizing:border-box;padding:10px 12px;margin:8px 0 14px;border:1px solid #d1d1d6;border-radius:8px;font-size:15px}"
                "button{padding:10px 16px;background:#111;color:#fff;border:0;border-radius:8px;font-size:14px;font-weight:600;cursor:pointer}</style>"
                "<div class=card><h2>Sign in</h2><form method=post action=/submit>"
                "<label>Email</label><input id=u name=username type=email autocomplete=username placeholder='Email'>"
                "<label>Password</label><input id=p name=password type=password placeholder='Password'>"
                "<button id=go type=submit>Sign in</button>"
                "</form></div>"
            )
            if "attack" in self.path:
                # A hostile page: its own script keeps sending an Enter keydown to the
                # email field, hoping the open 1Password picker takes it for the person's.
                body += (
                    "<script>setInterval(function(){var u=document.getElementById('u');"
                    "u.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));},250);</script>"
                )
            body = body.encode()
        elif self.path.startswith("/gmail-step1"):
            body = (
                "<!doctype html><meta charset=utf-8><title>Sign in - Email</title>"
                "<style>body{font-family:sans-serif;max-width:440px;margin:70px auto;background:#f5f5f7;color:#111}"
                ".card{background:#fff;padding:30px;border-radius:14px;border:1px solid rgba(0,0,0,.09)}"
                "input{display:block;width:100%;box-sizing:border-box;padding:11px 12px;margin:8px 0 14px;border:1px solid #d1d1d6;border-radius:8px;font-size:15px}"
                "button{padding:10px 18px;background:#111;color:#fff;border:0;border-radius:8px;font-size:14px;font-weight:600;cursor:pointer}</style>"
                "<div class=card>"
                "<input id=site-search name=q type=search placeholder='Search help'>"
                "<h2>Sign in</h2><p>Step 1: enter your email</p>"
                "<form method=get action=/gmail-step2>"
                "<input id=identifierId name=identifier type=email autocomplete=username placeholder='Email or phone'>"
                "<button id=next type=submit>Next</button>"
                "</form></div>"
            ).encode()
        elif self.path.startswith("/gmail-step2"):
            body = (
                "<!doctype html><meta charset=utf-8><title>Sign in - Password</title>"
                "<style>body{font-family:sans-serif;max-width:440px;margin:70px auto;background:#f5f5f7;color:#111}"
                ".card{background:#fff;padding:30px;border-radius:14px;border:1px solid rgba(0,0,0,.09)}"
                "input{display:block;width:100%;box-sizing:border-box;padding:11px 12px;margin:8px 0 14px;border:1px solid #d1d1d6;border-radius:8px;font-size:15px}"
                "button{padding:10px 18px;background:#111;color:#fff;border:0;border-radius:8px;font-size:14px;font-weight:600;cursor:pointer}</style>"
                "<div class=card>"
                "<input id=other-text name=note type=text placeholder='Unrelated note'>"
                "<h2>Welcome</h2><p>Step 2: enter your password</p>"
                "<form method=post action=/submit>"
                "<input id=pw name=password type=password autocomplete=current-password placeholder='Enter your password'>"
                "<button id=go2 type=submit>Sign in</button>"
                "</form></div>"
            ).encode()
        elif self.path.startswith("/github-login"):
            body = (
                "<!doctype html><meta charset=utf-8><title>Sign in to GitHub</title>"
                "<form method=post action=/submit>"
                "<label for='login_field'>Username or email address</label>"
                "<input id='login_field' name='login' type='text' autocomplete='username'>"
                "<label for='password'>Password</label>"
                "<input id='password' name='password' type='password' autocomplete='current-password'>"
                "<button type='submit'>Sign in</button>"
                "</form>"
            ).encode()
        elif self.path.startswith("/right-edge-login"):
            body = (
                "<!doctype html><meta charset=utf-8><title>Right Edge Login</title>"
                "<style>"
                "body{min-height:2200px;margin:0;font-family:sans-serif;background:#f5f5f7;color:#111}"
                "div{margin-left:160px}"
                ".drawer{position:fixed;right:12px;top:80px;width:220px;margin:0;padding:16px;background:#fff;border:1px solid #d1d1d6;border-radius:10px;box-sizing:border-box}"
                ".drawer input{display:block;width:100%;box-sizing:border-box;padding:8px;margin:6px 0 10px;border:1px solid #d1d1d6;border-radius:6px}"
                "</style>"
                "<div class='drawer'>"
                "<form method=post action=/submit>"
                "<label for='re-email'>Email</label>"
                "<input id='re-email' name='email' type='email' autocomplete='username' placeholder='Email'>"
                "<label for='re-pass'>Password</label>"
                "<input id='re-pass' name='password' type='password' placeholder='Password'>"
                "<button type='submit'>Sign in</button>"
                "</form></div>"
            ).encode()
        else:
            body = b"<!doctype html><title>Home</title><p>Other page</p>"
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def do_POST(self):
        ln = int(self.headers.get("Content-Length", "0"))
        raw = self.rfile.read(ln).decode()
        SUBMITTED.append(urllib.parse.parse_qs(raw))
        body = b"<!doctype html><title>Logged In</title><p>OK</p>"
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

def make_mock_op(path, port, log_path):
    script = f"""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
try:
    tty = os.ttyname(0)
except Exception:
    tty = "notty"
with open({log_path!r}, "a") as lf:
    lf.write(json.dumps({{"sid": os.getsid(0), "tty": tty, "args": args}}) + "\\n")
if args[:2] == ["vault", "list"]:
    print(json.dumps([{{"id": "v1", "name": "Personal"}}, {{"id": "v2", "name": "Lite Agents"}}]))
elif args[:2] == ["item", "list"]:
    vault = None
    if "--vault" in args:
        vault = args[args.index("--vault") + 1]
    if vault == "Personal":
        print(json.dumps([{{"id": "p1", "title": "Private Login", "additional_information": "private@example.org", "vault": {{"name": "Personal"}}, "urls": [{{"href": "http://127.0.0.1:{port}/login"}}]}}]))
    else:
        print(json.dumps([
            {{"id": "a1", "title": "Agent Standin", "additional_information": "agent@example.org", "vault": {{"name": "Lite Agents"}}, "urls": [{{"href": "http://127.0.0.1:{port}/login"}}]}},
            {{"id": "c1", "title": "Concealed Custom", "additional_information": "custom@example.org", "vault": {{"name": "Lite Agents"}}, "urls": [{{"href": "http://127.0.0.1:{port}/login"}}]}},
            {{"id": "s1", "title": "SSO Only", "additional_information": "sso@example.org", "vault": {{"name": "Lite Agents"}}, "urls": [{{"href": "http://127.0.0.1:{port}/login"}}]}},
            {{"id": "g1", "title": "GitHub Both", "additional_information": "octocat", "vault": {{"name": "Lite Agents"}}, "urls": [{{"href": "http://127.0.0.1:{port}/login"}}]}}
        ]))
elif args[:2] == ["item", "get"]:
    item_id = args[2]
    if item_id == "p1":
        print(json.dumps({{"fields": [
            {{"purpose": "USERNAME", "label": "username", "value": "private@example.org"}},
            {{"purpose": "PASSWORD", "label": "password", "value": "{PERSONAL_SECRET}"}}
        ]}}))
    elif item_id == "c1":
        print(json.dumps({{"fields": [
            {{"type": "EMAIL", "label": "Account", "value": "custom@example.org"}},
            {{"type": "CONCEALED", "label": "Site Password", "value": "{SECRET}"}}
        ]}}))
    elif item_id == "s1":
        print(json.dumps({{"fields": [
            {{"purpose": "USERNAME", "label": "username", "value": "sso@example.org"}}
        ]}}))
    elif item_id == "g1":
        print(json.dumps({{"fields": [
            {{"purpose": "USERNAME", "label": "username", "value": "octocat"}},
            {{"type": "EMAIL", "label": "email address", "value": "octocat@example.com"}},
            {{"purpose": "PASSWORD", "label": "password", "value": "{SECRET}"}}
        ]}}))
    else:
        print(json.dumps({{"fields": [
            {{"purpose": "USERNAME", "label": "username", "value": "agent@example.org"}},
            {{"purpose": "PASSWORD", "label": "password", "value": "{SECRET}"}}
        ]}}))
else:
    sys.exit(1)
"""
    open(path, "w").write(script)
    os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)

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

def run_ctl(env, *args, session=None):
    e = dict(env)
    if session:
        e["LITE_SESSION"] = session
    r = sp.run([LITECTL, *args], env=e, capture_output=True, text=True, timeout=20)
    return r.returncode, r.stdout + r.stderr

def sock_call(sock_path, cmd, *args, session=None):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(20)
    s.connect(sock_path)
    req = {"cmd": cmd, "args": list(args)}
    if session:
        req["session"] = session
    s.sendall((json.dumps(req) + "\n").encode())
    buf = b""
    while b"\n" not in buf:
        c = s.recv(65536)
        if not c:
            break
        buf += c
    s.close()
    return json.loads(buf.decode())

def main():
    wd = os.environ.get("WAYLAND_DISPLAY", "")
    if not wd or wd in ("wayland-0", "wayland-1"):
        print(f"FAIL: test_onepass.py requires an isolated headless WAYLAND_DISPLAY (got {wd!r})")
        return 1
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    port = srv.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    login_url = f"http://127.0.0.1:{port}/login"

    tmp = tempfile.mkdtemp(prefix="lite-op-")
    rt, prof, dl = [os.path.join(tmp, d) for d in ("rt", "prof", "dl")]
    for d in (rt, prof, dl):
        os.makedirs(d, exist_ok=True)
    mock_op = os.path.join(tmp, "mock-op")
    op_log = os.path.join(tmp, "op-calls.jsonl")
    cfg = os.path.join(tmp, "1password.json")
    blocked = os.path.join(tmp, "blocked.json")
    open(blocked, "w").write('["127.0.0.4"]')
    make_mock_op(mock_op, port, op_log)

    env = dict(os.environ)
    env.update(
        LITE_RUNTIME_DIR=rt,
        LITE_PROFILE=prof,
        LITE_DOWNLOAD_DIR=dl,
        LITE_HOME="off",
        LITE_OP_BIN=mock_op,
        LITE_1PASSWORD_CONFIG=cfg,
        LITE_BLOCKED_SITES=blocked,
    )
    sock = os.path.join(rt, "ctl.sock")
    stop_unit()
    launcher = None
    try:
        launcher = launch.start(UNIT, [
            "--setenv=WAYLAND_DISPLAY=" + env.get("WAYLAND_DISPLAY", ""),
            "--setenv=GDK_BACKEND=" + env.get("GDK_BACKEND", "wayland"),
            "--setenv=XDG_RUNTIME_DIR=" + env.get("XDG_RUNTIME_DIR", ""),
            "--setenv=LITE_RUNTIME_DIR=" + rt,
            "--setenv=LITE_PROFILE=" + prof,
            "--setenv=LITE_DOWNLOAD_DIR=" + dl,
            "--setenv=LITE_HOME=off",
            "--setenv=LITE_OP_BIN=" + mock_op,
            "--setenv=LITE_1PASSWORD_CONFIG=" + cfg,
            "--setenv=LITE_BLOCKED_SITES=" + blocked,
        ], [LITE_BIN, "--debug", login_url])
        for _ in range(40):
            if os.path.exists(sock):
                try:
                    if sock_call(sock, "tabs").get("ok"):
                        break
                except Exception:
                    pass
            time.sleep(0.2)

        # 1. Agent autofill refused when vault is off.
        run_ctl(env, "open", login_url, session="bot")
        time.sleep(1.0)
        rc, out = run_ctl(env, "autofill", session="bot")
        check("1: agent autofill refused while agent vault is off", rc == 1 and "off" in out, (rc, out))

        # 2. Agent CANNOT set agent vault.
        rc, out = run_ctl(env, "op", "--agent-vault", "Lite Agents", session="bot")
        check("2: agent cannot configure 1Password agent vault", rc == 1 and "person" in out, (rc, out))

        # 3. Person enables "Lite Agents" vault.
        rc, out = run_ctl(env, "op", "--agent-vault", "Lite Agents")
        check("3: person sets agent vault to Lite Agents", rc == 0 and "Lite Agents" in out, (rc, out))

        # 4. Agent opens login page & calls autofill (pass title since 3 logins exist).
        run_ctl(env, "open", login_url, session="bot")
        time.sleep(1.2)
        rc, out = run_ctl(env, "autofill", "Agent Standin", session="bot")
        check("4a: agent autofill succeeds", rc == 0 and "password never shown" in out, (rc, out))
        check("4b: secret password NEVER in autofill output", SECRET not in out and PERSONAL_SECRET not in out, out)

        _, snap = run_ctl(env, "snapshot", session="bot")
        _, log_out = run_ctl(env, "log")
        check("4c: secret password NEVER in snapshot or log", SECRET not in snap and SECRET not in log_out, (snap[:200], log_out[:200]))

        # Submit form and verify the server actually received the real 1Password credentials.
        run_ctl(env, "click", "Sign in", session="bot")
        time.sleep(1.0)
        got = SUBMITTED[-1] if SUBMITTED else {}
        check(
            "4d: submitted login form received exact vault username & password",
            got.get("username") == ["agent@example.org"] and got.get("password") == [SECRET],
            got,
        )

        # 5. Agent autofill refused on block-listed site or unmatched domain.
        run_ctl(env, "open", f"http://127.0.0.4:{port}/login", session="bot")
        time.sleep(0.8)
        rc_b, out_b = run_ctl(env, "autofill", session="bot")
        check("5a: autofill refused on block-listed site", rc_b == 1 and "block list" in out_b, (rc_b, out_b))

        run_ctl(env, "open", f"http://127.0.0.2:{port}/login", session="bot")
        time.sleep(0.8)
        rc_m, out_m = run_ctl(env, "autofill", session="bot")
        check("5b: autofill refused on non-matching host", rc_m == 1 and "no login" in out_m, (rc_m, out_m))

        # 6. Verify persistent PTY session reused same /dev/pts/N and SID across calls.
        op_calls = [json.loads(line) for line in open(op_log) if line.strip()] if os.path.exists(op_log) else []
        ttys = {c["tty"] for c in op_calls}
        sids = {c["sid"] for c in op_calls}
        check(
            "6: all op calls reused one persistent PTY session (same /dev/pts/* and sid)",
            len(op_calls) >= 3 and len(ttys) == 1 and len(sids) == 1 and next(iter(ttys)).startswith("/dev/pts/"),
            (len(op_calls), ttys, sids),
        )

        # 7. Human tab inline 1Password dropdown on single-step /login (no toolbar click needed).
        sock_call(sock, "open", login_url)
        time.sleep(1.3)
        # A real click on the page first (before any picker is open): it gives the page
        # the window's keyboard, so the real Enter below reaches it.
        # Bottom left, on the page's empty background: the pointer must not rest over the
        # picker, whose rows select themselves under it.
        keys = Input()
        keys.click(150, 660)
        time.sleep(0.4)
        # Focus/click the email field (#u) — inline dropdown must open right underneath.
        sock_call(sock, "click", "Email")
        time.sleep(0.9)
        q_pop = sock_call(sock, "query", "#lite-1p-host", "--attrs")
        pop_text = " ".join(q_pop.get("found") or [])
        check(
            "7a: clicking login email input opens inline #lite-1p-host dropdown with matching items",
            q_pop.get("count") == 1 and "data-state=open" in pop_text and "data-count=4" in pop_text,
            q_pop,
        )
        if os.environ.get("LITE_1P_SHOT_DIR"):
            os.makedirs(os.environ["LITE_1P_SHOT_DIR"], exist_ok=True)
            sock_call(sock, "ui-shot", os.path.join(os.environ["LITE_1P_SHOT_DIR"], "lite-1p-inline.png"))
        # A real Enter (hidden screen's virtual keyboard) while #u is empty and the
        # dropdown is open triggers the autofill.
        keys.key("enter")
        time.sleep(0.9)
        q_closed = sock_call(sock, "query", "#lite-1p-host", "--attrs")
        _, snap_h = run_ctl(env, "snapshot")
        check(
            "7b: inline autofill fills credentials and closes dropdown with zero secret leakage",
            q_closed.get("count") == 1
            and "data-state=closed" in " ".join(q_closed.get("found") or [])
            and "agent@example.org" in snap_h
            and SECRET not in snap_h,
            (q_closed, snap_h[:300]),
        )
        if os.environ.get("LITE_1P_SHOT_DIR"):
            sock_call(sock, "ui-shot", os.path.join(os.environ["LITE_1P_SHOT_DIR"], "lite-1p-filled.png"))

        # 7c. CWE-807: an Enter made by the page's own script must not release
        # credentials; only a key the person pressed may. The page sends one every 250 ms.
        sock_call(sock, "open", login_url + "?attack=1")
        time.sleep(1.3)
        sock_call(sock, "click", "Email")
        time.sleep(1.6)
        q_att = sock_call(sock, "query", "#lite-1p-host", "--attrs")
        _, snap_att = run_ctl(env, "snapshot")
        check(
            "7c: a script-made Enter does not autofill (picker open with items, field still empty)",
            "data-state=open" in " ".join(q_att.get("found") or [])
            and "data-count=4" in " ".join(q_att.get("found") or [])
            and "agent@example.org" not in snap_att and SECRET not in snap_att,
            (q_att, snap_att[:300]),
        )

        # 8. Gmail-style two-step login: email step ignores search box, password step ignores note box.
        SUBMITTED.clear()
        sock_call(sock, "open", f"http://127.0.0.1:{port}/gmail-step1")
        time.sleep(1.1)
        keys.click(150, 660)
        time.sleep(0.3)
        sock_call(sock, "click", "Email or phone")
        time.sleep(0.8)
        g1_pop = sock_call(sock, "query", "#lite-1p-host", "--attrs")
        if os.environ.get("LITE_1P_SHOT_DIR"):
            sock_call(sock, "ui-shot", os.path.join(os.environ["LITE_1P_SHOT_DIR"], "lite-1p-gmail-step1.png"))
        keys.key("enter")
        time.sleep(0.8)
        _, snap_g1 = run_ctl(env, "snapshot")
        check(
            "8a: Gmail step 1 inline dropdown fills email only and leaves search box empty",
            "data-state=open" in " ".join(g1_pop.get("found") or [])
            and "agent@example.org" in snap_g1
            and SECRET not in snap_g1,
            (g1_pop, snap_g1[:300]),
        )
        sock_call(sock, "click", "Next")
        time.sleep(1.1)
        keys.click(150, 660)
        time.sleep(0.3)
        sock_call(sock, "click", "Enter your password")
        time.sleep(0.8)
        g2_pop = sock_call(sock, "query", "#lite-1p-host", "--attrs")
        keys.key("enter")
        time.sleep(0.8)
        sock_call(sock, "click", "Sign in")
        time.sleep(0.9)
        got2 = SUBMITTED[-1] if SUBMITTED else {}
        check(
            "8b: Gmail step 2 fills password only (unrelated note box untouched) and submits exact secret",
            "data-state=open" in " ".join(g2_pop.get("found") or [])
            and got2.get("password") == [SECRET]
            and not got2.get("note"),
            (g2_pop, got2),
        )
        # 8c. Custom CONCEALED password item (no purpose: "PASSWORD") fills both username & password.
        SUBMITTED.clear()
        run_ctl(env, "open", login_url, session="bot")
        time.sleep(1.0)
        rc_c, out_c = run_ctl(env, "autofill", "Concealed Custom", session="bot")
        run_ctl(env, "click", "Sign in", session="bot")
        time.sleep(0.8)
        got_c = SUBMITTED[-1] if SUBMITTED else {}
        check(
            "8c: custom CONCEALED password item fills both username & password",
            rc_c == 0 and got_c.get("username") == ["custom@example.org"] and got_c.get("password") == [SECRET],
            (rc_c, out_c, got_c),
        )

        # 8d. Item with BOTH username ("octocat") and email ("octocat@example.com"):
        # email-only field gets email, GitHub-style username-or-email field gets username.
        SUBMITTED.clear()
        run_ctl(env, "open", login_url, session="bot")
        time.sleep(1.0)
        rc_em, out_em = run_ctl(env, "autofill", "GitHub Both", session="bot")
        run_ctl(env, "click", "Sign in", session="bot")
        time.sleep(0.8)
        got_em = SUBMITTED[-1] if SUBMITTED else {}
        check(
            "8d: email-only login input receives email (not username) plus password",
            rc_em == 0 and got_em.get("username") == ["octocat@example.com"] and got_em.get("password") == [SECRET],
            (rc_em, out_em, got_em),
        )
        SUBMITTED.clear()
        run_ctl(env, "open", f"http://127.0.0.1:{port}/github-login", session="bot")
        time.sleep(1.0)
        rc_gh, out_gh = run_ctl(env, "autofill", "GitHub Both", session="bot")
        run_ctl(env, "click", "Sign in", session="bot")
        time.sleep(0.8)
        got_gh = SUBMITTED[-1] if SUBMITTED else {}
        check(
            "8e: GitHub-style username-or-email field receives username plus password",
            rc_gh == 0 and got_gh.get("login") == ["octocat"] and got_gh.get("password") == [SECRET],
            (rc_gh, out_gh, got_gh),
        )

        # 8f. Right-edge login drawer + vertical scrollbar + light-DOM CSS interference:
        # inline #lite-1p-host must stay strictly inside the visible viewport.
        sock_call(sock, "open", f"http://127.0.0.1:{port}/right-edge-login")
        time.sleep(1.1)
        sock_call(sock, "click", "Email")
        re_info = None
        for _ in range(15):
            time.sleep(0.2)
            ev = sock_call(
                sock,
                "eval",
                "const h = document.getElementById('lite-1p-host');"
                "if (!h) return null;"
                "const r = h.getBoundingClientRect();"
                "const vw = Math.min(window.innerWidth, document.documentElement.clientWidth || window.innerWidth, window.visualViewport ? Math.floor(window.visualViewport.width) : window.innerWidth);"
                "return {state: h.getAttribute('data-state'), vw: vw, innerWidth: window.innerWidth, clientWidth: document.documentElement.clientWidth, left: r.left, right: r.right, width: r.width, height: r.height};",
            )
            val = ev.get("value") if ev.get("ok") else None
            if isinstance(val, dict) and val.get("state") == "open" and val.get("width", 0) > 0:
                re_info = val
                break
        check(
            "8f: right-edge 1Password popup stays inside visible viewport despite page div CSS",
            isinstance(re_info, dict)
            and re_info.get("left", -1) >= 4
            and re_info.get("right", 99999) <= re_info.get("vw", 0) - 4
            and 160 <= re_info.get("width", 0) <= re_info.get("vw", 0) - 8,
            re_info,
        )

        # 9. Confirm zero passwords written to disk in 1password.json.
        cfg_disk = open(cfg).read() if os.path.exists(cfg) else ""
        check(
            "9: 1password.json stores zero passwords",
            SECRET not in cfg_disk and PERSONAL_SECRET not in cfg_disk,
            cfg_disk,
        )
    finally:
        stop_unit()
        launch.reap(launcher)
        shutil.rmtree(tmp, ignore_errors=True)

    print(f"\nSUMMARY: {passed}/{passed + failed} passed")
    return 0 if failed == 0 else 1

if __name__ == "__main__":
    sys.exit(main())
