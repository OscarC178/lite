#!/usr/bin/env python3
"""prod5 test, fault 7 (last item): `systemctl --user stop` (SIGTERM) with 4 tabs open,
opened just before the stop (within the memory tick that used to write the session).

prod5 decision: a SIGTERM stop is treated like a crash for the tab list: the next start
reopens the tabs (asleep). `litectl quit` stays a clean quit (nothing reopened).
Checks: after stop + restart with the same profile, the 4 pages are listed again;
after `quit` + restart, they are not.

usage: LITE_BIN=... LITECTL=... python3 test_prod5_sigterm.py OUT.json
Local pages only.
"""
import json, os, subprocess, sys, time
from common import *  # noqa: F401,F403
import p5srv

OUT = sys.argv[1]
C = Checks('prod5_sigterm')
p5srv.serve()
S = p5srv.A
prof = os.path.join(T.RUN, f'profile-p5term-{int(time.time())}')


def sites(l):
    r = l.ctl('tabs')
    return [t.get('title', '') + ' ' + t.get('site', '') for t in r.get('tabs', []) if isinstance(t, dict)], r


for k in range(2):
    l = T.Lite('p5term', ['about:blank'], profile=prof)
    try:
        for n in range(4):
            ct(l, 'open', f'{S}/p/mark.html?n=term{k}{n}')
        # round 0: stop 3 s after the last open; round 1: at once (0.3 s), before lite's
        # memory tick has written the session.
        time.sleep(3 if k == 0 else 0.3)
    finally:
        subprocess.run(['systemctl', '--user', 'stop', l.unit])
        time.sleep(2)
        l.stop()
    l = T.Lite('p5term', [], profile=prof)
    try:
        time.sleep(3)
        got, r = sites(l)
        n = sum(1 for g in got if 'Mark' in g or '127.0.0.1' in g)
        C.check(f'{k}: after systemctl stop with 4 tabs, the next start lists them again', n >= 4, json.dumps(r)[:500])
        # Now a clean quit: nothing comes back.
        ct(l, 'quit')
        time.sleep(3)
    finally:
        l.stop()
    l = T.Lite('p5term', [], profile=prof)
    try:
        time.sleep(3)
        got, r = sites(l)
        n = sum(1 for g in got if 'Mark' in g or '127.0.0.1' in g)
        C.check(f'{k}: after litectl quit, the next start reopens nothing', n == 0, json.dumps(r)[:500])
    finally:
        ct(l, 'quit')
        time.sleep(2)
        l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
