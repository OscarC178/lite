"""fix9 test (r9u): the race's slow places, on local pages (out/pages).

usage: LITE_BIN=... LITECTL=... python3 test_fix9.py OUT.json
1 list9.html: 10 entries "N. Name" per scroll for 6 pages, a status line that never
  changes, a timer that throws every 300 ms (status is window.status).
2 form9.html: three pages, an age-group select, a long checkbox label whose deciding
  words ("code of conduct") come after 60 characters.
3 btn9.html + btn9.js: the button calls formatSlot; the script defines formatSlots.
4 menu9.html: a closed Tools menu whose items are hidden.
5 article9.html: a long article; the wanted sentence has "(0.9 m)" in it.
6 quit: litectl quit returns only once lite's starter (systemd-run) has gone.
"""
import sys, json, time
from common import *  # noqa: F401,F403

C = Checks('fix9')
l = start('fix9')


def timed(*a):
    t0 = time.time()
    rc, o = ct(l, *a, timeout=120)
    return rc, o, time.time() - t0


try:
    # 1. Scroll list: "No. 47" finds "47. ..." by its number; the end of the page is shown;
    #    the repeated timer error is printed once.
    rc, o, s = timed('look', f'{A}/list9.html', '--scroll', '--for', 'No. 47', '--for', 'Total', '--for', 'entries', '--limit', '2500')
    C.check('1 look --for "No. 47": entry 47 given (number alone)', '47. ' in o and 'Year 1947' in o, o[:900])
    C.check('1 look: the count line says the number alone was used', 'the number 47 alone' in o, o[:600])
    C.check('1 look: a word with no match shows the end of the page (entry 60)', 'end of page' in o and 'Year 1960' in o, o[-900:])
    n = o.count('(list9.html:28)')  # one console line per distinct error
    C.check('1 look: the repeated page error is printed once', n == 1 and 'times)' in o, f'{n} times | {o[-600:]}')

    # 2. Form: the long checkbox label is matched by its late words; a bare option is a select value.
    rc, o, s = timed('form', f'{A}/form9.html', 'Full name=Ada Lee', 'Postcode=NW6 1AA', '65 or over',
                     'Region=North', 'Permit length=30 days', 'detecting club=on', 'code of conduct=on', '--next', 'Next', '--submit', 'Apply')
    C.check('2 form: bare "65 or over" and "code of conduct=on": permit issued in one command',
            rc == 0 and 'Permit issued to Ada Lee (NW6 1AA), 65 or over, North, 30 days.' in o, o[:1200])
    ct(l, 'open', f'{A}/form9.html')
    ct(l, 'snapshot')
    ct(l, 'steps', 'fill "Full name" Ada', 'fill Postcode X', 'fill "Age group" "18 to 64"', 'click Next', 'fill Region South', 'fill "Permit length" "7 days"', 'click Next')
    rc, o, s = timed('snapshot')
    C.check('2 snapshot: the long checkbox label shows its late words', 'code of conduct' in o, o[-700:])

    # 3. A button whose handler calls a misspelt name: one look command gives the cause.
    rc, o, s = timed('look', f'{A}/btn9.html', 'click Show next tours', 'console')
    C.check('3 look ... console: no web search for "console"', 'duckduckgo' not in o.lower() and 'title: console' not in o, o[:600])
    C.check('3 look ... console: the similar function formatSlots and its code are shown', 'formatSlots' in o and 'Tour at' in o, o[-1200:])
    rc, o, s = timed('steps', f'open {A}/btn9.html', 'try click Show next tours', 'console')
    C.check('3 steps ... console: the similar function code is shown', 'formatSlots' in o and 'Tour at' in o, o[-1200:])
    rc, o, s = timed('look', f'{A}/btn9.html', 'consol')
    C.check('3 look with a bare word that is not an address: refused, nothing opened', rc == 1 and 'not an address' in o, o[:400])

    # 4. Closed menu: the snapshot (and look) name the hidden items.
    rc, o, s = timed('look', f'{A}/menu9.html', 'snapshot')
    C.check('4 look snapshot: the closed Tools menu lists its items', 'Export CSV' in o and 'Archive records' in o and 'collapsed' in o, o[:900])
    rc, o, s = timed('look', f'{A}/menu9.html')
    C.check('4 look: the short hidden menu text is shown whole', 'Archive records' in o, o[:900])

    # 5. Long article: the wanted sentence is whole (not cut at "0.").
    rc, o, s = timed('look', f'{A}/article9.html', '--for', 'suspender', '--for', 'feet')
    C.check('5 look --for feet: the sentence is whole across "0.9"', '3 feet (0.9 m) at the centre' in o, o[:1500])
    rc, o, s = timed('look', f'{A}/article9.html', '--for', 'cables', '--for', 'length', '--for', 'feet')
    i9, i162 = o.find('(0.9 m) at the centre'), o.find('162 cables')
    C.check('5 look --for cables/length/feet: the sentence holding most words comes before the lead', i9 >= 0 and (i162 < 0 or i9 < i162), f'{i9} {i162} | {o[:900]}')
finally:
    pass

# 6. quit: the starter has gone when quit returns (separate check on the same lite).
try:
    t0 = time.time()
    rc, o = ct(l, 'quit', timeout=30)
    gone = l.proc.poll() is not None
    if not gone:
        time.sleep(0.3)
    C.check('6 quit: lite and its starter have gone when quit returns', gone, f'rc {rc} {o.strip()} after {time.time() - t0:.2f} s; proc {l.proc.poll()}')
    C.check('6 quit: under 6 s', time.time() - t0 < 6, f'{time.time() - t0:.2f} s')
finally:
    l.stop()

out = C.done()
if len(sys.argv) > 1:
    json.dump(out, open(sys.argv[1], 'w'), indent=1)
