#!/usr/bin/env python3
"""prod9 test, the owner's three window items (H1-H3), through lite's test hooks (no
real mouse: the machine has no tool to inject pointer or wheel events).

 H1 the address bar is empty on lite's home page (new tab) and on about:blank, with a
    placeholder; a web page still shows its address
 H2 one click on the address bar when it is not focused selects the whole address
    (`ui-addr-click blur`: the view takes focus first, then GTK's focus + caret
    placement on release, then lite's release handling); a second click while focused
    places the caret (no selection)
 H3 one wheel notch (`ui-wheel 1`) scrolls a long page by at least 100 CSS px at once
    (the page reports its scrollY to the server)
usage: LITE_BIN=... LITECTL=... python3 test_prod9_human.py OUT.json
"""
import json, re, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
C = Checks('prod9_human')
p6srv.serve()
l = T.Lite('human9', [])  # no address: lite's own home page in the first tab


def q(cmd, *a):
    try:
        return l.ctl(cmd, *a)
    except Exception as e:  # noqa: BLE001
        return {'ok': False, 'error': repr(e)}


def show(url, title):
    q('open', url)
    time.sleep(2)
    tabs = q('tabs', '--all').get('tabs', [])
    ids = [t['id'] for t in tabs if title in (t.get('title') or '') or url in (t.get('uri') or '')]
    if ids:
        q('ui-tab', ids[-1])
        time.sleep(1)
    return ids[-1] if ids else None


try:
    time.sleep(2)
    home = q('ui-addr')
    show('about:blank', 'about:blank')
    blank = q('ui-addr')
    show(p6srv.url(2, '/plain?n=h1'), 'Plain h1')
    page = q('ui-addr')
    C.check('H1 address bar empty on the home page and about:blank; a web page shows its address',
            home.get('text') == '' and blank.get('text') == '' and 'plain?n=h1' in (page.get('text') or ''),
            (home, blank, page))

    one = q('ui-addr-click', 'blur')
    two = q('ui-addr-click')
    n = one.get('len')
    C.check('H2 one click on an unfocused bar selects the whole address; a second click places the caret',
            one.get('ok') and one.get('selected') == [0, n] and n and not two.get('selected'), (one, two))

    show(p6srv.url(3, '/long'), 'Long')
    time.sleep(1)
    before = len(p6srv.hits('/hit?page=long'))
    w = q('ui-wheel', '1')
    time.sleep(1.5)
    ys = [int(re.search(r'y=(\d+)', h).group(1)) for h in p6srv.hits('/hit?page=long')[before:]]
    C.check('H3 one wheel notch scrolls at least 100 px at once', w.get('ok') and ys and ys[-1] >= 100, (w, ys))
finally:
    l.stop()
out = C.done()
json.dump(out, open(OUT, 'w'), indent=1)
