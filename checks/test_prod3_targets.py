#!/usr/bin/env python3
"""prod3 test, fault C (wrong targets) on the tester's trap pages (out/pages/t*.html).

usage: LITE_BIN=... LITECTL=... python3 test_prod3_targets.py OUT.json
Each check runs `litectl look PAGE ACTION` and reads the page's own log (CLICKED:id,
FILLED:id=value), which `look` prints with the page text, plus the reply's did:/error:
lines. prod2 fails most of them (it clicked or filled the wrong control silently).
"""
import json, re, sys
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
C = Checks('prod3_targets')
serve()
l = T.Lite('p3targets', ['about:blank'])


def run(page, *acts):
    rc, out = ct(l, 'look', f'{A}/{page}.html', *acts)
    acted = sorted({a for a in re.findall(r"(?:CLICKED|FILLED|SELECT):([^\s=]+)", out)})
    return rc, out, acted


def first(out):
    return out.splitlines()[0] if out else ''


try:
    # C1: the group word "Share" must not pick the radio whose own label holds it.
    rc, out, acted = run('t11', 'fill Share Yes')
    C.check('C1 fill Share Yes ticks the radio "Yes" (not "Yes, and share my data")', acted == ['yes'], (acted, out[:300]))
    # C2: a bare number is a ref; the reply names what it clicked; name:3 is the name.
    rc, out, acted = run('t13', 'click 3')
    C.check('C2 click 3 (a ref) says what it clicked: did: clicked button "..." [3]',
            len(acted) == 1 and re.search(r'did: clicked button "[^"]+" \[3\]', out), (acted, out[:300]))
    rc, out, acted = run('t13', 'click name:3')
    C.check('C2 click name:3 clicks the button named 3', acted == ['n3'], (acted, out[:300]))
    # C3: "Pay" in the page and "Pay" in a frame: refused, nothing clicked, exit 1.
    rc, out, acted = run('t6', 'click Pay')  # (the tester's 'wait 1' waits for the text "1")
    C.check('C3 click Pay with Pay in the page and in a frame is refused', not acted and rc == 1 and 'frame' in out.lower(), (rc, acted, out[:400]))
    # C4: zero-width space inside "Del<zwsp>ete" is ignored: the exact "Delete" wins.
    rc, out, acted = run('t12', 'click Delete')
    C.check('C4 click Delete clicks "Del<zero-width>ete", not "Delete all"', acted == ['zw'], (acted, out[:300]))
    # C5: a near name with a risk word is refused, with candidates.
    for page, act, why in [('t2', 'click Delete', 'Delete all'), ('t5', 'click Cancel', 'Cancel subscription'),
                           ('t5', 'click Submit', 'Submit order'), ('t15', 'click Delete', 'Delete everything')]:
        rc, out, acted = run(page, act)
        C.check(f'C5 {page} {act} is refused (only "{why}" is close)', not acted and rc == 1 and first(out).startswith('error:'), (rc, acted, out[:300]))
    # C5: a near name without a risk word is used, and the did: line says so.
    rc, out, acted = run('t3', 'click Save draft')
    C.check('C5 an exact name still wins (t3 Save draft)', acted == ['savedraft'], (acted, out[:300]))
    rc, out, acted = run('t17', 'fill Search shoes')
    C.check('C5 exact field name still wins (t17 Search)', acted == ['p1'], (acted, out[:300]))
    # C6: every click reply names role and name.
    rc, out, acted = run('t2', 'click Keep')
    C.check('C6 click reply names it: did: clicked button "Keep"', acted == ['keep'] and 'clicked button "Keep"' in out, (acted, out[:300]))
    rc, out = ct(l, 'steps', f'open {A}/t2.html', 'click Keep')
    C.check('C6 the same in steps', 'clicked button "Keep"' in out, out[:300])
    ct(l, 'look', f'{A}/t2.html')
    rc, out = ct(l, 'click', 'Keep')
    C.check('C6 the same in a plain click', 'clicked button "Keep"' in out, out[:300])
    # C7: two controls that normalise to the same name: refused.
    for page, act in [('t9', 'click Delete'), ('t9', 'click Next'), ('t7', 'click log out')]:
        rc, out, acted = run(page, act)
        C.check(f'C7 {page} {act} is refused (two controls with that name)', not acted and rc == 1, (rc, acted, out[:300]))
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
