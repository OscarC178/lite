#!/usr/bin/env python3
"""prod8 test, tester 5 items 5-8 (runs/r83/breaker/tmp, tester5-log.md).

 5 a popup opened by a session's page belongs to that session: listed by its `tabs`,
   closed by `session end` (checked with `tabs --all` from no session)
 6 the default session (no LITE_SESSION) holds at most LITE_DEFAULT_TABS litectl tabs
   (set to 5 here): the 6th `open` closes the least recently used and says so
 7a look URL 'fill..' 'click Save' on a page that reloads itself after Save: the reply
   says the page loaded again (or that the click gave a new page), never silently
 7b session whose current tab was closed but has others: the error names its tabs
 7c `tabs --all` inside a session with no tab yet works (exit 0)
 7d read of about:blank after an HTTP 500 page: no "HTTP 500" status
 8 litectl killed (SIGTERM) while the first step of a look loads: the later steps (fill,
   click Save) are not run (no Save hit)
usage: LITE_BIN=... LITECTL=... python3 test_prod8_small.py OUT.json
"""
import json, os, re, signal, subprocess, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
C = Checks('prod8_small')
p6srv.serve()
l = T.Lite('small8', ['about:blank'], env={'LITE_DEFAULT_TABS': '5', 'LITE_UI_HOOKS': 'on'})
U = lambda n, p: p6srv.url(n, p)
P = {'LITE_SESSION': 'pop8'}
try:
    # 5 popup ownership
    c, t = ct(l, 'look', U(2, '/popup'), 'click Open popup', env=P, timeout=60)
    time.sleep(2)
    c, tp = ct(l, 'tabs', env=P)
    in_session = 'Plain pop' in tp
    ct(l, 'session', 'end', env=P)
    time.sleep(2)
    c, ta = ct(l, 'tabs', '--all')
    C.check('5 popup listed in its session and closed by session end', in_session and 'Plain pop' not in ta, (tp[-300:], ta[-300:]))

    # 6 default-session cap
    # Tabs a person opened are never counted (only tabs litectl opened carry the mark).
    opened = []
    for i in range(6):
        c, t = ct(l, 'open', U(4, f'/plain?n=d{i}'))
        opened.append(t)
        time.sleep(0.6)
    c, ta = ct(l, 'tabs', '--all')
    n_ctl = len(re.findall(r'Plain d\d', ta))
    closed_note = [x for x in opened if 'closed tab' in x]
    C.check('6 default session capped at 5 litectl tabs; the reply says which was closed', n_ctl <= 5 and closed_note, (n_ctl, closed_note[:2], ta[-500:]))

    # 7a page that reloads itself after Save
    S = {'LITE_SESSION': 'rl8'}
    c, t = ct(l, 'look', U(5, '/reloader'), 'fill Note x', 'click Save', env=S, timeout=60)
    time.sleep(2.5)
    c2, t2 = ct(l, 'read', env=S)
    got = [h for h in p6srv.hits('/reloader')]
    told = ('loaded again' in t or 'page: new' in t or 'new page' in t) or ('loaded again' in t2)
    C.check('7a a page reloading itself after Save is never returned silently', len(got) >= 2 and told, (len(got), t[-300:], t2[-300:]))

    # 7b current tab closed, others left
    S2 = {'LITE_SESSION': 'cl8'}
    ct(l, 'look', U(6, '/plain?n=c1'), env=S2)
    ct(l, 'open', U(6, '/plain?n=c2'), env=S2)
    c, t = ct(l, 'tabs', env=S2)
    ids = re.findall(r'^(\d+) ', t, re.M)
    ct(l, 'close', ids[-1], env=S2)
    c, t = ct(l, 'read', env=S2)
    C.check('7b current tab closed: the error names the session\'s other tab', c != 0 and ids[0] in t and 'no tab yet' not in t, t[-300:])

    # 7c tabs --all from a session with no tab
    c, t = ct(l, 'tabs', '--all', env={'LITE_SESSION': 'empty8'})
    C.check('7c tabs --all in a session with no tab yet works', c == 0 and 'Plain' in t, t[-200:])

    # 7d about:blank after a 404/500 page
    S3 = {'LITE_SESSION': 'bl8'}
    ct(l, 'look', U(7, '/nothing-here'), env=S3)
    ct(l, 'look', 'about:blank', env=S3)
    c, t = ct(l, 'read', env=S3)
    C.check('7d about:blank has no HTTP error status', 'HTTP 4' not in t and 'HTTP 5' not in t, t[-300:])

    # 8 litectl killed during the first step: later steps not run
    K = {'LITE_SESSION': 'kk8'}
    env = dict(os.environ, LITE_RUNTIME_DIR=l.rt, LITE_AUTOSTART='off', **K)
    p = subprocess.Popen([LITECTL, 'look', U(8, '/agent?a=kk8&n=1&d=3'), 'fill Note killed', 'click Save'], env=env,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(1.0)
    p.send_signal(signal.SIGTERM)  # our own litectl, by its PID
    p.wait(10)
    time.sleep(5)
    saves = [h for h in p6srv.hits('/hit?page=agent-kk8-1') if 'save' in h]
    C.check('8 litectl killed while loading: later steps not run (no Save)', not saves, saves)
finally:
    l.stop()

out = C.done()
json.dump(out, open(OUT, 'w'), indent=1)
