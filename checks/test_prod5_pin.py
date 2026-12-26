#!/usr/bin/env python3
"""prod5 test, fault 2: a multi-step command must stay on the tab it loaded.

Part A (the tester's case): client A runs `look /p/late.html 'click Go3'`; that page's
"Go3" link appears 2.5 s after load, so the click waits for it. 0.8 s in, client B runs
`open /p/other.html`, whose "Go3" link is there at once and which is now the shown tab.
prod4: A's click lands on B's page (/hit/B). prod5: A clicks its own page (/hit/A), or
refuses; never /hit/B. 3 rounds.
Part B: two `look`s at once (0.3 s apart), each on /p/mark.html?n=X with 'wait Ready X'.
Each must answer with its own marker and never the other's. 3 rounds.

usage: LITE_BIN=... LITECTL=... python3 test_prod5_pin.py OUT.json
Local pages only.
"""
import json, subprocess, sys, threading, time
from common import *  # noqa: F401,F403
import p5srv

OUT = sys.argv[1]
C = Checks('prod5_pin')
p5srv.serve()
S = p5srv.A
l = T.Lite('p5pin', ['about:blank'])


def bg(res, key, *a):
    try:
        res[key] = ct(l, *a, timeout=90)
    except subprocess.TimeoutExpired:
        res[key] = ('HANG', '')


try:
    for k in range(3):
        p5srv.HITS.clear()
        res = {}
        ta = threading.Thread(target=bg, args=(res, 'a', 'look', f'{S}/p/late.html?k={k}', 'click Go3'))
        ta.start()
        time.sleep(0.8)
        res['b'] = ct(l, 'open', f'{S}/p/other.html?k={k}')
        ta.join(100)
        time.sleep(1)
        hits = list(p5srv.HITS)
        rc, out = res.get('a', ('?', ''))
        C.check(f'A{k}: the look never clicked the other client\'s page', 'B' not in hits, (hits, rc, out[:300]))
        C.check(f'A{k}: ... it clicked its own page\'s Go3 (exit 0), or refused (exit 1) clicking nothing',
                (rc == 0 and hits == ['A']) or (rc == 1 and not hits), (hits, rc, out[:400]))
        ct(l, 'tabs')
        # close extra tabs so the next round starts alike
        for t in sorted((x['id'] for x in l.ctl('tabs').get('tabs', []) if isinstance(x, dict)), reverse=True)[:-1]:
            l.ctl('close', t)
        time.sleep(0.5)
    for k in range(3):
        res = {}
        x, y = f'{k}1', f'{k}2'
        t1 = threading.Thread(target=bg, args=(res, x, 'look', f'{S}/p/mark.html?n={x}', f'wait "Ready {x}"'))
        t2 = threading.Thread(target=bg, args=(res, y, 'look', f'{S}/p/mark.html?n={y}', f'wait "Ready {y}"'))
        t1.start()
        time.sleep(0.3)
        t2.start()
        t1.join(100)
        t2.join(100)
        for me, other in ((x, y), (y, x)):
            rc, out = res.get(me, ('?', ''))
            C.check(f'B{k}: look {me} gives its own page (Marker {me}, Ready {me}) and not {other}\'s',
                    rc == 0 and f'Marker {me}' in out and f'Ready {me}' in out and f'Marker {other}' not in out, (rc, out[:400]))
        for t in sorted((x['id'] for x in l.ctl('tabs').get('tabs', []) if isinstance(x, dict)), reverse=True)[:-1]:
            l.ctl('close', t)
        time.sleep(0.5)
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
