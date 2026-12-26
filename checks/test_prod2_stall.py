"""prod2 test: after a tab has been put to sleep, pages that list capture devices
(Sky Sports, eBay search, Argos search) must still draw frames in new tabs.

usage: LITE_BIN=... LITECTL=... python3 test_prod2_stall.py OUT.json [ROUNDS]
Needs the internet (real sites; plain searches only, nothing signed in or sent).
Runs real lite through app/run.sh with --debug (for `eval`) and LITE_FREEZE_MB=1, so
every hidden tab is put to sleep (its web process ended) straight away.
Setup: open Wikipedia, then a local page, so the Wikipedia tab goes to sleep; check one
tab really is asleep. Then ROUNDS (default 10) times: open the next failing site in a
new tab, wait 8 s, ask the page 4 times whether requestAnimationFrame fires within
500 ms, and close the tab (closing ends another web process, as in real use).
A round passes when every probe fired. prod1 (WebKit's media stream on): frames stop.
prod2 (media stream off): frames keep coming.
"""
import sys, json, time
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
ROUNDS = int(sys.argv[2]) if len(sys.argv) > 2 else 10
SITES = ['https://www.skysports.com/',
         'https://www.ebay.co.uk/sch/i.html?_nkw=kettle',
         'https://www.argos.co.uk/search/kettle/']
RAF = ("return await Promise.race([new Promise(r => requestAnimationFrame(() => r('fired'))),"
       " new Promise(r => setTimeout(() => r('NOT'), 500))]);")
C = Checks('prod2_stall')
serve()
l = T.Lite('prod2stall', ['--debug', 'about:blank'], env={'LITE_FREEZE_MB': '1'})
rows = []


def tabs_all():
    """Every tab, reading every page of `tabs` (RULES: never only the first page)."""
    r = l.ctl('tabs')
    return r.get('tabs', r)


try:
    w = l.ctl('open', 'https://en.wikipedia.org/wiki/Kettle')['tab']
    time.sleep(5)
    loc = l.ctl('open', f'{A}/')['tab']
    time.sleep(5)
    ts = tabs_all()
    asleep = [t for t in ts if isinstance(t, dict) and t.get('id') == w and t.get('state') in ('asleep', 'sleeping', 'slept')]
    C.check('setup: the first tab was put to sleep (its web process ended)', asleep, ts)
    media = l.ctl('eval', 'return typeof navigator.mediaDevices;')
    print('   navigator.mediaDevices in a page:', media, flush=True)
    for i in range(ROUNDS):
        site = SITES[i % len(SITES)]
        t0 = time.time()
        n = l.ctl('open', site, timeout=40)['tab']
        time.sleep(8)
        probes = []
        for _ in range(4):
            try:
                r = l.ctl('eval', RAF, timeout=10)
                probes.append(str(r.get('value', r.get('result', r)))[:60])
            except Exception as e:  # no reply at all counts as not drawn
                probes.append('error ' + str(e)[:40])
            time.sleep(0.4)
        ok = all('fired' in p for p in probes)
        rows.append({'round': i + 1, 'site': site, 'tab': n, 'probes': probes, 'secs': round(time.time() - t0, 1)})
        C.check(f'round {i + 1}: {site} draws frames in a new tab after a sleep', ok, probes)
        l.ctl('close', n)
        time.sleep(1)
finally:
    l.stop()
res = C.done()
res['rounds'] = rows
res['mediaDevices'] = str(media) if 'media' in dir() else None
json.dump(res, open(OUT, 'w'), indent=1)
