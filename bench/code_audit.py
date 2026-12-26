#!/usr/bin/env python3
"""Idea 17: how much of each web process is engine code, and is it shared?

Opens 1, 3 and 5 real tabs in lite with the budget off (LITE_BUDGET=off, all tabs stay
awake), then sums, over FILE mappings of every WebKitWebProcess (from /proc/PID/smaps):
Pss, Shared_Clean, Private_Clean, Private_Dirty. Information only.
  python3 bench/code_audit.py
"""
import json, os, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'tests'))
from lite import Lite, record

URLS = ['https://en.wikipedia.org/wiki/London', 'https://www.bbc.co.uk/news', 'https://github.com/servo/servo',
        'https://www.gov.uk/', 'https://archlinux.org/']


def file_maps(pid):
    """Sum smaps fields (kB) over file-backed mappings (path starts with '/', not /dev or memfd)."""
    tot = {'Pss': 0, 'Shared_Clean': 0, 'Private_Clean': 0, 'Private_Dirty': 0, 'Rss': 0}
    cur_file = False
    for line in open(f'/proc/{pid}/smaps'):
        f = line.split()
        if not f:
            continue
        if not f[0].endswith(':'):  # mapping header line
            path = f[5] if len(f) > 5 else ''
            cur_file = path.startswith('/') and not path.startswith('/dev') and 'memfd' not in path
            continue
        k = f[0][:-1]
        if cur_file and k in tot:
            tot[k] += int(f[1])
    return tot


def main():
    rows = []
    for n in (1, 3, 5):
        l = Lite(f'idea17-{n}', args=[URLS[0]], env={'LITE_BUDGET': 'off'})
        try:
            for u in URLS[1:n]:
                l.ctl('open', u)
                time.sleep(6)
            time.sleep(10)
            per = []
            for p in l.all_pids():
                try:
                    if open(f'/proc/{p}/comm').read().startswith('WebKitWebProc'):
                        per.append(file_maps(p))
                except OSError:
                    pass
            avg = {k: round(sum(x[k] for x in per) / max(1, len(per)) / 1024, 1) for k in per[0]} if per else {}
            row = {'test': 'idea-17', 'metric': f'file-mapping memory per web process, {n} tabs', 'unit': 'MB',
                   'tabs': n, 'web_procs': len(per), 'avg_per_proc': avg,
                   'counts': l.ctl('tabs')['counts'], 'script': 'bench/code_audit.py'}
            print(json.dumps(row), flush=True)
            rows.append(row)
        finally:
            l.stop()
        time.sleep(3)
    record(rows)


if __name__ == '__main__':
    main()
