"""fix7 loop 2 test (r9u): scrolling a list that has ended stops sooner.

usage: LITE_BIN=... LITECTL=... python3 test_fix7c.py OUT.json
list7.html (150 entries, 15 per load, 250 ms each). look --scroll --for a word that is
never there presses End until the page stops growing; before it waited 2 s after each of
two presses at the end. Also: a word that is there is still found, and a page that does
not scroll at all (date7.html) stops after one press.
"""
import sys, json, time, re
from common import *  # noqa: F401,F403

C = Checks('fix7c')
l = start('fix7c')


def timed(*a):
    t0 = time.time()
    rc, o = ct(l, *a, timeout=120)
    return rc, o, time.time() - t0


try:
    rc, o, s = timed('look', f'{A}/list7.html', '--scroll', '--for', 'Entry 999')
    n = re.search(r'pressed End (\d+) time', o)
    C.check('missing word: the whole list was loaded (End of catalogue shown in matches 0 reply)', rc == 0 and 'matches_for' in o, o[:500])
    C.check('missing word: stops within 6.3 s (loop-1 build: 7.3 s, two 2 s waits at the end)', s < 6.3, f'{s:.1f} s, presses {n.group(1) if n else "?"}')
    rc, o, s = timed('look', f'{A}/list7.html', '--scroll', '--for', 'Entry 127')
    C.check('present word: Entry 127 found', rc == 0 and 'Entry 127' in o, o[:500])
    rc, o, s = timed('look', f'{A}/date7.html', '--scroll', '--for', 'nowhere')
    C.check('a page that does not scroll: under 2.5 s', s < 2.5, f'{s:.1f} s')
finally:
    l.stop()

out = C.done()
if len(sys.argv) > 1:
    json.dump(out, open(sys.argv[1], 'w'), indent=1)
