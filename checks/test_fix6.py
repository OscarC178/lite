"""fix6 tests (r9u): the six places the blind race lost time, on pages of our own.

usage: LITE_BIN=... LITECTL=... python3 test_fix6.py OUT.json

Pages in out/pages on http://127.0.0.1:18806 (common.py):
  menu6.html     "Menu ▾" button; nested menu whose openers are <span data-sub aria-haspopup>
                 "Records ▸" / "Wind ▸" (one, "Tides ▸", has only cursor:pointer); leaves are
                 <a data-page> with no href; one document click handler closes the menu
  sort6.html     a table whose "Altitude (m)" button re-sorts the rows (toggles)
  frames6.html   a button in one iframe (and one on the top page) that changes another
                 iframe's src
  article6.html  site chrome text in the same wrapper as the h1 and the h2 headings
  scroll6.html   entries loaded on scroll: <h3>Name</h3><p>Type ... Crew saved</p>, and
                 every other one as two display:block spans
  region6.html   <label>Region: <select>...</select></label>
  fare6.html     a button whose script fetches a mistyped file name
Every check runs a real litectl against a real lite.
"""
import sys, os, json, re, time
from common import *  # noqa: F401,F403  (T, A, ct, start, Checks)

C = Checks('fix6')
l = start('fix6')


def timed(*a, timeout=120):
    t0 = time.time()
    rc, o = ct(l, *a, timeout=timeout)
    return rc, o, time.time() - t0


def ref_of(out, pat):
    """The ref number on the first line of `out` that matches regex `pat` (or None)."""
    for line in out.splitlines():
        if re.search(pat, line):
            m = re.search(r'\[(\d+)\]', line)
            if m:
                return m.group(1)
    return None


try:
    # ---- 1. nested menu with span openers and a closing document handler
    rc, o, s = timed('steps', f'open {A}/menu6.html', 'click Menu', 'click Records', 'click Wind', 'click "Strongest gust"', 'read')
    C.check('menu: steps Menu > Records > Wind > "Strongest gust" > read gives the record', rc == 0 and '112 knots' in o, o)
    C.check('menu: the whole run takes under 6 s (no 5 s name wait)', s < 6, f'{s:.1f} s')
    rc, o, s = timed('steps', f'open {A}/menu6.html', 'click Menu', 'snapshot')
    C.check('menu: snapshot with the menu open lists the span opener "Records ▸"', rc == 0 and re.search(r'\[\d+\] \S+ "Records ▸"', o), o)
    rc, o, s = timed('steps', f'open {A}/menu6.html', 'click Menu', 'click Records', 'click Tides', 'click "Highest water"', 'read')
    C.check('menu: an opener with only cursor:pointer (no aria) is clicked by name too', rc == 0 and '6.1 m' in o, o)
    # click on the <li> (from query) opens its submenu instead of closing the menu
    ct(l, 'steps', f'open {A}/menu6.html', 'click Menu')
    rc, q = ct(l, 'query', 'li', '--attrs')
    li = ref_of(q, r'li "Records ▸"')
    rc, o, s = timed('click', li or '0')
    C.check('menu: click on the <li> "Records ▸" (query ref) opens the submenu, menu stays open', rc == 0 and 'Wind' in o and 'text_gone' not in o, f'li={li} {o}')
    # a hidden ref says which control opens it, by ref
    ct(l, 'steps', f'open {A}/menu6.html', 'click Menu')
    rc, q = ct(l, 'query', 'li', '--attrs')
    wind = ref_of(q, r'li "Wind ▸.*\(hidden\)')
    rc, o, s = timed('click', wind or '0')
    m = re.search(r'litectl click (\d+)', o)
    C.check('menu: click on a hidden item names the ref that opens it', rc == 1 and 'hidden' in o and m and m.group(1) != wind, f'wind={wind} {o}')
    if m:
        rc2, o2 = ct(l, 'click', m.group(1))
        C.check('menu: that ref opens the submenu', rc2 == 0 and 'Wind' in o2, o2)
    else:
        C.check('menu: that ref opens the submenu', False, 'no ref given')

    # ---- 2. re-sorted rows and a changed iframe are changes
    ct(l, 'steps', f'open {A}/sort6.html')
    rc, o, s = timed('steps', 'click "Altitude (m)"', 'read --all')
    C.check('sort: first click does not say "no visible change"', rc == 0 and 'no visible change' not in o, o)
    C.check('sort: first click says the rows were re-ordered', 'reordered' in o, o)
    rc, o, s = timed('steps', 'click "Altitude (m)"', 'read --all')
    C.check('sort: second click does not say "no visible change" either', rc == 0 and 'no visible change' not in o and 'reordered' in o, o)
    rc, o, s = timed('steps', f'open {A}/frames6.html', 'snapshot')
    fb = ref_of(o, r'"Load card one"')
    rc, o, s = timed('click', fb or '0')
    C.check('frame: a frame button that changes another iframe\'s src is not "no visible change"', rc == 0 and 'no visible change' not in o and 'card1' in o, f'ref={fb} {o}')
    rc, o, s = timed('steps', 'click "Show card two"')
    C.check('frame: a top button that changes an iframe\'s src says so', rc == 0 and 'no visible change' not in o and 'card2' in o, o)

    # ---- 3. read --section by the refs that outline prints
    ct(l, 'steps', f'open {A}/article6.html')
    rc, o = ct(l, 'outline')
    inc = ref_of(o, r'## Incidents')
    races = ref_of(o, r'## Bell Rock Races')
    rc, o, s = timed('read', '--section', inc or '0')
    C.check('section: read --section REF (outline ref of "## Incidents") gives that section', rc == 0 and 'Incident marker' in o and 'Race marker' not in o, f'ref={inc} {o[:400]}')
    rc, o, s = timed('read', '--section', races or '0')
    C.check('section: read --section REF of "## Bell Rock Races" too', rc == 0 and 'Race marker' in o and 'Incident marker' not in o, f'ref={races} {o[:400]}')
    rc, o, s = timed('read', '--section', 'Incidents')
    C.check('section: read --section by heading words still works', rc == 0 and 'Incident marker' in o, o[:300])

    # ---- 4. find on scroll-loaded entries gives the whole entry, heading and detail apart
    rc, o, s = timed('steps', f'open {A}/scroll6.html', 'until text "Entry 103": press End', 'find "Entry 103"')
    C.check('find: the whole entry line (to "Crew saved: N")', rc == 0 and re.search(r'Entry 103: Vessel 103 Northern Trader.*Crew saved: 5', o), o[-600:])
    C.check('find: heading and detail not run together ("TraderType")', 'TraderType' not in o, o[-600:])
    rc, o, s = timed('find', 'Entry 104')
    C.check('find: two block spans read apart ("Vessel 104 Type", not "Vessel 104Type")', rc == 0 and 'Vessel 104Type' not in o and 'Crew saved: 4' in o, o[-600:])

    # ---- 5. a label with a trailing colon, copied from the snapshot
    rc, o, s = timed('steps', f'open {A}/region6.html', 'fill Region: Cairngorms', 'read')
    C.check('fill: "fill Region: Cairngorms" (label copied with its colon) works', rc == 0 and 'Region set: Cairngorms' in o, o)
    rc, o, s = timed('steps', f'open {A}/region6.html', 'fill Region Borders', 'read')
    C.check('fill: "fill Region Borders" still works', rc == 0 and 'Region set: Borders' in o, o)

    # ---- 6. scripts --for a plain word inside a string
    rc, o, s = timed('steps', f'open {A}/fare6.html', 'click Show fares')
    rc, o, s = timed('scripts', '--for', 'fare')
    C.check('scripts --for fare: exit 0 and shows the fetched file name', rc == 0 and 'fare-table.jsn' in o, f'rc={rc} {o}')
finally:
    l.stop()

out = C.done()
if len(sys.argv) > 1:
    json.dump(out, open(sys.argv[1], 'w'), indent=1)
