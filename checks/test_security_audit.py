#!/usr/bin/env python3
"""Security regression checks for CodeRabbit Deep Scan High findings:
- CWE-209: Read-only password fill errors never disclose password values
- CWE-863: Agent sessions cannot capture full window via ui-shot or control tabs via ui-tab
- CWE-61:  `litectl fill --file` rejects symlinks pointing to hidden files/folders
- CWE-59:  `shot` / `ui-shot` reject symlink targets
- CWE-59:  `cloud/shim/systemctl` rejects traversal unit names & symlinked PID files
- CWE-59:  `cloud/run-headless.sh` rejects planted symlink sway.pid / sway.log
"""
import http.server, json, os, re, shutil, socket, subprocess as sp, sys, tempfile, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import launch  # noqa: E402

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LITE_BIN = os.environ.get("LITE_BIN", os.path.join(REPO_ROOT, "target/release/lite"))
LITECTL = os.environ.get("LITECTL", os.path.join(REPO_ROOT, "target/release/litectl"))
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"
UNIT = "lite-security-audit-test"
RO_SECRET = "SuperSecretReadOnly-991!"

HTML = f"""<!doctype html><meta charset=utf-8><title>Security Audit</title>
<form>
  <label for=ro_pw>Readonly Pass</label>
  <input id=ro_pw type=password readonly value="{RO_SECRET}">
  <label for=ro_txt>Readonly Note</label>
  <input id=ro_txt type=text readonly value="visible-note-ok">
  <label for=msg>Message</label>
  <input id=msg type=text>
</form>"""

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        b = HTML.encode()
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

def sock_call(sock_path, cmd, *args, session=None):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(15)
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
    url = f"http://127.0.0.1:{port}/"

    tmp = tempfile.mkdtemp(prefix="lite-sec-")
    rt, prof, dl = [os.path.join(tmp, d) for d in ("rt", "prof", "dl")]
    for d in (rt, prof, dl):
        os.makedirs(d, exist_ok=True)
    sock = os.path.join(rt, "ctl.sock")

    # 1. Shell script checks (CWE-59) without needing a browser.
    for sh in ("cloud/shim/systemctl", "cloud/shim/systemd-run", "cloud/run-headless.sh"):
        r = sp.run(["bash", "-n", os.path.join(REPO_ROOT, sh)], capture_output=True, text=True)
        check(f"bash -n {sh}", r.returncode == 0, r.stderr)

    shim_dir = os.path.join(tmp, "shim-rt")
    os.makedirs(os.path.join(shim_dir, "lite-shim"), mode=0o700)
    env_shim = dict(os.environ, XDG_RUNTIME_DIR=shim_dir)
    r_trav = sp.run(
        [os.path.join(REPO_ROOT, "cloud/shim/systemctl"), "--user", "stop", "../evil"],
        env=env_shim, capture_output=True, text=True,
    )
    check("CWE-59: systemctl shim rejects traversal unit name", r_trav.returncode == 2, (r_trav.returncode, r_trav.stderr))

    victim = os.path.join(tmp, "victim.txt")
    open(victim, "w").write("keep")
    os.symlink(victim, os.path.join(shim_dir, "lite-shim", "bad.service.pid"))
    r_sym = sp.run(
        [os.path.join(REPO_ROOT, "cloud/shim/systemctl"), "--user", "stop", "bad"],
        env=env_shim, capture_output=True, text=True,
    )
    check("CWE-59: systemctl shim refuses symlinked pid file", r_sym.returncode == 1, (r_sym.returncode, r_sym.stderr))

    hl_dir = os.path.join(tmp, "hl-rt")
    os.makedirs(hl_dir, mode=0o700)
    os.symlink(victim, os.path.join(hl_dir, "sway.pid"))
    r_hl = sp.run(
        [os.path.join(REPO_ROOT, "cloud/run-headless.sh"), "--", "true"],
        env=dict(os.environ, XDG_RUNTIME_DIR=hl_dir),
        capture_output=True, text=True,
    )
    check("CWE-59: run-headless.sh refuses planted symlink sway.pid", r_hl.returncode == 1, (r_hl.returncode, r_hl.stderr))

    # "link/" names the folder a symlink points at: it must be refused like "link", and
    # the folder behind it must keep its permissions.
    target_dir = os.path.join(tmp, "someone-elses")
    os.makedirs(target_dir, mode=0o755)
    os.chmod(target_dir, 0o755)
    os.symlink(target_dir, os.path.join(tmp, "rt-link"))
    r_slash = sp.run(
        [os.path.join(REPO_ROOT, "cloud/run-headless.sh"), "--", "true"],
        env=dict(os.environ, XDG_RUNTIME_DIR=os.path.join(tmp, "rt-link") + "/"),
        capture_output=True, text=True,
    )
    check(
        "CWE-59: run-headless.sh refuses a symlinked folder given with a trailing slash",
        r_slash.returncode == 1 and (os.stat(target_dir).st_mode & 0o777) == 0o755,
        (r_slash.returncode, r_slash.stderr, oct(os.stat(target_dir).st_mode & 0o777)),
    )

    # 2. Live browser checks (CWE-61, CWE-209, CWE-863, symlink shot).
    hidden = os.path.join(tmp, ".secret.txt")
    open(hidden, "w").write("secret-content")
    link = os.path.join(tmp, "public.txt")
    os.symlink(hidden, link)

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
        ], [LITE_BIN, url])
        for _ in range(40):
            if os.path.exists(sock):
                try:
                    if sock_call(sock, "tabs").get("ok"):
                        break
                except Exception:
                    pass
            time.sleep(0.2)
        time.sleep(1.2)

        # CWE-61: litectl fill --file rejects symlink pointing to hidden file.
        r_fill = sp.run(
            [LITECTL, "fill", "Message", "--file", link],
            env=dict(os.environ, LITE_RUNTIME_DIR=rt, LITE_PROFILE=prof),
            capture_output=True, text=True,
        )
        check(
            "CWE-61: litectl fill --file refuses symlink to hidden file",
            r_fill.returncode == 1 and "hidden" in (r_fill.stdout + r_fill.stderr).lower(),
            (r_fill.returncode, r_fill.stdout, r_fill.stderr),
        )

        # Look up numeric refs from snapshot because raw socket `fill` expects REF IDs.
        snap = sock_call(sock, "snapshot")
        snap_text = snap.get("text", "")
        pw_m = re.search(r"\[(\d+)\][^\n]*Readonly Pass", snap_text)
        txt_m = re.search(r"\[(\d+)\][^\n]*Readonly Note", snap_text)
        pw_ref = pw_m.group(1) if pw_m else "1"
        txt_ref = txt_m.group(1) if txt_m else "2"

        # CWE-209: read-only password fill error must NOT disclose value.
        r_pw = sock_call(sock, "fill", pw_ref, "attempt")
        check(
            "CWE-209: read-only password fill error hides secret value",
            r_pw.get("ok") is False and RO_SECRET not in json.dumps(r_pw) and "not shown" in r_pw.get("error", ""),
            r_pw,
        )
        # Non-password read-only field still shows its text.
        r_tx = sock_call(sock, "fill", txt_ref, "attempt")
        check(
            "CWE-209: non-password read-only field keeps helpful error",
            r_tx.get("ok") is False and "visible-note-ok" in r_tx.get("error", ""),
            r_tx,
        )

        # The window screenshot works at all (no session), so a refusal below is the
        # guard and not a renderer that cannot draw.
        free_png = os.path.join(rt, "free-win.png")
        r_free = sock_call(sock, "ui-shot", free_png)
        free_bytes = b""
        if os.path.exists(free_png):
            with open(free_png, "rb") as f:
                free_bytes = f.read()
        check(
            "ui-shot with no session writes a PNG",
            r_free.get("ok") is True and free_bytes.startswith(PNG_MAGIC),
            r_free,
        )
        # Session `bot` needs a tab of its own: without one the router answers
        # "no tab yet" before the ui-shot guard is ever reached.
        r_open = sock_call(sock, "open", url, session="bot")
        check("agent session `bot` has its own tab", r_open.get("ok") is True, r_open)
        time.sleep(1.0)

        # CWE-863: agent session cannot call ui-shot or ui-tab.
        shot_out = os.path.join(rt, "agent-win.png")
        r_uishot = sock_call(sock, "ui-shot", shot_out, session="bot")
        check(
            "CWE-863: the ui-shot refusal is the guard, not a missing tab",
            "no tab yet" not in json.dumps(r_uishot),
            r_uishot,
        )
        check(
            "CWE-863: agent session refused ui-shot",
            r_uishot.get("ok") is False and not os.path.exists(shot_out),
            r_uishot,
        )
        r_uitab = sock_call(sock, "ui-tab", "1", session="bot")
        check("CWE-863: agent session refused ui-tab", r_uitab.get("ok") is False, r_uitab)

        # CWE-59: symlink target refused by shot & ui-shot.
        # Keep the files inside `rt` (an allowed screenshot directory) even when
        # TMPDIR=/var/tmp so the assertion always exercises the symlink guard.
        # The victim is a real PNG: `shot` also refuses to replace a file that is not a
        # picture, and that older rule would hide a missing symlink check.
        ok_png = os.path.join(rt, "page.png")
        r_shot_ok = sock_call(sock, "shot", ok_png)
        check("shot to a plain path writes a PNG", r_shot_ok.get("ok") is True and os.path.exists(ok_png), r_shot_ok)
        png_victim = os.path.join(rt, "victim.png")
        with open(png_victim, "wb") as f:
            f.write(free_bytes or PNG_MAGIC)
        with open(png_victim, "rb") as f:
            before = f.read()
        sym_png = os.path.join(rt, "link.png")
        os.symlink(png_victim, sym_png)
        r_shot_sym = sock_call(sock, "shot", sym_png)
        r_uishot_sym = sock_call(sock, "ui-shot", sym_png)
        with open(png_victim, "rb") as f:
            after = f.read()
        check(
            "CWE-59: shot & ui-shot refuse symlink targets",
            r_shot_sym.get("ok") is False and r_uishot_sym.get("ok") is False and after == before,
            (r_shot_sym, r_uishot_sym),
        )
    finally:
        stop_unit()
        launch.reap(launcher)
        shutil.rmtree(tmp, ignore_errors=True)

    print(f"\nSUMMARY: {passed}/{passed + failed} passed")
    return 0 if failed == 0 else 1

if __name__ == "__main__":
    sys.exit(main())
