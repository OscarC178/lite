"""fix6 loop 3 test: a click that does nothing on a page with a frame replies without the
extra frame wait, and frame changes are still reported.

usage: LITE_BIN=... LITECTL=... python3 test_fix6c.py OUT.json   (pages: out/pages, common.py)
"""
import sys, json, time, statistics
from common import *  # noqa: F401,F403

C = Checks('fix6c')
l = start('fix6c')
try:
    ct(l, 'steps', f'open {A}/frames6c.html')
    ms = []
    for _ in range(5):
        t0 = time.time(); rc, o = ct(l, 'click', 'Do nothing'); ms.append(round((time.time() - t0) * 1000))
    med = statistics.median(ms)
    C.check('no-op click on a page with a frame: median under 150 ms (loop 2: 334 ms)', rc == 0 and med < 150, f'{ms} {o}')
    C.check('no-op click still says "no visible change"', 'no visible change' in o, o)
    rc, o = ct(l, 'steps', f'open {A}/frames6b.html', 'click Show card three')
    C.check('frame sent to a new page by script is still reported', rc == 0 and ('card3' in o or 'Card three' in o) and 'no visible change' not in o, o)
    rc, o = ct(l, 'steps', f'open {A}/frames6.html', 'snapshot')
    ref = next((ln.split(']')[0].strip('[') for ln in o.splitlines() if 'Load card one' in ln), '0')
    rc, o = ct(l, 'click', ref)
    C.check('a frame button that loads a card into the other frame is still reported', rc == 0 and 'card1' in o, o)
finally:
    l.stop()
out = C.done()
if len(sys.argv) > 1:
    json.dump(out, open(sys.argv[1], 'w'), indent=1)
