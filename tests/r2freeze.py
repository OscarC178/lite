#!/usr/bin/env python3
"""Work item 4: how often hidden tabs freeze or sleep under the 450 MB limit, with the
memory figure in each mode (LITE_MEM=full, the default, and LITE_MEM=pss).

  python3 tests/r2freeze.py [runs]       default 1 run per mode

A session: open 6 real pages one after another (each new tab in front), 12 s apart,
then 20 s idle. Counts "frozen" and sleep notes in lite's log, and the figure at the end.
A run where any tab crashed is thrown away (lab rule).
Results: one JSON line per run to $R2_OUT (default bench/r2-results.jsonl).
"""
import json, os, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lite import Lite, ROOT, power_profile  # noqa: E402

OUT = os.environ.get('R2_OUT', os.path.join(ROOT, 'bench', 'r2-results.jsonl'))
PAGES = ['https://en.wikipedia.org/wiki/London', 'https://www.bbc.co.uk/news', 'https://www.gov.uk/',
         'https://www.imdb.com/', 'https://github.com/servo/servo', 'https://www.theguardian.com/uk']


def one(mode):
    l = Lite(f'r2freeze-{mode}', args=['about:blank'], env={'LITE_MEM': mode})
    figs = []
    try:
        for u in PAGES:
            l.ctl('open', u)
            time.sleep(12)
            figs.append(l.ctl('mem').get('mb'))
        time.sleep(20)
        figs.append(l.ctl('mem').get('mb'))
        log = l.ctl('log').get('log') or []
        tabs = l.ctl('tabs')['tabs']
    finally:
        l.stop()
    text = '\n'.join(x if isinstance(x, str) else json.dumps(x) for x in log)
    row = {'test': 'r2-4-freezing', 'mem_mode': mode, 'limit_mb': 450,
           'freezes': text.count(': frozen, reclaim'), 'sleeps': sum(1 for x in text.splitlines() if 'sleep' in x and 'tab ' in x),
           'states_end': {s: sum(1 for t in tabs if t['state'] == s) for s in ('awake', 'frozen', 'asleep', 'crashed')},
           'figure_mb_after_each_page': figs, 'valid': not any(t['state'] == 'crashed' for t in tabs),
           'time': time.strftime('%F %T'), 'power_profile': power_profile()}
    with open(OUT, 'a') as f:
        f.write(json.dumps(row) + '\n')
    print('RESULT', json.dumps(row), flush=True)


if __name__ == '__main__':
    for _ in range(int(sys.argv[1]) if len(sys.argv) > 1 else 1):
        for mode in ('full', 'pss'):
            one(mode)
