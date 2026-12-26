#!/usr/bin/env python3
"""Round 4 (ledger #100): lite's two memory figures against the kernel's own count.

  python3 bench/r4mem.py OUT_DIR [RUNS]

For Wikipedia, BBC and IMDb in front (one tab each, fresh profile): wait 25 s, then read
`mem` and, at the same moment, the service cgroup's memory.current and
memory.swap.current straight from the kernel. Records lite_mb, container_mb, budget_mb,
the window text and the gaps. A run with a crashed tab is marked invalid.
One JSON line per run to OUT_DIR/r4mem.jsonl.
"""
import json, os, sys, time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tests'))
from lite import Lite, power_profile  # noqa: E402

SITES = {'wikipedia': 'https://en.wikipedia.org/wiki/London', 'bbc': 'https://www.bbc.co.uk/news',
         'imdb': 'https://www.imdb.com/'}


def rd(p):
    try:
        return int(open(p).read().strip())
    except (OSError, ValueError):
        return 0


def main():
    out = sys.argv[1]
    runs = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    os.makedirs(out, exist_ok=True)
    for run in range(runs):
        for name, url in SITES.items():
            l = Lite(f'r4mem-{name}-{run}', args=[url])
            try:
                time.sleep(25)
                m = l.ctl('mem')
                cur = rd(l.cgroup + '/memory.current') / 1048576
                swap = rd(l.cgroup + '/memory.swap.current') / 1048576
                tabs = l.ctl('tabs').get('tabs', [])
                crashed = any(t.get('state') == 'crashed' for t in tabs)
            finally:
                l.stop()
            cont = m.get('container_mb') or 0
            row = {'test': 'r4-mem-figures', 'site': name, 'run': run, 'lite_mb': m.get('lite_mb', m.get('mb')),
                   'container_mb': cont, 'budget_mb': m.get('budget_mb'), 'window': m.get('window'),
                   'kernel_current_mb': round(cur), 'kernel_swap_mb': round(swap),
                   'container_vs_current_pct': round(100 * (cont - cur) / cur, 1) if cur else None,
                   'container_vs_current_plus_swap_pct': round(100 * (cont - cur - swap) / (cur + swap), 1) if cur else None,
                   'crashed': crashed, 'valid': not crashed, 'power_profile': power_profile(), 'time': time.strftime('%F %T')}
            with open(os.path.join(out, 'r4mem.jsonl'), 'a') as f:
                f.write(json.dumps(row) + '\n')
            print(json.dumps(row), flush=True)


if __name__ == '__main__':
    main()
