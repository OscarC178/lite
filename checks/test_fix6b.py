"""fix6 loop 2 tests: a frame sent to a new page by script (src unchanged), and a click
by name on a submenu item whose submenu is still closed.

usage: LITE_BIN=... LITECTL=... python3 test_fix6b.py OUT.json   (pages: out/pages, common.py)
"""
import sys, json, re, time
from common import *  # noqa: F401,F403

C = Checks('fix6b')
l = start('fix6b')


def timed(*a, timeout=120):
    t0 = time.time()
    rc, o = ct(l, *a, timeout=timeout)
    return rc, o, time.time() - t0


try:
    rc, o, s = timed('steps', f'open {A}/frames6b.html', 'click Show card three')
    C.check('frame by location: a top button that sends a frame to a new page is not "no visible change"',
            rc == 0 and 'no visible change' not in o and ('card3' in o or 'Card three' in o), o)
    rc, o, s = timed('steps', f'open {A}/menu6.html', 'click Menu', 'click Wind')
    C.check('menu: click Wind while "Records" is closed fails at once (< 3 s)', rc == 1 and s < 3, f'{s:.1f} s {o}')
    C.check('menu: the reply says to open "Records ▸" first, with its ref', re.search(r'open first: \[\d+\] "Records ▸"', o), o)
    rc, o, s = timed('steps', f'open {A}/menu6.html', 'click Menu', 'click Records', 'click Rain', 'click Wettest month', 'read')
    C.check('menu: Menu > Records > Rain > "Wettest month" (unquoted) gives the record', rc == 0 and '410 mm' in o, o)
finally:
    l.stop()

out = C.done()
if len(sys.argv) > 1:
    json.dump(out, open(sys.argv[1], 'w'), indent=1)
