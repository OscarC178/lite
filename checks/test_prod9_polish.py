#!/usr/bin/env python3
"""prod9 test, H5 (light polish of lite's own window parts, LITE_UI_POLISH).

Runs lite twice, polish off then on (same build unless LITE_BIN is set), and for each:
 - saves a PNG of the window (test hook `ui-shot`) on a plain page and while a page loads
 - records the address bar state while /slowload is loading (loading line fraction)
 - times 40 `tab N` switches over 6 tabs (default session) and reads `mem` total
Checks (on the polish-on run):
 P1 the polish is on and the address bar carries its class
 P2 a loading line shows while a page loads (0 < fraction < 1) and is gone after it loads
 P3 switch median within 15 ms of the polish-off run; memory within 5 % (or 40 MB)
usage: python3 test_prod9_polish.py OUT.json   (pictures go next to OUT.json)
"""
import json, os, statistics, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
PIC = os.path.splitext(OUT)[0]
C = Checks('prod9_polish')
p6srv.serve()


def run(polish):
    env = {'LITE_UI_POLISH': polish}
    l = T.Lite('polish9' + polish, [], env=env)
    res = {'polish': polish}

    def q(cmd, *a):
        try:
            return l.ctl(cmd, *a)
        except Exception as e:  # noqa: BLE001
            return {'ok': False, 'error': repr(e)}
    try:
        time.sleep(2)
        ids = []
        for k in range(6):
            ids.append(q('open', p6srv.url(2 + k % 3, f'/plain?n=pol{k}')).get('tab'))
            time.sleep(0.8)
        ids = [i for i in ids if i]
        time.sleep(2)
        q('ui-tab', ids[0])
        time.sleep(1)
        res['shot_page'] = q('ui-shot', os.path.join(l.rt, f'polish-{polish}-page.png'))
        res['idle'] = q('ui-addr')
        # loading line: open a page that answers after 5 s and show it at once
        sid = q('open', p6srv.url(4, '/slowload?s=5')).get('tab')
        time.sleep(0.3)
        if sid:
            q('ui-tab', sid)
        time.sleep(1.2)
        res['loading'] = q('ui-addr')
        res['shot_loading'] = q('ui-shot', os.path.join(l.rt, f'polish-{polish}-loading.png'))
        time.sleep(6)
        res['loaded'] = q('ui-addr')
        # switch timing (default session's tab command)
        ms = []
        for i in range(40):
            t0 = time.time()
            q('tab', ids[i % len(ids)])
            ms.append((time.time() - t0) * 1000)
        res['switch_ms'] = {'median': round(statistics.median(ms), 1), 'p90': round(sorted(ms)[35], 1)}
        time.sleep(2)
        m = q('mem')
        res['mem'] = m.get('pss_mb')
        res['pss'] = m.get('pss_mb')
        res['rt'] = l.rt
    finally:
        l.stop()
    return res


off = run('off')
on = run('on')
for p in ('off', 'on'):
    for k in ('page', 'loading'):
        src = os.path.join((off if p == 'off' else on)['rt'], f'polish-{p}-{k}.png')
        if os.path.exists(src):
            os.replace(src, f'{PIC}-{p}-{k}.png')
C.check('P1 polish on and the address bar carries its class',
        on['idle'].get('polish') is True and 'addr' in (on['idle'].get('classes') or []), on['idle'])
lp, dp = on['loading'].get('progress') or 0, on['loaded'].get('progress')
C.check('P2 a loading line shows while a page loads and is gone after', 0 < lp < 1 and dp == 0, (on['loading'], on['loaded']))
mo, mn = off.get('mem'), on.get('mem')
memok = isinstance(mo, (int, float)) and isinstance(mn, (int, float)) and mn - mo <= max(40, 0.05 * mo)
C.check('P3 switch median within 15 ms of polish off; memory (PSS) within 5 % or 40 MB',
        on['switch_ms']['median'] - off['switch_ms']['median'] <= 15 and memok,
        {'off': (off['switch_ms'], mo), 'on': (on['switch_ms'], mn)})
out = C.done()
out['runs'] = [off, on]
json.dump(out, open(OUT, 'w'), indent=1)
