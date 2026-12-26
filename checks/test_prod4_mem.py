#!/usr/bin/env python3
"""prod4 test, fault 1 (memory): wake throttling in a burst of tab switches (1a) and the
crashed-tab note in the next reply (1e). Local pages only; no memory is exhausted.

usage: LITE_BIN=... LITECTL=... python3 test_prod4_mem.py OUT.json
 1a. LITE_PRESSURE_PCT=1 (any use counts as memory pressure, as at the cap): 7 hidden
     tabs are left to fall asleep, then 6 `tab N` switches are sent 150 ms apart without
     waiting (the tester's burst). Awake tabs are counted every 0.25 s for 6 s after.
     prod3 slept one hidden tab per 2 s pass (and none while a tab was being placed), so
     the woken tabs stayed awake; prod4 puts every hidden tab woken by a switch and not
     used back to sleep at once, and drops queued wakes a later switch made unwanted.
 1e. One tab's web process is killed (SIGKILL to a PID inside this test's own unit);
     the next command's reply carries `note: tab N crashed (...); reload N`.
"""
import json, os, signal, sys, threading, time
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
C = Checks('prod4_mem')
serve()


def tabs(l):
    return [t for t in l.ctl('tabs', '--long').get('tabs', []) if isinstance(t, dict)]


l = T.Lite('p4mem1', ['about:blank'], env={'LITE_PRESSURE_PCT': '1', 'LITE_PRESSURE_HARD_PCT': '99',
                                         # The wake throttle itself; the default 0.6 s grace
                                         # (LITE_WAKE_GRACE_MS) keeps a just-connected
                                         # process alive that long (timeline in DEVELOPING.md).
                                         'LITE_WAKE_GRACE_MS': '0'})
try:
    pages = ['article5', 'article6', 'article7', 'article8', 'article9', 'article10', 'big6']
    for p in pages:
        l.ctl('open', f'{A}/{p}.html')
        time.sleep(0.8)
    # Wait until the hidden ones are asleep (prod3 sleeps one per pass).
    for _ in range(60):
        ts = tabs(l)
        if sum(t.get('state') == 'asleep' for t in ts) >= 6:
            break
        time.sleep(1)
    ts = tabs(l)
    asleep = [t['id'] for t in ts if t.get('state') == 'asleep']
    C.check('1a set-up: 6 or more hidden tabs asleep before the burst', len(asleep) >= 6, [(t['id'], t['state']) for t in ts])
    burst = asleep[:6]
    th = []
    for i in burst:
        t = threading.Thread(target=lambda i=i: l.ctl('tab', i, timeout=40), daemon=True)
        t.start()
        th.append(t)
        time.sleep(0.15)
    peak, seen = 0, []
    t0 = time.time()
    while time.time() - t0 < 6:
        ts = tabs(l)
        aw = sum(t.get('state') == 'awake' for t in ts)
        seen.append(aw)
        peak = max(peak, aw)
        time.sleep(0.25)
    end = seen[-1] if seen else 99
    C.check('1a during a burst of 6 switches under pressure, never more than 3 tabs awake (peak; post-connect grace 0)', peak <= 3, seen)
    C.check('1a ... and at most 3 awake 6 s later', end <= 3, seen)
    C.check('1a ... and the shown tab is the last one asked for, awake', any(t.get('vis') and t['id'] == burst[-1] and t.get('state') == 'awake' for t in tabs(l)),
            [(t['id'], t['state'], t.get('vis')) for t in tabs(l)])
finally:
    l.stop()

l = T.Lite('p4mem2', ['about:blank'])
try:
    l.ctl('open', f'{A}/article5.html')
    time.sleep(2)
    l.ctl('open', f'{A}/article6.html')
    time.sleep(2)
    ts = tabs(l)
    hidden = [t for t in ts if not t.get('vis') and t.get('state') in ('awake', 'frozen')]
    victim = hidden[-1]['id'] if hidden else None
    pids = []
    if victim:
        d = os.path.join(l.cgroup, f't{victim}')
        try:
            pids = [int(x) for x in open(os.path.join(d, 'cgroup.procs')).read().split()]
        except OSError:
            pids = []
    # Only the web process (WebKitWebProcess) of that tab, a PID inside our own unit.
    killed = []
    for p in pids:
        try:
            if 'WebKitWebProcess' in open(f'/proc/{p}/cmdline').read():
                os.kill(p, signal.SIGKILL)
                killed.append(p)
        except OSError:
            pass
    time.sleep(2)
    rc, out = ct(l, 'tabs')
    C.check(f'1e after tab {victim}\'s web process ended, the next reply says note: tab {victim} crashed ...; reload {victim}',
            killed and f'tab {victim} crashed' in out and f'reload {victim}' in out, (killed, out[:400]))
    rc, out = ct(l, 'tabs')
    C.check('1e ... once only', f'tab {victim} crashed (' not in out, out[:300])
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
