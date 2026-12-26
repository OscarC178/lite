"""prod1 test, problem 1: `litectl tab N` must always answer, even when the page has stopped
drawing (the WebKit fault described in DEVELOPING.md "Pages that stop drawing").

usage: LITE_BIN=... LITECTL=... python3 test_prod1_tab.py OUT.json
Needs the internet: the fault only shows on some heavy real sites (Sky Sports, eBay search);
no local page made it happen. LITE_FREEZE_MB=1 makes lite put every hidden tab to sleep at
once, so the fault is reached the same way each time.
1 control: a local page, switch away and back: answered quickly, drawn.
2 Sky Sports in a new tab after another tab slept: `tab N` (the shown tab) answers within
  10 s (fix10: no answer; it waited for a frame for ever). prod1 says drawn: false.
3 Sky Sports woken from sleep (the blind tester's case): `tab N` answers within 10 s.
4 the window path (`ui-tab`, the same as clicking the tab): lite's log says it answered
  the switch without a frame, i.e. the warning bar was shown.
5 the page still answers `read` straight after (the tab is not dead).
"""
import sys, json, time, socket
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
SKY = 'https://www.skysports.com/'
C = Checks('prod1_tab')
serve()
l = T.Lite('prod1tab', ['about:blank'], env={'LITE_FREEZE_MB': '1'})


def tab(n, limit=10):
    """`tab N` over the socket with a time limit; returns (reply or 'NO REPLY', seconds)."""
    t0 = time.time()
    try:
        r = l.ctl('tab', n, timeout=limit)
    except (socket.timeout, TimeoutError):
        r = 'NO REPLY'
    return r, round(time.time() - t0, 2)


try:
    # 1. Control: local page.
    a = l.ctl('open', f'{A}/')['tab']
    time.sleep(2)
    w = l.ctl('open', 'https://en.wikipedia.org/wiki/Tea')['tab']
    time.sleep(4)
    r, s = tab(a)
    C.check('1 control: local tab answered within 10 s', r != 'NO REPLY' and r.get('ok'), (r, s))
    C.check('1 control: local tab drew (no drawn:false)', r != 'NO REPLY' and r.get('drawn', True) is True, r)
    print('   control switch', s, 's', flush=True)

    # 2. New Sky tab after other tabs slept.
    sky = l.ctl('open', SKY)['tab']
    time.sleep(8)
    r, s = tab(sky)
    C.check('2 new Sky tab after a sleep: `tab N` answered within 10 s', r != 'NO REPLY', (r, s))
    print('   new Sky tab: reply', str(r)[:300], 'in', s, 's', flush=True)

    # 3. Sky woken from sleep.
    r, s = tab(w)
    time.sleep(3)
    r, s = tab(sky)
    C.check('3 Sky woken from sleep: `tab N` answered within 10 s', r != 'NO REPLY', (r, s))
    print('   woken Sky tab: reply', str(r)[:300], 'in', s, 's', flush=True)
    stalled = r != 'NO REPLY' and r.get('drawn') is False

    # 4. Window path.
    tab(w)
    time.sleep(3)
    l.ctl('ui-tab', sky)
    time.sleep(9)
    log = open(l.log.name, encoding='utf-8', errors='replace').read()
    said = f'tab {sky}: no frame drawn' in log or f'tab {sky}: page stopped drawing' in log
    C.check('4 window click on a frozen tab: lite noticed (warning bar shown)' if stalled else
            '4 window click: (page drew this time; nothing to warn about)', said or not stalled,
            [x for x in log.splitlines() if f'tab {sky}:' in x][-5:])

    # 5. The page itself still answers.
    rc, o = ct(l, 'read')
    C.check('5 the frozen tab still answers `read`', rc == 0 and len(o) > 200, o[:200])
finally:
    l.stop()
res = C.done()
res['stalled_seen'] = stalled if 'stalled' in dir() else None
json.dump(res, open(OUT, 'w'), indent=1)
