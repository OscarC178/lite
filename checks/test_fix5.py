"""fix5 tests (r9u): fewer AI turns and seconds, from the blind race's losses.

usage: LITE_BIN=... LITECTL=... python3 test_fix5.py OUT.json

Pages in out/pages on http://127.0.0.1:18805 (common.py):
  menu5.html     buttons "Programmes ▾", "Book a tour", "Contact us +", "Apply now",
                 "Apply later", a link "Our Events calendar"
  article5.html  a 60-paragraph article in <main>, a hidden 12,000-character donation
                 banner inside <main> (as Wikipedia has), a shown donation box, nav, footer
  form5.html     a four-step form in one document; step 3 is drawn 400 ms late and its
                 button is "Continue"; a radio group, a select, two checkboxes
  forma/formb    a two-page form: page 1 sends with a real page load (GET)
  scr5.html      an inline script that calls document.getElementById
Every check runs a real litectl against a real lite.
"""
import sys, os, json, re, time
from common import *  # noqa: F401,F403  (T, A, ct, start, Checks)

C = Checks('fix5')
l = start('fix5')
out = {}


def timed(*a, timeout=120):
    t0 = time.time()
    rc, o = ct(l, *a, timeout=timeout)
    return rc, o, time.time() - t0


try:
    # ---- 1. click by a name without its trailing symbol, at once
    rc, o, s = timed('steps', f'open {A}/menu5.html', 'click Programmes', 'click Course list', 'read')
    C.check('click Programmes clicks "Programmes ▾" (symbols ignored)', rc == 0 and 'Course list' in o, o)
    C.check('click Programmes: no 5 s wait (whole run < 4 s)', s < 4, f'{s:.1f} s')
    rc, o, s = timed('steps', f'open {A}/menu5.html', 'click contact US', 'read')
    C.check('click "contact US" clicks "Contact us +" (case and symbols ignored)', rc == 0 and 'Contact form open' in o, o)
    rc, o, s = timed('steps', f'open {A}/menu5.html', 'click Book', 'read')
    C.check('click Book clicks the only control starting with that word', rc == 0 and 'Tour booked' in o, o)
    rc, o, s = timed('click', 'Programmes')
    C.check('plain litectl click Programmes works too', rc == 0, o)
    # ---- ambiguous and held names fail at once with candidates
    rc, o, s = timed('steps', f'open {A}/menu5.html', 'click Apply')
    C.check('click Apply (two controls start with it) fails, lists both', rc == 1 and 'Apply now' in o and 'Apply later' in o and 'Applied' not in o, o)
    C.check('ambiguous name fails at once (< 3 s, no 5 s wait)', s < 3, f'{s:.1f} s')
    rc, o, s = timed('steps', f'open {A}/menu5.html', 'click Events')
    C.check('click Events (only inside "Our Events calendar") fails with that candidate', rc == 1 and 'Our Events calendar' in o, o)
    C.check('a name that a shown control holds fails at once (< 3 s)', s < 3, f'{s:.1f} s')

    # ---- 2. the whole article in one command
    ct(l, 'steps', f'open {A}/article5.html')
    rc, o, s = timed('read', '--article', '--all')
    C.check('read --article --all: first and last paragraph in one reply', rc == 0 and 'Paragraph 0 start' in o and 'Final paragraph end marker' in o, o[:300] + ' ... ' + o[-300:])
    C.check('read --article --all: every paragraph (0..59)', rc == 0 and all(f'Paragraph {i} end' in o for i in range(60)), [i for i in range(60) if f'Paragraph {i} end' not in o])
    C.check('read --article --all: no "more:" line', 'more:' not in o, o[:400])
    C.check('read --article --all: no banner, navigation or footer text', rc == 0 and 'Please donate' not in o and 'Donate today' not in o and 'Main menu link' not in o and 'Footer text omega' not in o,
            [w for w in ('Please donate', 'Donate today', 'Main menu link', 'Footer text omega') if w in o])
    rc, o, s = timed('steps', f'open {A}/article5.html', 'read --article --all')
    C.check('read --article --all inside steps: the whole article', rc == 0 and 'Paragraph 0 start' in o and 'Final paragraph end marker' in o and 'Please donate' not in o, o[-300:])

    # ---- 4. first look: no hidden banner text
    rc, o, s = timed('look', f'{A}/article5.html')
    # Only the one-line preview ("starting ...", 80 characters) of the hidden run may show.
    C.check('look: hidden donation banner text left out (at most a one-line preview)', rc == 0 and o.count('Please donate') <= 1 and o.count('Dear reader') <= 2, o[:500])
    C.check('look: says hidden text was left out', 'hidden text left out' in o, o[:500])
    C.check('look: the article text starts in the first answer', 'Paragraph 0 start' in o and 'Paragraph 5 end' in o, o[:500])
    rc, o, s = timed('look', f'{A}/article5.html', '--for', 'appeal line 7')
    C.check('look --for still finds words in the hidden text', rc == 0 and 'appeal line 7' in o, o[:500])
    rc, o, s = timed('find', 'appeal line 7')
    C.check('find still finds words in the hidden text', rc == 0 and 'matches: 1' in o, o[:400])

    # ---- 3. a four-step form in one command
    rc, o, s = timed('form', f'{A}/form5.html', 'Full name=Ada Lee', 'Email=ada@example.org', 'Plan=Gold', 'Send me news=on',
                     'Group size=6-10', 'Postcode=NW6 1AA', 'I agree to the terms=on', '--submit', 'Send')
    C.check('form: four steps (late step, Continue, radio, select, boxes) in one command',
            rc == 0 and 'Thank you, Ada Lee: Gold, news yes, group 6-10, postcode NW6 1AA, email ada@example.org, ref FX-55' in o, o)
    C.check('form: says what it filled on each page', 'page 3:' in o and 'pressed "Continue"' in o, o)
    rc, o, s = timed('form', f'{A}/forma.html', 'City=Leeds', 'Country=Wales', '--submit', 'Save')
    C.check('form across a real page load (GET) and a Save button', rc == 0 and 'Saved Leeds in Wales, ref TP-9' in o, o)
    rc, o, s = timed('form', f'{A}/form5.html', 'Full name=Ada', 'Shoe size=9')
    C.check('form: a field that is on no page fails, naming it', rc == 1 and 'Shoe size=9' in o, o)
    rc, o, s = timed('steps', f'open {A}/form5.html', 'fill "Full name" Bo', 'click Next', 'fill Plan Silver', 'snapshot')
    C.check('earlier way (steps) still works', rc == 0 and 'Silver' in o, o[-400:])

    # ---- 5. scripts --for a browser built-in
    ct(l, 'steps', f'open {A}/scr5.html')
    rc, o, s = timed('scripts', '--for', 'getElementById')
    C.check('scripts --for getElementById: exit 0, says it is built in, shows uses', rc == 0 and 'built into the browser' in o and "getElementById('x')" in o, f'rc={rc} {o}')
    rc, o, s = timed('scripts', '--for', 'show')
    C.check('scripts --for show: the page function still found', rc == 0 and 'function show' in o, o)
    rc, o, s = timed('scripts', '--for', 'nopeFunc')
    C.check('scripts --for a name nobody uses still fails (exit 1)', rc == 1, o)
finally:
    l.stop()

out = C.done()
if len(sys.argv) > 1:
    json.dump(out, open(sys.argv[1], 'w'), indent=1)
