#!/usr/bin/env python3
"""Integration checks for opening local files in Lite.

Verifies:
1. CLI startup opens a local HTML path with spaces and `#` cleanly (even with LITE_ALLOW_FILE=off).
2. Address bar accepts a raw absolute path (/tmp/.../page2.html) and loads file:///...
3. Address bar normalises malformed 2-slash file://tmp/.../page2.html to file:///tmp/.../page2.html.
4. Address bar accepts a local .mp4 path without any DNS "Error resolving" error.
5. Security boundary: agent `litectl open /etc/hostname` and `litectl look /etc/hostname`
   remain refused when LITE_ALLOW_FILE=off (and file contents are never leaked).

Uses LITE_BIN / LITECTL env vars (default target/release next to repo root).
"""
import json, os, shutil, socket, subprocess as sp, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import launch  # noqa: E402

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LITE_BIN = os.environ.get("LITE_BIN", os.path.join(REPO_ROOT, "target/release/lite"))
LITECTL = os.environ.get("LITECTL", os.path.join(REPO_ROOT, "target/release/litectl"))
UNIT = "lite-localfiles-test"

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
    req = {"cmd": cmd, "args": list(args)}
    s.sendall((json.dumps(req) + "\n").encode())
    buf = b""
    while b"\n" not in buf:
        chunk = s.recv(65536)
        if not chunk:
            break
        buf += chunk
    s.close()
    return json.loads(buf.decode())

def wait_for_sock(sock_path, timeout=15):
    end = time.time() + timeout
    while time.time() < end:
        if os.path.exists(sock_path):
            try:
                r = sock_call(sock_path, "tabs")
                if r.get("ok"):
                    return True
            except Exception:
                pass
        time.sleep(0.2)
    return False

def wait_tab(sock_path, pred, timeout=10):
    end = time.time() + timeout
    last = ({}, "")
    while time.time() < end:
        t = (sock_call(sock_path, "tabs").get("tabs") or [{}])[0]
        addr = sock_call(sock_path, "ui-addr").get("text", "")
        last = (t, addr)
        if t and pred(t, addr):
            return t, addr
        time.sleep(0.25)
    return last

def make_mp4(path):
    if shutil.which("ffmpeg"):
        r = sp.run(
            [
                "ffmpeg", "-y", "-f", "lavfi", "-i", "color=c=0x0d1016:s=160x90:d=0.4",
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart", path,
            ],
            stdout=sp.DEVNULL, stderr=sp.DEVNULL,
        )
        if r.returncode == 0 and os.path.exists(path):
            return True
    open(path, "wb").write(b"\x00\x00\x00\x18ftypmp42" + b"\x00" * 1024)
    return False

def run_litectl(env, *args):
    r = sp.run([LITECTL, *args], env=env, capture_output=True, text=True, timeout=20)
    return r.returncode, (r.stdout + r.stderr)

def main():
    tmp = tempfile.mkdtemp(prefix="lite-localfiles-")
    rt, prof, dl = os.path.join(tmp, "rt"), os.path.join(tmp, "prof"), os.path.join(tmp, "dl")
    for d in (rt, prof, dl):
        os.makedirs(d, exist_ok=True)
    sock = os.path.join(rt, "ctl.sock")

    page1 = os.path.join(tmp, "hello local #1.html")
    page2 = os.path.join(tmp, "page2.html")
    mp4 = os.path.join(tmp, "demo clip.mp4")
    open(page1, "w", encoding="utf-8").write(
        "<!doctype html><meta charset=utf-8><title>Local One</title><h1>Local file loaded</h1>"
    )
    open(page2, "w", encoding="utf-8").write(
        "<!doctype html><meta charset=utf-8><title>Local Two</title><h1>Second local file</h1>"
    )
    real_mp4 = make_mp4(mp4)

    env = dict(os.environ)
    env.update(
        LITE_RUNTIME_DIR=rt,
        LITE_PROFILE=prof,
        LITE_DOWNLOAD_DIR=dl,
        LITE_ALLOW_FILE="off",
        LITE_HOME="on",
    )
    stop_unit()
    launcher = None
    try:
        # 1. CLI startup with raw path containing spaces and '#'.
        launcher = launch.start(UNIT, [
            "--setenv=WAYLAND_DISPLAY=" + env.get("WAYLAND_DISPLAY", ""),
            "--setenv=GDK_BACKEND=" + env.get("GDK_BACKEND", "wayland"),
            "--setenv=XDG_RUNTIME_DIR=" + env.get("XDG_RUNTIME_DIR", ""),
            "--setenv=LITE_RUNTIME_DIR=" + rt,
            "--setenv=LITE_PROFILE=" + prof,
            "--setenv=LITE_DOWNLOAD_DIR=" + dl,
            "--setenv=LITE_ALLOW_FILE=off",
            "--setenv=LITE_HOME=on",
        ], [LITE_BIN, page1])
        ok = wait_for_sock(sock)
        check("lite started on hidden display", ok, sock)
        if not ok:
            return 1

        t1, u1 = wait_tab(sock, lambda t, u: t.get("title") == "Local One")
        check(
            "1: CLI raw path with space and '#' loads cleanly",
            t1.get("title") == "Local One" and u1.startswith("file:///") and "%231.html" in u1,
            (t1, u1),
        )

        # 2. Address bar raw absolute path.
        sock_call(sock, "ui-type", page2)
        sock_call(sock, "ui-key", "Return")
        t2, u2 = wait_tab(sock, lambda t, u: t.get("title") == "Local Two")
        check(
            "2: address bar raw absolute path loads cleanly",
            t2.get("title") == "Local Two" and u2.startswith("file:///"),
            (t2, u2),
        )

        # 3. Address bar malformed 2-slash file://tmp/... typo.
        sock_call(sock, "ui-type", page1)
        sock_call(sock, "ui-key", "Return")
        wait_tab(sock, lambda t, u: t.get("title") == "Local One")

        malformed = "file://" + page2.lstrip("/")
        sock_call(sock, "ui-type", malformed)
        sock_call(sock, "ui-key", "Return")
        t3, u3 = wait_tab(sock, lambda t, u: t.get("title") == "Local Two")
        check(
            "3: address bar normalises 2-slash file:// typo",
            t3.get("title") == "Local Two" and u3.startswith("file:///"),
            (malformed, t3, u3),
        )

        # 4. Address bar local .mp4 file with space in name (must actually decode frames!).
        sock_call(sock, "ui-type", mp4)
        sock_call(sock, "ui-key", "Return")
        t4, u4 = wait_tab(sock, lambda t, u: t.get("title") == "demo clip.mp4" and "demo%20clip.mp4" in u)
        # Wait for the video element to decode at least one frame.
        media_status = ""
        end = time.time() + 10
        while time.time() < end:
            res = sock_call(sock, "query", "#lite-media-status", "--attrs")
            txt = json.dumps(res)
            if res.get("ok") and "ready " in txt:
                media_status = txt
                break
            time.sleep(0.25)
        check(
            f"4: address bar local .mp4 ({'real' if real_mp4 else 'stub'}) plays with file:/// URI and decoded video",
            t4.get("title") == "demo clip.mp4"
            and u4.startswith("file:///")
            and "demo%20clip.mp4" in u4
            and (not real_mp4 or "ready 160x90" in media_status),
            (t4, u4, media_status),
        )

        # 5. Security boundary: agent litectl open/look of /etc/hostname is still refused.
        host = open("/etc/hostname").read().strip()
        rc_o, out_o = run_litectl(env, "open", "/etc/hostname")
        check(
            "5a: agent litectl open /etc/hostname is refused when LITE_ALLOW_FILE=off",
            rc_o == 1 and (not host or host not in out_o),
            (rc_o, out_o[:250]),
        )
        rc_l, out_l = run_litectl(env, "look", "/etc/hostname")
        check(
            "5b: agent litectl look /etc/hostname is refused when LITE_ALLOW_FILE=off",
            rc_l == 1 and (not host or host not in out_l),
            (rc_l, out_l[:250]),
        )
    finally:
        stop_unit()
        launch.reap(launcher)
        shutil.rmtree(tmp, ignore_errors=True)

    print(f"\nSUMMARY: {passed}/{passed + failed} passed")
    return 0 if failed == 0 else 1

if __name__ == "__main__":
    sys.exit(main())
