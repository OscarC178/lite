#!/usr/bin/env python3
"""Integration checks for 1Password CLI autofill & zero-exposure agent vault (#23).

Uses a mock `op` script via LITE_OP_BIN — NEVER calls the real desktop 1Password app.
Runs against a stand-in HTTP login form on an isolated headless display.
"""
import http.server, json, os, shutil, socket, stat, subprocess as sp, sys, tempfile, threading, time, urllib.parse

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
                "<form method=post action=/submit>"
                "<input id=u name=username type=email autocomplete=username placeholder='Email'>"
                "<input id=p name=password type=password placeholder='Password'>"
                "<button id=go type=submit>Sign in</button>"
                "</form>"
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

def make_mock_op(path, port):
    script = f"""#!/usr/bin/env python3
import json, sys
args = sys.argv[1:]
if args[:2] == ["vault", "list"]:
    print(json.dumps([{{"id": "v1", "name": "Personal"}}, {{"id": "v2", "name": "Lite Agents"}}]))
elif args[:2] == ["item", "list"]:
    vault = None
    if "--vault" in args:
        vault = args[args.index("--vault") + 1]
    if vault == "Personal":
        print(json.dumps([{{"id": "p1", "title": "Private Login", "vault": {{"name": "Personal"}}, "urls": [{{"href": "http://127.0.0.1:{port}/login"}}]}}]))
    else:
        print(json.dumps([{{"id": "a1", "title": "Agent Standin", "vault": {{"name": "Lite Agents"}}, "urls": [{{"href": "http://127.0.0.1:{port}/login"}}]}}]))
elif args[:2] == ["item", "get"]:
    item_id = args[2]
    if item_id == "p1":
        print(json.dumps({{"fields": [
            {{"purpose": "USERNAME", "label": "username", "value": "private@example.org"}},
            {{"purpose": "PASSWORD", "label": "password", "value": "{PERSONAL_SECRET}"}}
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
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    port = srv.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    login_url = f"http://127.0.0.1:{port}/login"

    tmp = tempfile.mkdtemp(prefix="lite-op-")
    rt, prof, dl = [os.path.join(tmp, d) for d in ("rt", "prof", "dl")]
    for d in (rt, prof, dl):
        os.makedirs(d, exist_ok=True)
    mock_op = os.path.join(tmp, "mock-op")
    cfg = os.path.join(tmp, "1password.json")
    blocked = os.path.join(tmp, "blocked.json")
    open(blocked, "w").write('["127.0.0.4"]')
    make_mock_op(mock_op, port)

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
    try:
        sp.run([
            "systemd-run", "--user", "--unit", UNIT, "--quiet",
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
            LITE_BIN, login_url,
        ], check=True)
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

        # 4. Agent opens login page & calls autofill (zero exposure!).
        run_ctl(env, "open", login_url, session="bot")
        time.sleep(1.2)
        rc, out = run_ctl(env, "autofill", session="bot")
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
    finally:
        stop_unit()
        shutil.rmtree(tmp, ignore_errors=True)

    print(f"\nSUMMARY: {passed}/{passed + failed} passed")
    return 0 if failed == 0 else 1

if __name__ == "__main__":
    sys.exit(main())
