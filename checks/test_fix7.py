"""fix7 tests (r9u): the places the blind race lost time, on pages of our own.

usage: LITE_BIN=... LITECTL=... python3 test_fix7.py OUT.json

Pages in out/pages on http://127.0.0.1:18807 (common.py):
  form7.html     4-step form; step 1 select is labelled "Can you swim 50 metres?" and Next is
                 refused (message) unless it is Yes; step 2 radio "Course" whose choice gives the
                 "Start date" select its options 400 ms later; step 3 checkboxes + select;
                 step 4 safety checkbox and "Confirm booking"
  list7.html     150 entries, 15 more each time the bottom is reached; end line "End of catalogue"
  article7.html  one long article (about 35,000 characters)
  other7.html    a page with its own script error (visited first, for stale console lines)
  broken7.html   a button whose external script (walling7.js) calls fromatPounds; formatPounds
                 is defined in that same external script
Every check runs a real litectl against a real lite.
"""
import sys, os, json, re, time
from common import *  # noqa: F401,F403  (T, A, ct, start, Checks)

C = Checks('fix7')
l = start('fix7')


def timed(*a, timeout=120):
    t0 = time.time()
    rc, o = ct(l, *a, timeout=timeout)
    return rc, o, time.time() - t0


FULL = ['Full name=Ines Okafor-Brandt', 'Age=16', 'Can swim=Yes', 'Course=One-star award, 2 days', 'Start date=2027-05-15',
        'wetsuit=on', 'neoprene boots=on', 'cag=off', 'Packed lunch=Yes', 'safety=on']
WANT = 'Booking confirmed: Ines Okafor-Brandt, age 16, one, 2027-05-15, wetsuit true, boots true, cag false, lunch Yes'
try:
    # ---- 1. short label ("Can swim") and a Next the page refuses
    bad = [x if not x.startswith('Can swim') else 'Can swim=No' for x in FULL]
    rc, o, s = timed('form', f'{A}/form7.html', *bad, '--next', 'Next', '--submit', 'Confirm booking')
    C.check('form: Next refused by the page -> exit 1 and "did not move on"', rc == 1 and 'did not move on' in o, o)
    C.check('form: Next refused -> Next pressed once, not again and again', o.count('pressed "Next"') <= 1, o.count('pressed "Next"'))
    C.check('form: Next refused -> the page message is in the reply', 'swim 50 metres to take part' in o, o)
    C.check('form: Next refused -> reply in under 12 s', s < 12, f'{s:.1f} s')
    C.check('form: short label "Can swim" fills "Can you swim 50 metres?"', re.search(r'select "Can you swim 50 metres\?" = "No"', o), o)
    # ---- 2. the whole form, radio before the select it fills
    rc, o, s = timed('form', f'{A}/form7.html', *FULL, '--next', 'Next', '--submit', 'Confirm booking')
    C.check('form: whole 4-step form in one command (short label, radio gives the select its options)', rc == 0 and WANT in o, o)
    C.check('form: whole form under 20 s', s < 20, f'{s:.1f} s')
    # ---- 3. the select listed before the radio that fills it
    order = [x for x in FULL if not x.startswith('Course')]
    order.insert(order.index('Start date=2027-05-15') + 1, 'Course=One-star award, 2 days')
    rc, o, s = timed('form', f'{A}/form7.html', *order, '--next', 'Next', '--submit', 'Confirm booking')
    C.check('form: "Start date" listed before "Course" still works', rc == 0 and WANT in o, o)
    # ---- 4. only page-1 fields with --next: Next is pressed
    rc, o, s = timed('form', f'{A}/form7.html', 'Full name=Ines Okafor-Brandt', 'Age (years)=16', 'Can you swim 50 metres?=Yes', '--next', 'Next')
    C.check('form: page-1 fields + --next Next presses Next (page shows Step 2 of 4)', rc == 0 and 'pressed "Next"' in o and 'Step 2 of 4' in o, o)
    # ---- 5. a list that grows on scroll, then the end of the page
    rc, o, s = timed('steps', f'open {A}/list7.html', 'until text "End of": press End', 'read --from 99999')
    C.check('list: until text "End of": press End, then read --from 99999 gives the end of the page', rc == 0 and 'Entry 150' in o and 'End of catalogue' in o, o[-800:])
    C.check('list: whole run under 15 s', s < 15, f'{s:.1f} s')
    # ---- 6. long article in one look
    rc, o, s = timed('look', f'{A}/article7.html', '--limit', '40000')
    C.check('article: look --limit 40000 gives the whole article (last line, no cut)', rc == 0 and 'retired in 1931' in o and 'cut:' not in o, o[-600:])
    # ---- 7. broken button: console shows this page only, hint names the command; scripts finds the similar name
    rc, o, s = timed('steps', f'open {A}/other7.html', 'wait "Other page" --now', f'open {A}/broken7.html', 'click "Work out estimate"', 'console')
    C.check('broken: click gives the ReferenceError', 'fromatPounds' in o, o)
    con = o.split('console')[-1] if 'console' in o else o
    C.check('broken: console leaves out the earlier page\'s lines', 'oldPageBroken' not in o and 'other7.html' not in o.split('click')[-1], o[-900:])
    C.check('broken: console no longer says "no similar name in the page\'s inline scripts" when the code is external', "no similar name in the page's inline scripts" not in o, o[-900:])
    rc, o, s = timed('scripts', '--for', 'fromatPounds')
    C.check('broken: scripts --for fromatPounds names formatPounds (defined in the external script)', 'formatPounds' in o, o)
finally:
    l.stop()

out = C.done()
if len(sys.argv) > 1:
    json.dump(out, open(sys.argv[1], 'w'), indent=1)
