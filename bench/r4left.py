#!/usr/bin/env python3
"""Round 4 (ledger #101/#102): leftover processes after 15 real tabs and after quit.

  python3 bench/r4left.py OUT_DIR [ENV=VALUE ...]

Opens the 15 sites of bench/r3peak.py in front, 9 s apart, waits 20 s, then counts web
processes against tabs that should have one (awake or frozen), lists where each web
process sits, quits, and checks that every process of the run has gone 10 s later.
Crashed tabs are reported. One JSON line to OUT_DIR/r4left.jsonl.
"""
import json, os, sys, time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tests'))
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lite import Lite, power_profile  # noqa: E402
from r3peak import FIFTEEN  # noqa: E402


def where(l):
    out = {}
    for d, _, _ in os.walk(l.cgroup):
        try:
            pids = [int(x) for x in open(d + '/cgroup.procs').read().split()]
        except OSError:
            continue
        for p in pids:
            try:
                if open(f'/proc/{p}/comm').read().strip() == 'WebKitWebProces':
                    out.setdefault(os.path.relpath(d, l.cgroup), []).append(p)
            except OSError:
                pass
    return out


def main():
    out = sys.argv[1]
    env = dict(a.split('=', 1) for a in sys.argv[2:])
    os.makedirs(out, exist_ok=True)
    l = Lite('r4left', args=[FIFTEEN[0]], env=env)
    try:
        for u in FIFTEEN[1:]:
            time.sleep(9)
            l.ctl('open', u)
        time.sleep(20)
        tabs, frm = [], None
        for _ in range(10):
            r = l.ctl('tabs', *(['--from', frm] if frm else []))
            tabs += [t for t in r.get('tabs', []) if t['id'] not in [x['id'] for x in tabs]]
            m = (r.get('more') or '').split('--from ')
            if len(m) < 2:
                break
            frm = m[1].strip()
        live = [t['id'] for t in tabs if t['state'] in ('awake', 'frozen')]
        crashed = [t['id'] for t in tabs if t['state'] == 'crashed']
        w = where(l)
        nweb = sum(len(v) for v in w.values())
        log = [x for x in l.ctl('log').get('log', []) if 'leftover' in x or 'ended' in x]
        pids = l.all_pids()
        mem = l.ctl('mem')
    finally:
        l.stop()
    time.sleep(10)
    left_after_quit = [p for p in pids if os.path.exists(f'/proc/{p}')]
    row = {'test': 'r4-leftovers-15', 'env': env, 'tabs': len(tabs), 'live_tabs': live, 'crashed_tabs': crashed,
           'web_processes': nweb, 'web_by_cgroup': w, 'extra_web_processes': nweb - len(live),
           'left_after_quit': len(left_after_quit), 'log': log[-12:], 'mem': {k: mem.get(k) for k in ('mb', 'container_mb', 'budget_mb')},
           'power_profile': power_profile(), 'time': time.strftime('%F %T')}
    with open(os.path.join(out, 'r4left.jsonl'), 'a') as f:
        f.write(json.dumps(row) + '\n')
    print(json.dumps(row), flush=True)


if __name__ == '__main__':
    main()
