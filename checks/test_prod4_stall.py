#!/usr/bin/env python3
"""prod4 test, fault 2 (a shown tab that stopped drawing and answering): a local page
that hangs for good 0.3 s after its first load (pages/stuck.html, a busy loop), then
`tab 2`, `tab 3` back to it. prod3 answers the switch `drawn: false` and the tab stays stuck: every read in it
waits until litectl gives up. prod4 notices that the page drew nothing and does not
answer a script, restarts it in a new process, and the next reply says so.

usage: LITE_BIN=... LITECTL=... python3 test_prod4_stall.py OUT.json
Local pages only.
"""
import json, subprocess, sys, time
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
C = Checks('prod4_stall')
serve()
# LITE_FREEZE_MB high: hidden tabs stay awake (not slept), so the stuck process is still
# there when the tab is shown again.
l = T.Lite('p4stall', ['about:blank'], env={'LITE_FREEZE_MB': '100000'})
try:
    l.ctl('open', f'{A}/t1.html')       # tab 2
    time.sleep(1)
    l.ctl('open', f'{A}/stuck.html')    # tab 3: stuck 0.3 s after loading
    time.sleep(1.5)
    ct(l, 'tab', '2', timeout=30)
    time.sleep(1)
    rc, out = ct(l, 'tab', '3', timeout=30)
    C.check('set-up: switching back to the stuck tab replies drawn: false', 'drawn: false' in out, out[:300])
    time.sleep(4)
    t0 = time.time()
    try:
        rc, out = ct(l, 'read', timeout=20)
    except subprocess.TimeoutExpired:
        rc, out = 'HANG', 'no answer in 20 s'
    dt = round(time.time() - t0, 1)
    C.check('a read in that tab 4 s later answers (not stuck) and shows the page', rc == 0 and 'Stuck once' in out, (rc, dt, out[:300]))
    C.check('... and says lite restarted the stuck page', 'had stopped drawing' in out, out[:400])
    # Part 2: a page that gets stuck in the shown tab with no switch (the Argos case in
    # the 400-round run: every look in it hung). The watchdog asks every 5 s; after 15 s
    # without an answer the page is restarted. A read must answer within 45 s.
    l.ctl('open', f'{A}/stuck.html?k=2')
    time.sleep(1.5)
    t0 = time.time()
    got = None
    while time.time() - t0 < 45 and got is None:
        try:
            rc, out = ct(l, 'read', timeout=12)
            if rc == 0 and 'Stuck once' in out:
                got = (round(time.time() - t0, 1), out)
        except subprocess.TimeoutExpired:
            pass
        time.sleep(1)
    C.check('a page stuck in the shown tab (no switch) is restarted: a read answers within 45 s', got is not None, got[0] if got else 'no answer in 45 s')
finally:
    l.stop()
json.dump(C.done(), open(OUT, "w"), indent=1)
