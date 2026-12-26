"""fix7 loop 2 test (r9u): a select of dates takes the day written another way.

usage: LITE_BIN=... LITECTL=... python3 test_fix7b.py OUT.json
date7.html: "Start date" select with ISO texts (2027-05-15), "Return date" select with
texts like "Sat 15 May 2027" (values r1, r2). Race run 1 lost a turn on fill "Start date" 15 May.
"""
import sys, json, time
from common import *  # noqa: F401,F403

C = Checks('fix7b')
l = start('fix7b')
try:
    rc, o = ct(l, 'steps', f'open {A}/date7.html', 'fill "Start date" 15 May', 'read')
    C.check('fill a select of ISO dates with "15 May" picks 2027-05-15', rc == 0 and 'Chosen: 2027-05-15' in o, o)
    rc, o = ct(l, 'steps', f'open {A}/date7.html', 'fill "Return date" 2027-05-15', 'read')
    C.check('fill "Sat 15 May 2027" options with 2027-05-15 picks it', rc == 0 and '/ r2' in o, o)
    rc, o = ct(l, 'steps', f'open {A}/date7.html', 'fill "Start date" 15/05/2027', 'read')
    C.check('fill with 15/05/2027 (UK day first) picks 2027-05-15', rc == 0 and 'Chosen: 2027-05-15' in o, o)
    rc, o = ct(l, 'steps', f'open {A}/date7.html', 'fill "Start date" 15 May 2026')
    C.check('a different year is still refused (no wrong pick)', rc == 1 and 'has no option' in o, o)
    rc, o = ct(l, 'steps', f'open {A}/date7.html', 'fill "Start date" 2027-04-17', 'read')
    C.check('the exact option text still works', rc == 0 and 'Chosen: 2027-04-17' in o, o)
finally:
    l.stop()

out = C.done()
if len(sys.argv) > 1:
    json.dump(out, open(sys.argv[1], 'w'), indent=1)
