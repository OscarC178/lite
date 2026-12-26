#!/usr/bin/env python3
"""summary.py RUNDIR...: one line per run from commands.tsv and mem.tsv."""
import sys, os
for d in sys.argv[1:]:
    rows = [l.rstrip('\n').split('\t') for l in open(os.path.join(d, 'commands.tsv'))]
    t0 = float(rows[0][0]); t1 = max(float(r[1]) for r in rows)
    inside = sum(float(r[1]) - float(r[0]) for r in rows)
    failed = sum(1 for r in rows if r[2] != '0')
    mem = [l.split('\t') for l in open(os.path.join(d, 'mem.tsv'))]
    mem = [m for m in mem if t0 - 2 <= float(m[0]) <= t1 + 2]
    peak = max((int(m[1]) for m in mem), default=0) / 1024
    drv = max((int(m[2]) for m in mem), default=0) / 1024
    print(f'{os.path.basename(d)}\twall {t1-t0:.0f}s\tcalls {len(rows)}\tin_cmds {inside:.0f}s\tthinking {t1-t0-inside:.0f}s\tfailed_calls {failed}\tpeak_pss {peak:.0f}MB\tdriver_peak {drv:.0f}MB\tsamples {len(mem)}')
