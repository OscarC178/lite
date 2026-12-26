#!/usr/bin/env python3
"""Work item 4: does lite's memory figure match what its cgroup holds?

  python3 tests/r2mem.py [URL] [runs]     default URL https://www.imdb.com/, 3 runs

For GPU on (WebKit default) and off (LITE_GPU=off): start lite with URL in front, wait
for it to load, then read `mem`:
  full    = Pss + compressed swap + shared memory charged to lite that no process maps
  pss     = Pss + compressed swap
  cg      = the cgroup's own figure (memory.current + compressed swap)
The gap cg - pss should match unmapped shared memory plus file cache. Then lite's file
cache is reclaimed (memory.reclaim with swappiness=0, file pages only, lite's own cgroup)
and the gap cg - full is read again; it should fall under 5% of cg.
A run where any tab crashed is thrown away (lab rule).
Results: one JSON line per run to $R2_OUT (default bench/r2-results.jsonl).
"""
import json, os, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lite import Lite, ROOT, power_profile  # noqa: E402

OUT = os.environ.get('R2_OUT', os.path.join(ROOT, 'bench', 'r2-results.jsonl'))


def sample(l):
    m = l.ctl('mem')
    cg = m.get('cg') or {}
    by = cg.get('by_type_mb') or {}
    return {'full': m.get('mb'), 'pss': (m.get('pss') or {}).get('mb'), 'unmapped_shmem': m.get('unmapped_shmem_mb'),
            'cg': cg.get('mb'), 'file': by.get('file'), 'shmem': by.get('shmem'), 'kernel': by.get('kernel'),
            'anon': by.get('anon'), 'pss_anon_mb': (m.get('pss') or {}).get('anon_mb'),
            'pss_file_mb': (m.get('pss') or {}).get('file_mb'), 'pss_shmem_mb': round(((m.get('pss') or {}).get('shmem_kb') or 0) / 1024),
            'swap_mb': cg.get('swap_mb')}


def one(url, gpu):
    l = Lite(f'r2mem-{gpu}', args=[url], gpu='off' if gpu == 'off' else None)
    try:
        time.sleep(25)  # load and settle
        tabs = l.ctl('tabs')['tabs']
        crashed = any(t['state'] == 'crashed' for t in tabs)
        a = sample(l)
        try:
            with open(l.cgroup + '/memory.reclaim', 'w') as f:
                f.write('2G swappiness=0')
        except OSError as e:
            a['reclaim_note'] = f'reclaim stopped early: {e.strerror}'
        time.sleep(2)
        b = sample(l)
        crashed = crashed or any(t['state'] == 'crashed' for t in l.ctl('tabs')['tabs'])
        title = next((t.get('title') for t in tabs if t.get('shown')), None) or (tabs[0].get('title') if tabs else None)
    finally:
        l.stop()

    def gaps(x):
        cg, pss, full, un = x['cg'] or 0, x['pss'] or 0, x['full'] or 0, x['unmapped_shmem'] or 0
        return {'cg_minus_pss': cg - pss, 'cg_minus_full': cg - full,
                'cg_minus_full_pct': round(100 * (cg - full) / cg, 1) if cg else None,
                'unexplained_after_file_and_unmapped': cg - pss - un - (x['file'] or 0)}
    row = {'test': 'r2-4-memory-figure', 'url': url, 'gpu': gpu, 'crashed': crashed, 'valid': not crashed,
           'title_len': len(title or ''), 'before': a, 'before_gaps': gaps(a), 'after_reclaim': b,
           'after_gaps': gaps(b), 'pass': (not crashed) and gaps(b)['cg_minus_full_pct'] is not None
           and abs(gaps(b)['cg_minus_full_pct']) < 5,
           'time': time.strftime('%F %T'), 'power_profile': power_profile()}
    with open(OUT, 'a') as f:
        f.write(json.dumps(row) + '\n')
    print('RESULT', json.dumps(row), flush=True)
    return row


if __name__ == '__main__':
    url = sys.argv[1] if len(sys.argv) > 1 else 'https://www.imdb.com/'
    runs = int(sys.argv[2]) if len(sys.argv) > 2 else 3
    for i in range(runs):
        for gpu in ('on', 'off'):
            one(url, gpu)
