#!/usr/bin/env python3
"""prod6 test, priority 1: whole-browser abort when a web process that has not finished
connecting is ended ("Connection: failed to receive credentials ... read zero bytes",
tester 4 at 11:06:04; prod4 core 529003).

How it provokes the window on purpose: a "slow starter" thread stops (SIGSTOP) every new
WebKitWebProcess in this test's own unit for SLOW_MS (default 1500) at a random age
between 0 and STOP_MAX_MS (default 900) ms, then lets it go on (SIGCONT): sometimes
before it connects, sometimes while WebKit is still opening its other links to it. That is what a starting process looks like under
memory pressure: it exists, but has not yet sent WebKit its credentials. Meanwhile two
clients send bursts of 6-10 `tab N` with no pause over N_TABS asleep tabs (hidden tabs
sleep at once: LITE_FREEZE_MB=1, LITE_GRACE_MS=300). Any kill of such a process by lite
(sleep, "killed leftovers", supersede, close) makes WebKit's UI process abort.

Signals go only to processes inside this test's own unit (found through its cgroup,
started by the lite this test started), by PID.

Runs ROUNDS rounds (default 3) of RUN_S seconds (default 60) each, a new lite per round
when one aborted. Settings under test come from the environment (e.g.
LITE_WAKE_GRACE_MS=0). Counts aborts per 1,000 burst commands.

usage: LITE_BIN=... LITECTL=... python3 test_prod6_abort.py OUT.json
"""
import json, os, random, signal, socket, subprocess, sys, threading, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
C = Checks('prod6_abort')
p6srv.serve()
N_TABS = int(os.environ.get('N_TABS', '14'))
RUN_S = int(os.environ.get('RUN_S', '60'))
ROUNDS = int(os.environ.get('ROUNDS', '3'))
SLOW_MS = int(os.environ.get('SLOW_MS', '1500'))
STOP_MAX_MS = int(os.environ.get('STOP_MAX_MS', '900'))
ENV = {'LITE_FREEZE_MB': '1', 'LITE_GRACE_MS': '300'}
# DEFAULTS=1: lite's own settings (no forced freezing/sleeping), as a person would run it.
if os.environ.get('DEFAULTS') == '1':
    ENV = {}


def raw(sock, cmd, args=(), timeout=30):
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(timeout)
    try:
        s.connect(sock)
        s.sendall((json.dumps({'cmd': cmd, 'args': [str(a) for a in args]}) + '\n').encode())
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


def unit_info(unit):
    g = lambda p: subprocess.run(['systemctl', '--user', 'show', '-p', p, '--value', unit], capture_output=True, text=True).stdout.strip()
    return g('MainPID'), g('ActiveState')


def web_pids(cg):
    """WebKitWebProcess pids in the unit's tab cgroups (procfs comm), with their age in ms."""
    out = []
    tick = os.sysconf('SC_CLK_TCK')
    up = float(open('/proc/uptime').read().split()[0])
    for d, _, _ in os.walk(cg):
        try:
            ps = open(d + '/cgroup.procs').read().split()
        except OSError:
            continue
        for p in ps:
            try:
                if not open(f'/proc/{p}/comm').read().startswith('WebKitWebProc'):
                    continue
                st = open(f'/proc/{p}/stat').read().rsplit(')', 1)[1].split()
                age = (up - int(st[19]) / tick) * 1000
                out.append((int(p), age))
            except (OSError, IndexError, ValueError):
                pass
    return out


def slow_starter(l, stop, stats):
    """Stop each new web process for SLOW_MS, then continue it (by PID, own unit only)."""
    seen = set()
    held = {}
    want = {}  # pid -> the age (ms) at which it is stopped: random in 0..STOP_MAX_MS
    rnd = random.Random(7)
    while not stop.is_set():
        now = time.time()
        for p, age in web_pids(l.cgroup):
            if p in seen:
                continue
            if p not in want:
                if age > STOP_MAX_MS + 300:
                    seen.add(p)  # older than the test's window (there before): left alone
                    continue
                want[p] = rnd.uniform(0, STOP_MAX_MS)
            if age >= want[p]:
                seen.add(p)
                try:
                    os.kill(p, signal.SIGSTOP)
                    held[p] = now
                    stats['stopped'] += 1
                except OSError:
                    pass
        for p, t0 in list(held.items()):
            if now - t0 >= SLOW_MS / 1000:
                try:
                    os.kill(p, signal.SIGCONT)
                except OSError:
                    pass
                del held[p]
        time.sleep(0.002)
    for p in held:
        try:
            os.kill(p, signal.SIGCONT)
        except OSError:
            pass


def one_round(k):
    l = T.Lite(f'abort{k}', ['about:blank'], env=ENV)
    pid0 = l.pid
    ids = []
    for i in range(N_TABS):
        r = raw(l.sock, 'open', [p6srv.url(2 + i % 8, f'/heavy?n={k}-{i}')])
        if r and r.get('tab'):
            ids.append(r['tab'])
        time.sleep(0.35)
    time.sleep(4)
    t = raw(l.sock, 'tabs') or {}
    stats = {'stopped': 0, 'burst_cmds': 0, 'replies_none': 0}
    stop = threading.Event()
    th = threading.Thread(target=slow_starter, args=(l, stop, stats), daemon=True)
    if SLOW_MS > 0:  # SLOW_MS=0: no stopped processes (the soak, default-like load)
        th.start()
    end = time.time() + RUN_S
    died = [None]

    def client(seed):
        rnd = random.Random(seed)
        while time.time() < end and died[0] is None:
            for _ in range(rnd.randint(6, 10)):
                r = raw(l.sock, 'tab', [rnd.choice(ids)], timeout=25)
                stats['burst_cmds'] += 1
                if r is None:
                    stats['replies_none'] += 1
                elif r.get('drawn') is False:
                    stats['drawn_false'] = stats.get('drawn_false', 0) + 1
                if died[0] is not None:
                    return
            time.sleep(rnd.uniform(0.2, 1.0))

    def pairs(seed):
        # Wake an asleep tab, then leave it for an awake one after a short while, with
        # quiet in between: the woken tab is put back to sleep (and its cgroup cleared)
        # while nothing else is starting, so lite's leftover clean-up runs in full.
        rnd = random.Random(seed)
        while time.time() < end and died[0] is None:
            a, b = rnd.sample(ids, 2)
            raw(l.sock, 'tab', [a], timeout=25)
            time.sleep(rnd.uniform(0.0, 1.2))
            raw(l.sock, 'tab', [b], timeout=25)
            stats['burst_cmds'] += 2
            time.sleep(rnd.uniform(1.0, 2.5))

    extra = []

    def mixed(seed):
        # Mixed loads beside the bursts: new tabs, loads in the shown tab, closes of tabs
        # this client opened, reloads (MIX=1).
        rnd = random.Random(seed)
        while time.time() < end and died[0] is None:
            x = rnd.random()
            if x < 0.3:
                r = raw(l.sock, 'open', [p6srv.url(2 + rnd.randrange(8), f'/heavy?n=m{rnd.randrange(999)}')])
                if r and r.get('tab'):
                    extra.append(r['tab'])
            elif x < 0.5 and extra:
                raw(l.sock, 'close', [extra.pop(rnd.randrange(len(extra)))])
            elif x < 0.8:
                raw(l.sock, 'go', [p6srv.url(2 + rnd.randrange(8), f'/plain?n=g{rnd.randrange(999)}')], timeout=25)
            else:
                raw(l.sock, 'reload', [], timeout=25)
            stats['mixed_cmds'] = stats.get('mixed_cmds', 0) + 1
            time.sleep(rnd.uniform(1.0, 3.0))

    def swap(seed):
        # Cross-site loads, then switch away at once: the load starts a new web process
        # (process swap) while the tab's view is still connected to its old one, and the
        # hidden tab is put to sleep while that new process may still be starting
        # (tester 4: "cross-site to imdb.com - process may have swapped").
        rnd = random.Random(seed)
        while time.time() < end and died[0] is None:
            a, b = rnd.sample(ids, 2)
            raw(l.sock, 'tab', [a], timeout=25)
            raw(l.sock, 'go', [p6srv.url(2 + rnd.randrange(8), f'/heavy?n=s{rnd.randrange(999)}')], timeout=25)
            time.sleep(rnd.uniform(0.0, 0.3))
            raw(l.sock, 'tab', [b], timeout=25)
            stats['burst_cmds'] += 3
            time.sleep(rnd.uniform(0.2, 1.5))

    pat = os.environ.get('PATTERN', 'both')
    cs = []
    if 'swap' in pat:
        cs += [threading.Thread(target=swap, args=(k * 10 + 3,), daemon=True)]
    if pat == 'swap+bursts':
        pat = 'bursts'
    if os.environ.get('MIX') == '1':
        cs += [threading.Thread(target=mixed, args=(k * 10 + 7,), daemon=True)]
    if pat in ('both', 'bursts'):
        cs += [threading.Thread(target=client, args=(k * 10 + j,), daemon=True) for j in range(2)]
    if pat in ('both', 'pairs'):
        cs += [threading.Thread(target=pairs, args=(k * 10 + 5,), daemon=True)]
    for c in cs:
        c.start()
    while time.time() < end:
        pid, state = unit_info(l.unit)
        if state != 'active' or pid != str(pid0):
            died[0] = round(RUN_S - (end - time.time()), 1)
            break
        time.sleep(0.5)
    for c in cs:
        c.join(30)
    stop.set()
    if th.is_alive():
        th.join(5)
    # Drawing stalls and auto-restarts (asked for in the soak).
    tabs_end = raw(l.sock, 'tabs') or {}
    stats['tabs_at_end'] = tabs_end.get('total', len(tabs_end.get('tabs', [])))
    pid, state = unit_info(l.unit)
    alive = state == 'active' and pid == str(pid0) and died[0] is None
    l.stop()
    log = open(os.path.join(T.RUN, f'abort{k}.log'), errors='replace').read()
    cred = log.count('failed to receive credentials')
    stats['gate_deferrals'] = log.count('not fully started') + log.count('sleep deferred')
    stats['restarts'] = log.count('restarting it in a new process')
    stats['wakes_skipped'] = log.count('wake skipped')
    lines = [x for x in log.splitlines() if 'failed to receive' in x or 'superseded' in x][-3:]
    print(f'round {k}: tabs {len(ids)} asleep at start {t.get("counts")}, stopped procs {stats["stopped"]}, burst cmds {stats["burst_cmds"]}, '
          f'alive {alive} (died at {died[0]} s), credentials errors {cred}, no reply {stats["replies_none"]}', flush=True)
    return {'round': k, 'alive': alive, 'died_at_s': died[0], 'cred_errors': cred, **stats, 'last_lines': lines}


rows = []
for k in range(ROUNDS):
    T.ramguard()
    rows.append(one_round(k))
cmds = sum(r['burst_cmds'] for r in rows)
aborts = sum(0 if r['alive'] else 1 for r in rows)
per_k = round(aborts * 1000 / cmds, 2) if cmds else None
print(f'aborts {aborts} in {cmds} burst commands: {per_k} per 1000', flush=True)
for r in rows:
    C.check(f'round {r["round"]}: browser kept running through bursts while new web processes start slowly ({r["burst_cmds"]} cmds, {r["stopped"]} slow starts)',
            r['alive'] and r['cred_errors'] == 0, r)
out = C.done()
out['aborts'] = aborts
out['burst_cmds'] = cmds
out['aborts_per_1000'] = per_k
out['settings'] = {k: v for k, v in os.environ.items() if k.startswith('LITE_') and k not in ('LITE_TEST_UNIT_PREFIX',)}
json.dump(out, open(OUT, 'w'), indent=1)
