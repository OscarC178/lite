"""prod1 test, problem 2: local history, address-bar suggestions, history window,
`litectl history`, LITE_HISTORY=off, and the window's Back/Forward buttons.

usage: LITE_BIN=... LITECTL=... python3 test_prod1_history.py OUT.json
Local pages (out/pages on 127.0.0.1) except one address-bar search, which goes to
DuckDuckGo's plain HTML search (a plain search, allowed by lab/RULES.md).
1 visits: form10 twice, long10 once, /data (a server redirect to /data/), a failed load
  (port 1), about:blank. `litectl history` lists form10 (2x), long10 (1x), /data/,
  and NOT /data, the failed address, about:blank.
2 a search typed into the address bar (ui-type + ui-key Return) is recorded as words.
3 history.json is in the profile folder and owner-only (0600).
4 after a restart on the same profile the history is still there.
5 suggestions: typing "127.0.0.1" lists form10 before long10 (more visits); typing
  "kettle" offers the earlier search; Down/Up move the choice; Escape closes the list;
  Down + Return goes to the chosen page.
6 the history window (Ctrl+H's function) opens with rows.
7 --find, --remove one, --clear (the file is emptied too).
8 bounded: a history.json with 5,100 recent entries and 3 older than 90 days comes back
  with 5,000, none of the old ones.
9 LITE_HISTORY=off: nothing recorded, no file written, no suggestions, the command says off.
10 Back and Forward buttons (ui-click, the same as clicking them) move through the tab's
  pages.
Not tested: real key presses and mouse clicks (no trusted input here); the window-level
Alt+Left/Right shortcut (the handler is the same go_back/go_forward as the buttons).
"""
import sys, json, time, stat
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
C = Checks('prod1_history')
serve()
P = os.path.join(T.RUN, f'profile-prod1hist-{int(time.time())}')


def shown_uri(l):
    r = l.ctl('tabs', '--long')
    for t in r.get('tabs', []):
        if t.get('vis') or t.get('shown') or t.get('current'):
            return t.get('uri') or t.get('url') or ''
    return (r.get('tabs') or [{}])[0].get('uri', '')


def hist(l, *a):
    """`history` over the socket; adds 'pages' {url: {visits, title}} and 'searches'
    [{words, count}] parsed from its lines ("time | Nx | title | address")."""
    h = l.ctl('history', *a)
    pages, searches = [], []
    for line in h.get('lines', []):
        parts = line.split(' | ')
        if len(parts) < 4:
            continue
        n, title, last = int(parts[1].rstrip('x')), ' | '.join(parts[2:-1]), parts[-1]
        if title == 'search':
            searches.append({'words': last, 'count': n})
        else:
            pages.append({'url': last, 'visits': n, 'title': title})
    h['pages'], h['searches'] = pages, searches
    return h


def go(l, url, wait=1.5):
    l.ctl('go', url)
    time.sleep(wait)


l = T.Lite('prod1hist', ['about:blank'], profile=P)
try:
    go(l, f'{A}/form10.html')
    go(l, f'{A}/long10.html')
    go(l, f'{A}/form10.html')
    go(l, f'{A}/data')            # 301 -> /data/
    go(l, 'http://127.0.0.1:1/', 2.5)  # refused: a failed load
    go(l, 'about:blank')
    time.sleep(3)  # the file is written 2 s after a change
    h = hist(l, '50')
    pages = {p['url']: p for p in h.get('pages', [])}
    C.check('1 history command answers', h.get('ok'), h)
    C.check('1 form10 recorded with 2 visits', pages.get(f'{A}/form10.html', {}).get('visits') == 2, list(pages.values())[:6])
    C.check('1 long10 recorded once, with its title', pages.get(f'{A}/long10.html', {}).get('visits') == 1 and 'Lantern' in pages.get(f'{A}/long10.html', {}).get('title', ''), pages.get(f'{A}/long10.html'))
    C.check('1 redirect: final /data/ recorded, in-between /data not', f'{A}/data/' in pages and f'{A}/data' not in pages, list(pages))
    C.check('1 failed load not recorded', not any(u.startswith('http://127.0.0.1:1/') for u in pages), list(pages))
    C.check('1 about:blank not recorded', 'about:blank' not in pages, list(pages))

    # 2. Address-bar search.
    st = l.ctl('ui-type', 'kettle prices uk')
    l.ctl('ui-key', 'Return')
    time.sleep(4)
    h = hist(l, '50')
    words = [s['words'] for s in h.get('searches', [])]
    C.check('2 address-bar search recorded as words', 'kettle prices uk' in words, h.get('searches'))

    # 3. The file.
    f = os.path.join(P, 'history.json')
    time.sleep(2.5)
    mode = stat.S_IMODE(os.stat(f).st_mode) if os.path.exists(f) else None
    C.check('3 history.json in the profile, mode 0600', mode == 0o600, oct(mode) if mode else 'missing')
finally:
    l.stop()

# 4. Restart on the same profile.
l = T.Lite('prod1hist2', ['about:blank'], profile=P)
try:
    h = hist(l, '50')
    urls = [p['url'] for p in h.get('pages', [])]
    C.check('4 after restart: pages still there', f'{A}/form10.html' in urls and f'{A}/long10.html' in urls, urls)
    C.check('4 after restart: search still there', any(s['words'] == 'kettle prices uk' for s in h.get('searches', [])), h.get('searches'))

    # 5. Suggestions.
    s = l.ctl('ui-type', '127.0.0.1')
    items = s.get('items', [])
    C.check('5 typing shows the list', s.get('open') and len(items) >= 2, s)
    fi = items.index(f'{A}/form10.html') if f'{A}/form10.html' in items else 99
    li = items.index(f'{A}/long10.html') if f'{A}/long10.html' in items else 99
    C.check('5 more-visited form10 ranks above long10', fi < li < 99, items)
    s = l.ctl('ui-type', 'kettle')
    C.check('5 earlier search is offered', 'search: kettle prices uk' in s.get('items', []), s)
    l.ctl('ui-type', '127.0.0.1')
    k1 = l.ctl('ui-key', 'Down')
    k2 = l.ctl('ui-key', 'Down')
    k3 = l.ctl('ui-key', 'Up')
    C.check('5 Down, Down, Up moves the choice 0, 1, 0', (k1.get('selected'), k2.get('selected'), k3.get('selected')) == (0, 1, 0), (k1, k2, k3))
    k = l.ctl('ui-key', 'Escape')
    C.check('5 Escape closes the list', k.get('open') is False and k.get('used') is True, k)
    s = l.ctl('ui-type', '127.0.0.1')
    first = (s.get('items') or [''])[0]
    l.ctl('ui-key', 'Down')
    k = l.ctl('ui-key', 'Return')
    time.sleep(2)
    C.check('5 Down + Return goes to the chosen page', shown_uri(l) == first and k.get('open') is False, (first, shown_uri(l), k))

    # 6. History window.
    w = l.ctl('ui-history')
    C.check('6 history window opens with rows', w.get('open') and w.get('rows', 0) >= 4, w)
    l.ctl('ui-history', 'close')

    # 7. find / remove / clear.
    h = hist(l, '--find', 'lantern')
    C.check('7 --find lantern gives long10 only', [p['url'] for p in h.get('pages', [])] == [f'{A}/long10.html'], h.get('pages'))
    r = hist(l, '--remove', f'{A}/long10.html')
    h = hist(l, '50')
    C.check('7 --remove takes one page out', r.get('ok') and f'{A}/long10.html' not in [p['url'] for p in h.get('pages', [])], (r, h.get('pages')))
    r = hist(l, '--clear')
    h = hist(l, '50')
    hf = os.path.join(P, 'history.json')
    data = json.load(open(hf)) if os.path.exists(hf) else {'pages': ['(no file)'], 'searches': []}
    C.check('7 --clear empties history and the file', r.get('ok') and h.get('count') == 0 and not data['pages'] and not data['searches'], (r, h.get('count'), len(data['pages'])))
    s = l.ctl('ui-type', '127.0.0.1')
    C.check('7 after clear: no suggestions', not s.get('items'), s)
finally:
    l.stop()

# 8. Bounded.
PB = os.path.join(T.RUN, f'profile-prod1histb-{int(time.time())}')
os.makedirs(PB, exist_ok=True)
now = int(time.time())
pages = [{'url': f'https://e{i}.example/', 'title': f'e{i}', 'first': now - i, 'last': now - i, 'visits': 1} for i in range(5100)]
pages += [{'url': f'https://old{i}.example/', 'title': 'old', 'first': 0, 'last': now - 91 * 86400, 'visits': 40} for i in range(3)]
json.dump({'version': 1, 'pages': pages, 'searches': [{'words': 'ancient', 'first': 0, 'last': now - 100 * 86400, 'count': 9}]}, open(os.path.join(PB, 'history.json'), 'w'))
l = T.Lite('prod1histb', ['about:blank'], profile=PB)
try:
    h = hist(l, '6000')
    e0 = hist(l, '--find', 'e0.example/')
    e_last = hist(l, '--find', 'e5099.example')
    olds = hist(l, '--find', 'old')
    anc = hist(l, '--find', 'ancient')
    C.check('8 bounded to 5,000 pages, newest kept', h.get('total') == 5000 and e0.get('total') == 1 and e_last.get('total') == 0, (h.get('total'), h.get('matches'), e0.get('total'), e_last.get('total')))
    C.check('8 entries older than 90 days dropped (pages and searches)', olds.get('total') == 0 and anc.get('total') == 0, (olds.get('lines'), anc.get('lines')))
    C.check('8 long answers are cut to whole lines and say so', 0 < len(h.get('lines', [])) < 5000 and 'more' in h, (len(h.get('lines', [])), h.get('more')))
finally:
    l.stop()

# 9. LITE_HISTORY=off.
PO = os.path.join(T.RUN, f'profile-prod1histoff-{int(time.time())}')
l = T.Lite('prod1histoff', ['about:blank'], profile=PO, env={'LITE_HISTORY': 'off'})
try:
    go(l, f'{A}/form10.html')
    go(l, f'{A}/long10.html')
    l.ctl('ui-type', 'kettle off test')
    l.ctl('ui-key', 'Return')
    time.sleep(3)
    h = hist(l)
    C.check('9 off: the command says history is off', h.get('ok') is False and 'off' in h.get('error', ''), h)
    C.check('9 off: no history file written', not os.path.exists(os.path.join(PO, 'history.json')), os.listdir(PO))
    s = l.ctl('ui-type', '127.0.0.1')
    C.check('9 off: no suggestions', not s.get('items'), s)

    # 10. Back / Forward buttons (history off does not matter for these).
    go(l, f'{A}/form10.html')
    go(l, f'{A}/long10.html')
    b = l.ctl('ui-click', 'back')
    time.sleep(1.5)
    u1 = shown_uri(l)
    f2 = l.ctl('ui-click', 'forward')
    time.sleep(1.5)
    u2 = shown_uri(l)
    C.check('10 Back button goes to the previous page', u1 == f'{A}/form10.html', (b, u1))
    C.check('10 Forward button goes forward again', u2 == f'{A}/long10.html', (f2, u2))
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
