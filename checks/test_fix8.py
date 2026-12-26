"""fix8 test (r9u): race items 1-7 and the whole-article read, on local pages.

usage: LITE_BIN=... LITECTL=... python3 test_fix8.py OUT.json
Pages (out/pages): hoard8.html adds 10 <p> entries per scroll to the bottom (61, then
"End of catalogue."), form8.html a radio group and Next, article8.html a long article
with a late fact and wiki-style references, long8.html a page longer than one read part.
"""
import sys, json, time
from common import *  # noqa: F401,F403

C = Checks('fix8')
l = start('fix8')


def timed(*a):
    t0 = time.time()
    rc, o = ct(l, *a, timeout=120)
    return rc, o, time.time() - t0


H = f'{A}/hoard8.html'
try:
    # 1. until count with a selector that matches nothing: the reply says so.
    rc, o, s = timed('steps', f'open {H}', 'until count li >= 47: press End')
    C.check('1 until count li (none): count_at_start 0 shown', 'count_at_start: 0' in o, o)
    C.check('1 until count li (none): says the selector matched nothing', 'matched nothing' in o, o)
    # until loop that reaches the end: time (11 rounds of loading on the old build ~)
    rc, o, s = timed('steps', f'open {H}', 'until text "no such words here": press End')
    C.check('1 until loop to the end of a growing list: under 7 s', s < 7.0, f'{s:.2f} s | {o[:300]}')
    C.check('1 until loop: the end of the list was loaded', 'nothing more' in o or 'at its end' in o, o[:400])
    # 2. find --scroll inside steps loads first and finds the end line (any case).
    rc, o, s = timed('steps', f'open {H}', 'press End', 'find "end of" --scroll')
    C.check('2 steps find "end of" --scroll: finds End of catalogue', 'End of catalogue' in o and '0 matches' not in o, o)
    # 3. look --scroll says the end was reached.
    rc, o, s = timed('look', H, '--scroll', '--for', 'No. 47', '--for', 'nothing like this')
    C.check('3 look --scroll: loads line says the page stopped growing', 'stopped growing' in o, o[:500])
    rc, o, s = timed('look', H, '--scroll')
    C.check('3 look --scroll with no --for: loads to the end', 'End of catalogue' in o and 'stopped growing' in o, o[-600:])
    # 4. query --nth past the end: next says the list stopped growing, not the same command.
    rc, o, s = timed('steps', f'open {H}', "query 'p.e' --nth 70 --scroll")
    C.check('4 query --nth 70 --scroll in steps: says the list has 61', '61' in o and 'stopped growing' in o, o)
    C.check('4 query --nth 70 --scroll: next does not repeat the command', "--nth 70 --scroll" not in o.split('next:')[-1] if 'next:' in o else True, o)
    # 5. form: a bare radio label.
    rc, o, s = timed('form', f'{A}/form8.html', 'Advanced Open Water', 'Number of dives=2', '--next', 'Next', '--submit', 'Confirm')
    C.check('5 form with a bare radio label: booked', rc == 0 and 'Booked: Advanced Open Water, 2 dives' in o, o)
    # 6. read --all is all (on its own and in steps).
    ct(l, 'open', f'{A}/long8.html')
    ct(l, 'snapshot')
    rc, o, s = timed('read', '--all')
    C.check('6 read --all: the whole page in one reply', 'answer is 7319' in o and 'more:' not in o and '%' not in o.split('---')[0], o[:300] + ' ... ' + o[-300:])
    rc, o, s = timed('steps', f'open {A}/long8.html', 'read --all')
    C.check('6 steps read --all: the whole page', 'answer is 7319' in o and 'more:' not in o, o[:300])
    # 7. find on a list: no entry repeated.
    ct(l, 'steps', f'open {H}', 'repeat 7: press End')
    rc, o, s = timed('find', 'No. 1')
    n12 = o.count('No. 12:')
    C.check('7 find "No. 1": No. 12 appears at most once', n12 <= 1, f'{n12} times | {o[:500]}')
    # Article: whole, compact, late fact kept.
    ct(l, 'open', f'{A}/article8.html')
    ct(l, 'snapshot')
    rc, o, s = timed('read', '--article', '--all')
    C.check('A article --all: late fact kept', 'terrier named Biscuit' in o, o[-400:])
    C.check('A article --all: no references, hatnote, contents or link sections', all(x not in o for x in ['Smith, J.', 'For other uses', 'Official site', 'Other lighthouses', 'Contents']), o[-800:])
    C.check('A article --all: progress says whole article', 'whole article' in o and 'of this page' not in o, o[:300])
    C.check('A article --all: no [edit]', '[edit]' not in o, '')
finally:
    l.stop()

out = C.done()
if len(sys.argv) > 1:
    json.dump(out, open(sys.argv[1], 'w'), indent=1)
