#!/usr/bin/env python3
"""prod6 finishing round: tab-switch timing sample.

Opens N_TABS tabs, then makes SWITCHES `tab N` switches (random tab, 0.8-2.0 s apart,
every 10th switch a burst of 4 quick ones as in burst.py), recording each reply's time
and whether it said drawn: false. Pages: SITES=local (p6srv /heavy and /plain on
127.0.0.2-9, default) or SITES=real (the first N_TABS of the tester's site list).
FORCE=1 makes hidden tabs sleep fast (LITE_FREEZE_MB=1 LITE_GRACE_MS=300), so most
switches wake a sleeping tab. Every other LITE_* variable in the environment reaches
lite, so a behaviour can be switched off per run (e.g. LITE_WAKE_SETTLE=off).
usage: [LITE_BIN=.. LITECTL=..] python3 switch_bench.py OUT.json
"""
import json, os, random, statistics, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
N_TABS = int(os.environ.get('N_TABS', '10'))
SWITCHES = int(os.environ.get('SWITCHES', '70'))
p6srv.serve()
env = {'LITE_FREEZE_MB': '1', 'LITE_GRACE_MS': '300'} if os.environ.get('FORCE') == '1' else {}
if os.environ.get('SITES') == 'real':
    sites = [x.split()[0] for x in open(os.path.expanduser('~/Work/lite-browser/runs/r86/breaker/tmp/sites.txt'))
             if x.strip() and not x.startswith('#')][:N_TABS]
else:
    sites = [p6srv.url(2 + i % 8, f'/heavy?n=b{i}' if i % 2 else f'/plain?n=b{i}') for i in range(N_TABS)]
l = T.Lite('swb', ['about:blank'], env=env)
rnd = random.Random(1)
rows = []
try:
    ids = []
    for u in sites:
        r = l.ctl('open', u, timeout=60)
        if r.get('tab'):
            ids.append(r['tab'])
        time.sleep(1.0)
    time.sleep(5)

    def sw(i):
        t0 = time.time()
        try:
            r = l.ctl('tab', str(i), timeout=30)
        except Exception as e:  # noqa: BLE001
            r = {'ok': False, 'error': str(e)}
        rows.append({'dt': round(time.time() - t0, 3), 'drawn_false': r.get('drawn') is False, 'ok': r.get('ok'),
                     'from': r.get('from') or r.get('state'), 'err': r.get('error')})
    n = 0
    while n < SWITCHES:
        if n % 10 == 9:
            for _ in range(4):
                sw(rnd.choice(ids))
                n += 1
        else:
            sw(rnd.choice(ids))
            n += 1
        time.sleep(rnd.uniform(0.8, 2.0))
finally:
    l.stop()
dts = [r['dt'] for r in rows if r['ok']]
res = {'switches': len(rows), 'ok': len(dts), 'median_s': round(statistics.median(dts), 3) if dts else None,
       'p90_s': round(sorted(dts)[int(len(dts) * 0.9)], 3) if dts else None,
       'drawn_false': sum(r['drawn_false'] for r in rows),
       'errors': [r['err'] for r in rows if not r['ok']][:5],
       'settings': {k: v for k, v in os.environ.items() if k.startswith('LITE_') and k not in ('LITE_TEST_UNIT_PREFIX',)},
       'force': os.environ.get('FORCE'), 'sites': os.environ.get('SITES', 'local'), 'rows': rows}
print(json.dumps({k: v for k, v in res.items() if k != 'rows'}))
json.dump(res, open(OUT, 'w'), indent=1)
