#!/usr/bin/env python3
"""prod8 test, tester 5 item 4 (runs/r83/breaker/tmp/restart2.sh): after `systemctl stop`
and a new start (and after a crash and a new start), the reopened tabs still belong to
the agent session that opened them: its `tabs` lists them, `tab N` is allowed and a read
gives the page.
 1 stop from outside (SIGTERM via systemctl stop): 3 tabs back in the session, tab N ok
 2 crash (SIGKILL to the test's own lite main process): the same
usage: LITE_BIN=... LITECTL=... python3 test_prod8_restore.py OUT.json
"""
import json, os, re, signal, subprocess, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
C = Checks('prod8_restore')
p6srv.serve()
E = {'LITE_SESSION': 'rs8'}
prof = os.path.join(T.RUN, f'profile-restore-{int(time.time())}')


def mine(l):
    c, t = ct(l, 'tabs', env=E)
    return t, re.findall(r'^(\d+) .*Plain (r\d)', t, re.M)


for case, how in ((1, 'stop'), (2, 'kill')):
    l = T.Lite('restore', ['about:blank'], profile=prof)
    try:
        for i in range(3):
            ct(l, 'open', p6srv.url(2 + i, f'/plain?n=r{case}{i}'), env=E)
        time.sleep(4)  # the session file is written every 2 s
        if how == 'stop':
            subprocess.run(['systemctl', '--user', 'stop', l.unit])
        else:
            os.kill(l.pid, signal.SIGKILL)  # our own lite's main process, by its PID
        time.sleep(2)
    finally:
        l.stop()
    time.sleep(1)
    l = T.Lite('restore', ['about:blank'], profile=prof)
    try:
        t, rows = mine(l)
        n = rows[1][0] if len(rows) > 1 else None
        c2, t2 = ct(l, 'tab', n, env=E) if n else (1, 'no tab')
        time.sleep(1.5)
        c3, t3 = ct(l, 'read', env=E)
        want = f'PLAIN-r{case}1'
        C.check(f'{case} after {how}: session lists its 3 tabs, tab N allowed, read gives the page',
                len([r for r in rows if r[1].startswith(f'r{case}')]) == 3 and c2 == 0 and want in t3, (t[-400:], t2[-200:], t3[-200:]))
        # leave no tabs for the next case
        ct(l, 'session', 'end', env=E)
        time.sleep(3)
    finally:
        l.stop()

out = C.done()
json.dump(out, open(OUT, 'w'), indent=1)
