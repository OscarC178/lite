#!/usr/bin/env python3
"""gstat.py RUN...: for each cloud/evals/runs/RUN, from its commands.tsv: commands, failed
commands, seconds inside the tool (and by kind of command), first command to last."""
import collections, os, sys
here = os.path.dirname(os.path.abspath(__file__))
for run in sys.argv[1:]:
    skip = 0
    if ':' in run: run, skip = run.split(':')[0], int(run.split(':')[1])
    rows = [l.rstrip('\n').split('\t') for l in open(f"{here}/runs/{run}/commands.tsv") if l.strip()][skip:]
    t = [(float(r[0]), float(r[1]), r[2], (r[3].split() or ['?'])[0]) for r in rows]
    kinds = collections.Counter()
    for a, b, _, k in t: kinds[k] += b - a
    top = ", ".join(f"{k} {v:.1f}" for k, v in kinds.most_common(5))
    print(f"{run}: commands {len(t)}, failed {sum(1 for x in t if x[2] != '0')}, in tool {sum(b - a for a, b, _, _ in t):.1f} s, first to last {t[-1][1] - t[0][0]:.1f} s; by kind: {top}")
