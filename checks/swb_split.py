#!/usr/bin/env python3
"""Split a switch_bench result by the state the tab was in (awake/frozen/asleep)."""
import json, statistics, sys
for f in sys.argv[1:]:
    d = json.load(open(f))
    by = {}
    for r in d['rows']:
        by.setdefault(r['from'], []).append(r['dt'])
    print(f.split('/')[-1], {k: (len(v), round(statistics.median(v), 2)) for k, v in by.items()})
