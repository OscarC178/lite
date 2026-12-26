#!/usr/bin/env python3
"""prod8 experiment (item 1 hunt): a session already has a tab showing the form page;
it opens 3 more pages, then runs `form SAMEURL 'Thing=..' --submit 'Send it'`. Does the
form load the URL (a GET after the command starts) and act on that page?
Prints the hit log after each try. usage: python3 exp_form_reuse.py OUT.json"""
import json, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
p6srv.serve()
l = T.Lite('freuse', ['about:blank'])
E = {'LITE_SESSION': 'fr1'}
U = lambda p: p6srv.url(6, p)
rows = []
try:
    c, t = ct(l, 'form', U('/formpage/1'), 'Thing=first', '--submit', 'Send it', env=E, timeout=90)
    rows.append(('first', c, t[-200:]))
    for case in ('plain', 'slow', 'otherhost'):
        for i in range(3):
            if case == 'plain':
                ct(l, 'open', U(f'/plain?n={case}{i}'), env=E)
            elif case == 'slow':
                ct(l, 'open', U(f'/slowload?s=4&i={i}'), env=E)
            else:
                ct(l, 'open', p6srv.url(7, f'/slowload?s=4&i={i}'), env=E)
        t0 = time.time()
        c, t = ct(l, 'form', U('/formpage/1'), f'Thing={case}', '--submit', 'Send it', env=E, timeout=90)
        time.sleep(0.5)
        with p6srv.LOCK:
            h = [(round(a - t0, 2), p) for a, p in p6srv.HITS if a >= t0 - 0.1]
        _, tabs = ct(l, 'tabs', env=E)
        rows.append((case, c, t[-300:], h, tabs))
        print(case, c, h, flush=True)
        time.sleep(5)
finally:
    l.stop()
json.dump(rows, open(OUT, 'w'), indent=1)
