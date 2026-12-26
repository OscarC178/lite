"""fix7 loop 3 test (r9u): a Next the page refuses with a message is reported quickly.

usage: LITE_BIN=... LITECTL=... python3 test_fix7d.py OUT.json
form7.html with 'Can swim=No': Next shows "You must be able to swim 50 metres to take part."
The loop-2 build waited 2 s to be sure the form had not moved on (about 2.4 s in all).
A form whose Next moves on slowly (slow7.html: the next step shows 1.2 s after Next, with no
message) must still be followed, not reported as refused.
"""
import sys, json, time
from common import *  # noqa: F401,F403

C = Checks('fix7d')
l = start('fix7d')


def timed(*a):
    t0 = time.time()
    rc, o = ct(l, *a, timeout=120)
    return rc, o, time.time() - t0


try:
    rc, o, s = timed('form', f'{A}/form7.html', 'Full name=Ines Okafor-Brandt', 'Age=16', 'Can swim=No', 'Course=One-star award, 2 days', '--next', 'Next', '--submit', 'Confirm booking')
    C.check('refused Next: exit 1 with the page message', rc == 1 and 'swim 50 metres to take part' in o, o)
    C.check('refused Next: reply in under 1.6 s', s < 1.6, f'{s:.2f} s')
    rc, o, s = timed('form', f'{A}/slow7.html', 'Name=Ada Lee', 'Town=Leeds', '--next', 'Next', '--submit', 'Send')
    C.check('slow Next (1.2 s, no message): still followed to the end', rc == 0 and 'Sent: Ada Lee, Leeds' in o, o)
finally:
    l.stop()

out = C.done()
if len(sys.argv) > 1:
    json.dump(out, open(sys.argv[1], 'w'), indent=1)
