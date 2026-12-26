#!/usr/bin/env python3
"""prod3 test, faults D (misleading replies), E (guide) and F (smooth scrolling).

usage: LITE_BIN=... LITECTL=... python3 test_prod3_replies.py OUT.json
Local pages only (out/pages). Starts lite with LITE_SMOOTH_SCROLL=off for check F.
"""
import json, re, sys, time
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
C = Checks('prod3_replies')
serve()
l = T.Lite('p3replies', ['about:blank'], env={'LITE_SMOOTH_SCROLL': 'off'})


def tabs():
    r = l.ctl('tabs')
    return [t for t in r.get('tabs', []) if isinstance(t, dict)]


try:
    # D1: a reply whose first line is error: exits 1 (look with a page dialog open).
    rc, out = ct(l, 'look', f'{A}/p3alert.html')
    time.sleep(0.5)
    rc, out = ct(l, 'look', f'{A}/p3alert.html')
    first = out.splitlines()[0] if out else ''
    errs = [x for x in out.splitlines() if x.startswith('error:')]
    C.check('D1 look with a page dialog open: error: on the first line and exit 1', errs and first.startswith('error:') and rc == 1, (rc, out[:300]))
    ct(l, 'dialog', 'dismiss')
    rc, out = ct(l, 'click', 'NoSuchButtonAnywhere')
    C.check('D1 a refused click exits 1', rc == 1 and out.startswith('error:'), (rc, out[:200]))
    # D2: look after a fill reuses the shown tab (the guide says so); no pile-up.
    n0 = len(tabs())
    ct(l, 'look', f'{A}/t8.html', 'fill Name Ada')
    ct(l, 'look', f'{A}/count.html')
    ct(l, 'look', f'{A}/t8.html', 'fill Amount 50')
    ct(l, 'look', f'{A}/hidden.html')
    ts = tabs()
    C.check('D2 look after an agent fill loads in the shown tab (no new tabs)', len(ts) <= max(n0, 1), [(t.get('id'), t.get('state')) for t in ts])
    # D3: off-screen text (left:-9999px) is hidden, not given as visible text.
    rc, out = ct(l, 'look', f'{A}/hidden.html')
    lines = [x for x in out.splitlines() if 'GIRAFFE' in x]
    C.check('D3 off-screen GIRAFFE is in a "hidden text left out" line only', lines and all(x.startswith('(hidden text') for x in lines), lines or out[:400])
    # D5: that hidden line does not tell the agent to open a menu (it is not a menu).
    C.check('D5 no "click its menu first" for hidden text that is not a menu', not any('menu first' in x for x in out.splitlines() if 'hidden text' in x), out[:500])
    # D5 still says it for a real menu (t10: a button with aria-haspopup opens it).
    rc, out = ct(l, 'look', f'{A}/t10.html')
    C.check('D5 a real closed menu still gets the hint', 'menu first' in out, out[:400])
    # D4: find joins only blocks of the same item and visibility.
    ct(l, 'look', f'{A}/p3join.html')
    rc, out = ct(l, 'find', 'Plan A')
    hit = [x for x in out.splitlines() if 'Plan A' in x]
    C.check('D4 find "Plan A": the shown line has the price, not the hidden MOOSE, and is not tagged hidden',
            hit and 'Price 5' in hit[0] and 'MOOSE' not in hit[0] and 'hidden' not in hit[0], hit or out[:300])
    ct(l, 'look', f'{A}/hidden.html')
    rc, out = ct(l, 'find', 'Visible price')
    hit = [x for x in out.splitlines() if 'Visible price' in x]
    C.check('D4 find "Visible price" is not joined to the page\'s other (hidden) lines', hit and ' | ' not in hit[0] and 'hidden' not in hit[0], hit or out[:300])
    # D6: `if count` counts shown elements; --all counts every match.
    rc, out = ct(l, 'steps', f'open {A}/count.html', 'if count li.it = 37: read 1', 'if count --all li.it = 42: read 1')
    C.check('D6 if count li.it = 37 is true (37 shown, 5 hidden)', 'count li.it = 37 is true' in out, out[:600])
    C.check('D6 if count --all li.it = 42 is true', 'count --all li.it = 42 is true' in out, out[:600])
    # E: litectl help exists, is short and points at AGENTS.md.
    rc, out = ct(l, 'help')
    C.check('E litectl help: exit 0, under 2,000 characters, names AGENTS.md', rc == 0 and len(out) < 2000 and 'AGENTS.md' in out, (rc, len(out), out[:200]))
    rc, out = ct(l, 'frobnicate')
    C.check('E unknown command lists steps, look, form, find, outline', all(w in out for w in ('steps', 'look', 'form', 'find', 'outline')), out[:300])
    # F: LITE_SMOOTH_SCROLL=off reaches the tabs.
    ct(l, 'look', f'{A}/long.html')
    r = l.ctl('tab-settings')
    C.check('F LITE_SMOOTH_SCROLL=off: the shown tab has smooth scrolling off', r.get('ok') and r.get('smooth_scrolling') is False, r)
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
