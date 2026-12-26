#!/usr/bin/env python3
"""Round 3 final check: 15 tabs, then Wikipedia, BBC and IMDb in front in turn.

  python3 bench/r3final.py OUT_FILE [ENV=VALUE ...]

Opens the 15 sites (5 s apart), waits 20 s, then for each of the three front sites:
`tab N`, memory at 25 s and 60 s (new figure, Pss figure, container), tab states, and
any crash. A run with a crash is reported as a crash, not as a memory figure.
"""
import json, os, sys, time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tests'))
from lite import Lite, RUN, power_profile  # noqa: E402
from r3peak import FIFTEEN  # noqa: E402

FRONTS = {'wikipedia': 'wikipedia.org/wiki/London', 'bbc': 'bbc.co.uk', 'imdb': 'imdb.com'}


def main():
    out = sys.argv[1]
    env = dict(a.split('=', 1) for a in sys.argv[2:])
    l = Lite('r3final', args=[FIFTEEN[0]], env=env, profile=os.path.join(RUN, 'profile-r3final'))
    row = {'test': 'r3-final-15-tabs', 'env': env, 'power_profile': power_profile(), 'time': time.strftime('%F %T'), 'fronts': {}}
    try:
        for u in FIFTEEN[1:]:
            time.sleep(5)
            l.ctl('open', u)
        time.sleep(20)
        for name, key in FRONTS.items():
            tabs = l.ctl('tabs')['tabs']
            tid = next(t['id'] for t in tabs if key in t['uri'])
            sw = l.ctl('tab', str(tid))
            r = {'switch': {k: sw.get(k) for k in ('ok', 'ms', 'from', 'error')}}
            t0 = time.time()
            for at in (25, 60):
                while time.time() - t0 < at:
                    time.sleep(0.5)
                m = l.ctl('mem')
                tb = l.ctl('tabs')
                r[f'at_{at}s'] = {'mb': m.get('mb'), 'pss': (m.get('pss') or {}).get('mb'), 'container': m.get('container_mb'),
                                 'counts': tb['counts']}
            row['fronts'][name] = r
            print(name, json.dumps(r), flush=True)
        log = l.ctl('log')['log']
        row['crash_notes'] = [x for x in log if 'Crashed' in x or 'crash' in x.lower()]
        row['crashed'] = bool(row['crash_notes']) or any(r[f'at_{a}s']['counts'].get('crashed') for r in row['fronts'].values() for a in (25, 60))
    finally:
        l.stop()
    with open(out, 'a') as f:
        f.write(json.dumps(row) + '\n')
    print('crashed', row['crashed'], row.get('crash_notes'))


if __name__ == '__main__':
    main()
