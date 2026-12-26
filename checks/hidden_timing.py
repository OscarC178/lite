#!/usr/bin/env python3
"""prod6 finishing round (item 3): time of `click` and `read` in a session's tab while it
is shown, and while the window shows another tab (hidden but awake), 12 of each.
Also with LITE_HIDDEN_FRAMES=off for the hidden case if HF_OFF=1.
usage: python3 hidden_timing.py OUT.json"""
import json, os, re, statistics, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
p6srv.serve()
l = T.Lite('hid', ['about:blank'], env={'LITE_HIDDEN_FRAMES': 'off'} if os.environ.get('HF_OFF') == '1' else {})
env = {'LITE_SESSION': 'hidA'}
res = {}
try:
    rc, o = ct(l, 'open', p6srv.url(2, '/agent?a=H&n=1'), env=env)
    tid = re.search(r'tab: (\d+)', o).group(1)
    time.sleep(2)
    rc, snap = ct(l, 'snapshot', env=env)
    m = re.search(r'\[(\d+)\] button "Press', snap)
    ref = m.group(1) if m else '1'
    own = l.ctl('tabs').get('tabs', [])
    for case in ('shown', 'hidden'):
        if case == 'shown':
            # a person shows the session's tab in the window (the ui hook)
            l.ctl('ui-tab', tid)
            time.sleep(1.5)
        if case == 'hidden':
            # the person opens another page; the window shows it, the session's tab is hidden
            l.ctl('open', p6srv.url(3, '/plain?n=other'))
            time.sleep(2)
        for cmd in ('click', 'read'):
            ts = []
            for i in range(12):
                t0 = time.time()
                rc, out = ct(l, cmd, *([ref] if cmd == 'click' else []), env=env)
                ts.append(round(time.time() - t0, 3))
                time.sleep(0.3)
            res[f'{case} {cmd}'] = {'median_s': statistics.median(ts), 'all': ts, 'last_rc': rc, 'last': out[:160]}
finally:
    l.stop()
print(json.dumps({k: v['median_s'] for k, v in res.items()}))
json.dump(res, open(OUT, 'w'), indent=1)
