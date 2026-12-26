#!/usr/bin/env python3
"""prod9 test, tester 6 item 1: a page process dying while lite's freeze check is pinging
tabs (ping -> recheck -> freeze_checked) must never take the browser down.

Tester 6 saw lite itself abort (core 606867, panic_cannot_unwind in the
evaluate_javascript trampoline of App::ping, closure chain recheck/freeze_checked), 5 s
after a WebKitWebProcess died. This test opens N_TABS tabs on separate local sites, then
ROUNDS times: switch tabs (the tab left behind is frozen with a ping check), and after a
random 0-900 ms SIGKILLs the web process of one or two other awake tabs (only processes
in this test's own unit's cgroup, by PID), so pings and rechecks are in flight when a
process goes. Then it reloads crashed tabs now and then so there is always something to
kill.

 1 the browser is still running at the end (no abort of lite itself)
 2 no core of the lite binary from this unit
Reported: kills, rounds, panics caught in callbacks (lite's log: "caught in callback").
usage: LITE_BIN=... LITECTL=... python3 test_prod9_abort.py OUT.json   env ROUNDS (150)
"""
import json, os, random, re, signal, subprocess, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
ROUNDS = int(os.environ.get('ROUNDS', '150'))
N_TABS = int(os.environ.get('N_TABS', '7'))
C = Checks('prod9_abort')
p6srv.serve()
rnd = random.Random(int(os.environ.get('SEED', '9')))
l = T.Lite('abort9', ['about:blank'], env={'LITE_LOG_TIME': 'on'})
t0 = time.time()
kills = 0


def web_pids(tab):
    d = os.path.join(l.cgroup, f't{tab}')
    out = l.page_pids(tab) if sys.platform == 'darwin' else []
    try:
        for p in open(d + '/cgroup.procs').read().split():
            try:
                if open(f'/proc/{p}/comm').read().startswith('WebKitWebProces'):
                    out.append(int(p))
            except OSError:
                pass
    except OSError:
        pass
    return out


noreply = []


def ctl(*a):
    """l.ctl with a time-out counted, not raised (a hang is reported, the run goes on)."""
    try:
        return l.ctl(*a, timeout=20)
    except OSError as e:
        noreply.append((round(time.time() - t0, 1), a, type(e).__name__))
        if len(noreply) == 1:
            # What lite's threads wait on (no ptrace needed).
            info = []
            for tdir in sorted(os.listdir(f'/proc/{l.pid}/task')):
                try:
                    comm = open(f'/proc/{l.pid}/task/{tdir}/comm').read().strip()
                    wch = open(f'/proc/{l.pid}/task/{tdir}/wchan').read().strip()
                    st = open(f'/proc/{l.pid}/task/{tdir}/stat').read().split(')')[1].split()[0]
                    info.append(f'{tdir} {comm} {st} {wch}')
                except OSError:
                    pass
            HANG.extend(info)
            if os.environ.get('DUMP') == '1':
                os.kill(l.pid, signal.SIGABRT)  # our own lite, by PID: a core with its stack
        return None


HANG = []


def tabs():
    r = ctl('tabs') or {}
    return r.get('tabs', [])


try:
    for i in range(N_TABS):
        ctl('open', p6srv.url(2 + i % 8, f'/heavy?n=a{i}'))
        time.sleep(0.8)
    time.sleep(3)
    for r in range(ROUNDS):
        if T.unit_state(l.unit) != 'active':
            break
        ts = tabs()
        ids = [t['id'] for t in ts]
        if not ids:
            break
        to = rnd.choice(ids)
        ctl('tab', to)  # the tab left behind gets frozen with a ping check
        time.sleep(rnd.uniform(0.0, 0.9))
        awake = [t['id'] for t in ts if t.get('state') == 'awake' and t['id'] != to]
        for victim in rnd.sample(awake, min(len(awake), rnd.choice([1, 1, 2]))):
            for p in web_pids(victim):
                try:
                    os.kill(p, signal.SIGKILL)  # our own unit's web process, by PID
                    kills += 1
                except OSError:
                    pass
        time.sleep(rnd.uniform(0.0, 0.6))
        if r % 5 == 4:
            for t in tabs():
                if t.get('state') == 'crashed':
                    ctl('reload', t['id'])
            time.sleep(1.0)
    time.sleep(3)
    alive = T.unit_state(l.unit) == 'active'
    C.check('1 the browser is still running at the end', alive, T.unit_state(l.unit))
    since = time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(t0))
    cores = subprocess.run(['coredumpctl', 'list', '--no-pager', '--no-legend', '--since', since],
                           capture_output=True, text=True).stdout
    mine = [ln for ln in cores.splitlines() if ln.split() and ln.split()[-2:-1] and 'lite' in ln and 'WebKit' not in ln]
    # Only cores of this unit: check each candidate's control group.
    own = []
    for ln in mine:
        pid = ln.split()[4] if len(ln.split()) > 4 else ''
        info = subprocess.run(['coredumpctl', 'info', pid, '--no-pager'], capture_output=True, text=True).stdout
        if l.unit in info:
            own.append(ln.strip())
    C.check('2 no core of lite itself from this unit', not own, own)
    C.check('3 every command answered within 20 s (lite never stuck)', not noreply and r + 1 == ROUNDS, (r + 1, noreply[:3], HANG[:3]))
finally:
    try:
        l.stop()
    except Exception:
        pass
log = open(os.path.join(T.RUN, 'abort9.log'), errors='replace').read()
caught = re.findall(r'caught in callback[^\n]*|internal error in[^\n]*', log)
print('rounds', r + 1, 'kills', kills, 'caught', len(caught), 'no reply', len(noreply), noreply[:5])
for h in HANG[:40]:
    print('  thread', h)
for c in caught[:10]:
    print('  ', c[:300])
out = C.done()
out.update(hang_threads=HANG, noreply=noreply[:20], kills=kills, rounds=r + 1, caught=caught[:20])
json.dump(out, open(OUT, 'w'), indent=1)
