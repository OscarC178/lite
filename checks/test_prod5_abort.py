#!/usr/bin/env python3
"""prod5 test, fault 1 (whole-browser abort, core 759422).

Cause found in the core: "failed printing to stderr: Broken pipe (os error 32)". lite
was started by run.sh under `timeout 60`; when the reader of its output went away, the
next log line (eprintln!) panicked inside the GLib inbox callback, and a panic there
cannot unwind: SIGABRT.

Part A reproduces it: run.sh is started with its output on a pipe, the pipe's read end
is closed, then commands that make lite write log lines are sent. prod4 aborts; prod5
must keep running (same main PID, unit active).
Part B: a panic inside the command handler (test-only `test-panic`, LITE_TEST_PANIC=on)
gives `error: internal ...` and the browser keeps running (prod4: no such guard).
Part C: hammer the control socket for HAMMER_S seconds (default 150): clients that
disconnect mid-command, commands pinned to tabs being closed, concurrent clients,
tab switches, closes during waits. Counts browser aborts (main PID changes / unit not
active / coredumps of this unit): 0 wanted.

usage: LITE_BIN=... LITECTL=... python3 test_prod5_abort.py OUT.json
Local pages only.
"""
import json, os, random, socket, subprocess, sys, threading, time
from common import *  # noqa: F401,F403
import p5srv

OUT = sys.argv[1]
C = Checks('prod5_abort')
p5srv.serve()
S = p5srv.A
HAMMER_S = int(os.environ.get('HAMMER_S', '150'))


def unit_pid(unit):
    return subprocess.run(['systemctl', '--user', 'show', '-p', 'MainPID', '--value', unit], capture_output=True, text=True).stdout.strip()


def unit_active(unit):
    return subprocess.run(['systemctl', '--user', 'is-active', unit], capture_output=True, text=True).stdout.strip()


def raw(sock, cmd, args=(), pin=None, close_after=None, timeout=30):
    """One raw socket request. close_after: seconds after sending to hang up (no read)."""
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(timeout)
    try:
        s.connect(sock)
        m = {'cmd': cmd, 'args': [str(a) for a in args]}
        if pin is not None:
            m['pin'] = pin
            m['client'] = f'{os.getpid()}-hammer'
        s.sendall((json.dumps(m) + '\n').encode())
        if close_after is not None:
            time.sleep(close_after)
            return None
        buf = b''
        while not buf.endswith(b'\n'):
            d = s.recv(65536)
            if not d:
                break
            buf += d
        return json.loads(buf) if buf else None
    except (OSError, ValueError):
        return None
    finally:
        s.close()


# ---------------------------------------------------------------- Part A: broken pipe
bin_ = os.environ.get('LITE_BIN', os.path.join(APP, 'target/release/lite'))
unit = f'lite-p5-pipe-{int(time.time())}'
rt = os.path.join(T.RUN, 'rt-p5pipe')
os.makedirs(rt, exist_ok=True)
prof = os.path.join(T.RUN, f'profile-p5pipe-{int(time.time())}')
T.ramguard()
env = dict(os.environ, LITE_UNIT=unit, LITE_RUNTIME_DIR=rt, LITE_PROFILE=prof, LITE_BIN=bin_)
p = subprocess.Popen([os.path.join(APP, 'run.sh'), 'about:blank'], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
sock = os.path.join(rt, 'ctl.sock')
end = time.time() + 20
while time.time() < end and not (raw(sock, 'tabs') or {}).get('ok'):
    time.sleep(0.3)
pid0 = unit_pid(unit)
p.stdout.close()          # the reader goes away, as when `timeout` ended the starter
time.sleep(0.5)
try:
    for i in range(3):
        raw(sock, 'open', [f'{S}/p/plain.html?i={i}'])   # each new tab writes log lines
        time.sleep(1.5)
    time.sleep(3)
    alive = unit_active(unit) == 'active' and unit_pid(unit) == pid0
    C.check('A: output pipe closed, then 3 opens: the browser is still running (same main PID)', alive,
            f'active={unit_active(unit)} pid {pid0} -> {unit_pid(unit)}')
    r = raw(sock, 'tabs')
    C.check('A: ... and still answers', bool(r and r.get('ok')), str(r)[:200])
finally:
    raw(sock, 'quit')
    time.sleep(2)
    if unit_active(unit) in ('active', 'activating', 'deactivating'):
        subprocess.run(['systemctl', '--user', 'stop', unit])
    try:
        p.wait(10)
    except subprocess.TimeoutExpired:
        p.kill()   # our own systemd-run client, by its PID

# ---------------------------------------------------------- Part B and C: one browser
l = T.Lite('p5abort', ['about:blank'], env={'LITE_TEST_PANIC': 'on'})
try:
    pid0 = str(l.pid)
    r = raw(l.sock, 'test-panic')
    C.check('B: a panic inside a command gives an error reply naming an internal error',
            bool(r) and r.get('ok') is False and 'internal' in (r.get('error') or ''), str(r)[:300])
    time.sleep(1)
    C.check('B: ... and the browser keeps running (same main PID, answers)',
            unit_pid(l.unit) == pid0 and bool((raw(l.sock, 'tabs') or {}).get('ok')), unit_pid(l.unit))
    rl = raw(l.sock, 'log') or {}
    C.check('B: ... and lite\'s log names the caught error', 'internal error caught' in json.dumps(rl), json.dumps(rl)[-300:])

    # Part C: the hammer.
    for i in range(3):
        raw(l.sock, 'open', [f'{S}/p/plain.html?h={i}'])
        time.sleep(1)
    stop = threading.Event()
    counts = {'req': 0, 'none': 0}
    lock = threading.Lock()

    def ids():
        r = raw(l.sock, 'tabs') or {}
        return [t.get('id') for t in r.get('tabs', []) if isinstance(t, dict) and t.get('id')]

    def worker(kind, seed):
        rnd = random.Random(seed)
        while not stop.is_set():
            tabs = ids() or [1]
            t = rnd.choice(tabs)
            if kind == 'hangup':        # clients that vanish mid-command
                cmd = rnd.choice(['snapshot', 'read', 'look', 'find', 'wait'])
                args = {'look': ['--limit', '800'], 'find': ['Plain'], 'wait': ['never-here', '--timeout', '3']}.get(cmd, [])
                r = raw(l.sock, cmd, args, close_after=rnd.random() * 0.4)
            elif kind == 'pinned':      # commands pinned to tabs that may be closed / stale
                pin = rnd.choice(tabs + [9999, t + 50])
                cmd = rnd.choice(['read', 'click', 'snapshot', 'go', 'find'])
                args = {'click': ['Nothing here'], 'go': [f'{S}/slow?s=1'], 'find': ['page']}.get(cmd, [])
                r = raw(l.sock, cmd, args, pin=pin, timeout=40)
            elif kind == 'tabs':        # open, switch, close
                c = rnd.random()
                if c < 0.35 and len(tabs) < 8:
                    r = raw(l.sock, 'open', [rnd.choice([f'{S}/p/plain.html', f'{S}/slow?s=2', f'{S}/p/late.html'])])
                elif c < 0.7:
                    r = raw(l.sock, 'tab', [t], timeout=40)
                elif len(tabs) > 2:
                    r = raw(l.sock, 'close', [t])
                else:
                    r = raw(l.sock, 'tabs')
            else:                       # concurrent litectl looks and waits
                try:
                    rc, out = ct(l, rnd.choice(['look', 'read']), *([f'{S}/p/mark.html?n={rnd.randint(1, 99)}', 'wait Ready'] if rnd.random() < 0.5 else []), timeout=90)
                    r = {'rc': rc}
                except subprocess.TimeoutExpired:
                    r = None
            with lock:
                counts['req'] += 1
                if r is None and kind not in ('hangup',):
                    counts['none'] += 1
            time.sleep(rnd.random() * 0.2)

    th = [threading.Thread(target=worker, args=(k, i), daemon=True)
          for i, k in enumerate(['hangup', 'hangup', 'pinned', 'pinned', 'tabs', 'litectl'])]
    t0 = time.time()
    for x in th:
        x.start()
    aborts = 0
    seen_pid = pid0
    while time.time() - t0 < HAMMER_S:
        time.sleep(2)
        now = unit_pid(l.unit)
        if unit_active(l.unit) != 'active' or now != seen_pid:
            aborts += 1
            seen_pid = now
            break
    stop.set()
    for x in th:
        x.join(100)
    cores = subprocess.run(['coredumpctl', 'list', '--no-pager', '--since', f'@{int(t0)}'], capture_output=True, text=True).stdout
    mine = [c for c in cores.splitlines() if str(pid0) in c]
    C.check(f'C: {HAMMER_S} s of hang-ups, stale pins, closes and concurrent clients: 0 browser aborts',
            aborts == 0 and not mine, f'aborts {aborts}, cores {mine}, requests {counts}')
    C.check('C: ... and lite answers afterwards', bool((raw(l.sock, 'tabs') or {}).get('ok')), counts)
    print('hammer counts', counts, flush=True)
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
