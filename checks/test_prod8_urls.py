#!/usr/bin/env python3
"""prod8 test, tester 5 items 1 and 2 (runs/r83/breaker/tmp/restart2.sh, honesty.sh).

 1 `form URL ...` right after 3 `open`s of pages still loading: the fields go to URL's
   page, never to the loading page (3 runs). The loading page (/slowform) has a Thing
   field of its own, so a wrong landing shows in the server's hit log as page=slow.
 1b the same for `look URL 'fill Thing=..' 'click Send it'` and
   `steps 'open URL' 'fill Thing ..' 'click Send it'`.
 2 `form "http://.../formpage?n=7&want=7" 'Thing=q7'`: the address is an address, not a
   field (it has '=' in it).
Each case is checked from the server's hit log: /hit?page=form-K&thing=VALUE.
usage: LITE_BIN=... LITECTL=... python3 test_prod8_urls.py OUT.json
"""
import json, sys, time, urllib.parse
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
C = Checks('prod8_urls')
p6srv.serve()
l = T.Lite('urls', ['about:blank'])
E = {'LITE_SESSION': 'urls1'}
U = lambda p: p6srv.url(6, p)


def sent(page, value):
    """Hits of the form on `page` with thing=value."""
    want = f'page={page}&thing={urllib.parse.quote_plus(value)}'
    return [h for h in p6srv.hits('/hit?') if want in h]


def wrong(value):
    return [h for h in p6srv.hits('/hit?') if 'page=slow' in h and urllib.parse.quote_plus(value) in h]


try:
    for k in (1, 2, 3):
        for i in range(3):  # tester's case: several opens, the last still loading
            ct(l, 'open', U(f'/slowform?s=4&k={k}&i={i}'), env=E)
        c, t = ct(l, 'form', U(f'/formpage/{k}'), f'Thing=q{k}', '--submit', 'Send it', env=E, timeout=90)
        time.sleep(0.5)
        C.check(f'1.{k} form URL right after open of a loading page acts on URL only',
                c == 0 and sent(f'form-{k}', f'q{k}') and not wrong(f'q{k}'), (c, t[-400:], p6srv.hits('/hit?')[-3:]))
        time.sleep(5)  # let the slow page finish before the next round

    for i in range(3):
        ct(l, 'open', U(f'/slowform?s=4&k=4&i={i}'), env=E)
    c, t = ct(l, 'look', U('/formpage?n=4'), 'fill Thing q4', 'click Send it', env=E, timeout=90)
    time.sleep(0.5)
    C.check('1b look URL after open of a loading page acts on URL only',
            c == 0 and sent('form-4', 'q4') and not wrong('q4'), (c, t[-400:]))
    time.sleep(5)

    for i in range(3):
        ct(l, 'open', U(f'/slowform?s=4&k=5&i={i}'), env=E)
    c, t = ct(l, 'steps', f'open {U("/formpage?n=5")}', 'fill Thing q5', 'click Send it', env=E, timeout=90)
    time.sleep(0.5)
    C.check('1c steps open URL after open of a loading page acts on URL only',
            c == 0 and sent('form-5', 'q5') and not wrong('q5'), (c, t[-400:]))
    time.sleep(5)

    c, t = ct(l, 'form', U('/formpage?n=7&want=7'), 'Thing=q7', '--submit', 'Send it', env=E, timeout=90)
    time.sleep(0.5)
    C.check('2 form "URL?a=b" is read as an address, not a field', c == 0 and sent('form-7', 'q7'), (c, t[-400:]))
finally:
    l.stop()

out = C.done()
json.dump(out, open(OUT, 'w'), indent=1)
