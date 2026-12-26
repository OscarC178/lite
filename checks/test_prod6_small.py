#!/usr/bin/env python3
"""prod6 test: the smaller items from tester 4's log (runs/r84/breaker).

 1 fill Country United on a select with United Kingdom and United States: refused,
   listing both; a whole option text is chosen and named in the reply.
 2 fill "Shipping Email" X with two Email fields under <h3>Billing</h3> / <h3>Shipping</h3>
   (no form or fieldset): fills the Shipping one.
 3 look URL 'click Get file' on a download link: a `download: started NAME -> PATH` line.
 4 look URL 'click Open popup' (window.open): an `opened: tab N` line, and the tab exists.
 5 htp:/broken and javascript:alert(1) refused (exit not 0, no search page loaded);
   plain words still search (checked by the address only, nothing is fetched outside:
   lite is started with the search page answered locally? no - see note below).
 6 read on a tab still loading: says "still loading", not "no agent script".
 7 no reply says "this page has no agent script" (about:blank read).
 8 look URL --json and litectl --json look URL both print JSON.
Note: item 5's plain-words search is not run (it would query an outside service); the
refusals are checked against the server-free rule only.
usage: LITE_BIN=... LITECTL=... python3 test_prod6_small.py OUT.json
"""
import json, os, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
C = Checks('prod6_small')
p6srv.serve()
DL = os.path.join(os.path.dirname(HERE), 'tmp', 'dl-small')
os.makedirs(DL, exist_ok=True)
for f in os.listdir(DL):
    os.remove(os.path.join(DL, f))
l = T.Lite('small', ['about:blank'], env={'LITE_DOWNLOAD_DIR': DL})
E = {'LITE_SESSION': 'small1'}
U = lambda p: p6srv.url(5, p)

try:
    # 1 select, ambiguous part
    c, t = ct(l, 'look', U('/select'), env=E)
    c, t = ct(l, 'fill', 'Country', 'United', env=E)
    C.check('1a fill Country United refused (two options fit)', c != 0 and 'United Kingdom' in t and 'United States' in t, t)
    c, t = ct(l, 'fill', 'Country', 'United States', env=E)
    C.check('1b fill Country "United States" chooses it and names it', c == 0 and 'United States' in t, t)
    c, t = ct(l, 'fill', 'Country', 'Fra', env=E)
    C.check('1c fill Country Fra (one fits) chooses France and names it', c == 0 and 'France' in t, t)

    # 2 heading qualifier
    c, t = ct(l, 'look', U('/ship'), env=E)
    c, t = ct(l, 'fill', 'Shipping Email', 'ship@x.test', env=E)
    c2, v = ct(l, 'query', '#se', env=E)
    c3, vb = ct(l, 'query', '#be', env=E)
    C.check('2 fill "Shipping Email" fills the field under Shipping', c == 0 and 'ship@x.test' in v and 'ship@x.test' not in vb, (t, v, vb))

    # 3 download line
    c, t = ct(l, 'look', U('/dlpage'), 'click Get file', env=E, timeout=60)
    time.sleep(1)
    got = os.listdir(DL)
    C.check('3 look ... click Get file prints "download: started NAME -> PATH"', 'download: started' in t and 'p6-test.bin' in t, (t, got))

    # 4 popup line
    c, t0 = ct(l, 'tabs', '--all', env=E)
    c, t = ct(l, 'look', U('/popup'), 'click Open popup', env=E, timeout=60)
    time.sleep(1.5)
    c, t1 = ct(l, 'tabs', '--all', env=E)
    C.check('4 look ... click Open popup prints "opened: tab N" and the tab exists', 'opened: tab' in t and 'pop' in t1.lower(), (t, t1))

    # 5 bad addresses
    for a in ('htp:/broken', 'javascript:alert(1)'):
        c, t = ct(l, 'look', a, env=E)
        _, tl = ct(l, 'tabs', '--all', env=E)
        C.check(f'5 look {a} refused, not searched', c != 0 and 'duckduckgo' not in t and 'duckduckgo' not in tl, (t, tl))

    # 6 read while loading
    c, t = ct(l, 'open', U('/slowload?s=8'), env=E)
    time.sleep(1.0)
    c, t = ct(l, 'read', env=E)
    C.check('6 read on a tab still loading says "still loading"', 'still loading' in t and 'no agent script' not in t, t)
    time.sleep(8)

    # 7 about:blank read: plain reason with next:
    c, t = ct(l, 'open', 'about:blank', env=E)
    c, t = ct(l, 'read', env=E)
    C.check('7 read on about:blank: plain reason and next:, no "agent script"', c != 0 and 'agent script' not in t and 'next:' in t, t)

    # 8 --json
    c, t = ct(l, 'look', U('/plain?n=j1'), '--json', env=E)
    ok1 = False
    try:
        ok1 = isinstance(json.loads(t), (dict, list))
    except ValueError:
        pass
    c2, t2 = ct(l, '--json', 'look', U('/plain?n=j2'), env=E)
    ok2 = False
    try:
        ok2 = isinstance(json.loads(t2), (dict, list))
    except ValueError:
        pass
    C.check('8 look URL --json and litectl --json look URL both print JSON', ok1 and ok2, (t[:200], t2[:200]))
finally:
    l.stop()

out = C.done()
json.dump(out, open(OUT, 'w'), indent=1)
