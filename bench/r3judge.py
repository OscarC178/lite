#!/usr/bin/env python3
"""Round 3: "does it still work" check and summary for bench/r3modes.py rows.

  python3 bench/r3judge.py OUT_DIR

Per load, against the Full loads of the same site (median): text, visible controls and
visible images must each be at least 70% of Full, and no human-check wording may show.
Light and No scripts loads that fail get "partly" (one or two of the three short) or
"broken" (all three short, or nearly blank, or a human check). A Full load itself is
"no result" if it is nearly blank, crashed or shows a human check. Screenshots decide in
the end: OUT_DIR/judge-screens.json may hold {"site-mode-rN": "works|partly|broken|none"}
from looking at the pictures; where it disagrees with this check, the picture wins and the
disagreement is counted. Writes OUT_DIR/modes-summary.json and prints a table.
"""
import json, os, statistics, sys

out = sys.argv[1]
rows = [json.loads(x) for x in open(os.path.join(out, 'modes.jsonl')) if x.strip()]
eyes = {}
try:
    eyes = json.load(open(os.path.join(out, 'judge-screens.json')))
except (OSError, ValueError):
    pass


def med(v):
    v = [x for x in v if x is not None]
    return statistics.median(v) if v else None


def blank(s):
    return not s or s.get('error') or (s.get('text', 0) < 300 and s.get('controls', 0) < 5)


sites = sorted({r['site'] for r in rows})
summary, disagree, judged = {}, 0, 0
for site in sites:
    rs = [r for r in rows if r['site'] == site]
    full = [r for r in rs if r['mode'] == 'full' and not r.get('crashed') and not blank(r.get('stats')) and not (r.get('stats') or {}).get('check')]
    base = {k: med([(r.get('stats') or {}).get(k) for r in full]) for k in ('text', 'controls', 'images')}
    per = {}
    for mode in ('full', 'light', 'noscripts'):
        mm = [r for r in rs if r['mode'] == mode]
        verdicts = []
        for r in mm:
            s = r.get('stats') or {}
            if r.get('crashed'):
                v = 'invalid (crash)'
            elif r.get('tab_mode') != mode:
                v = f"invalid (tab was in {r.get('tab_mode')})"
            elif blank(s) or s.get('check'):
                v = 'no result' if mode == 'full' else 'broken'
            elif not full:
                v = 'unknown (no Full baseline)'
            else:
                short = [k for k in ('text', 'controls', 'images') if base[k] and s.get(k, 0) < 0.7 * base[k]]
                v = 'works' if not short else ('broken' if len(short) == 3 else 'partly: low ' + '+'.join(short))
            key = f"{site}-{mode}-r{r['run']}"
            if key in eyes:
                judged += 1
                if eyes[key].split()[0] != v.split(':')[0].split()[0]:
                    disagree += 1
                    v = eyes[key] + f' (check said {v})'
            verdicts.append(v)
        mems = [(r.get('mem') or {}).get('mb') for r in mm if not r.get('crashed')]
        pss = [(r.get('mem') or {}).get('pss') for r in mm if not r.get('crashed')]
        per[mode] = {'n': len(mm), 'mem_mb': med(mems), 'pss_mb': med(pss), 'mem_all': mems,
                     'load_ms': med([r.get('load_ms') for r in mm]),
                     'scroll_p95': med([(r.get('scroll') or {}).get('p95') for r in mm]),
                     'controls': med([(r.get('stats') or {}).get('controls') for r in mm]),
                     'text': med([(r.get('stats') or {}).get('text') for r in mm]),
                     'images': med([(r.get('stats') or {}).get('images') for r in mm]),
                     'scripts': med([(r.get('stats') or {}).get('scripts') for r in mm]),
                     'verdicts': verdicts}
    f = per['full']['mem_mb']
    for mode in ('light', 'noscripts'):
        m = per[mode]['mem_mb']
        per[mode]['saved_pct'] = round(100 * (f - m) / f, 1) if f and m else None
        fp, mp = per['full']['pss_mb'], per[mode]['pss_mb']
        per[mode]['saved_pct_old_figure'] = round(100 * (fp - mp) / fp, 1) if fp and mp else None
        lf, lm = per['full']['load_ms'], per[mode]['load_ms']
        per[mode]['load_change_pct'] = round(100 * (lm - lf) / lf, 1) if lf and lm else None
    summary[site] = per

json.dump({'sites': summary, 'screens_judged': judged, 'screens_disagree': disagree}, open(os.path.join(out, 'modes-summary.json'), 'w'), indent=1)
print(f"{'site':9} {'mode':9} {'MB':>6} {'saved':>6} {'oldfig':>6} {'load':>6} {'p95':>5} {'ctl':>5} {'scr':>4}  verdicts")
for site, per in summary.items():
    for mode, d in per.items():
        print(f"{site:9} {mode:9} {d['mem_mb'] or 0:6.0f} {str(d.get('saved_pct', '')):>6} {str(d.get('saved_pct_old_figure', '')):>6} "
              f"{d['load_ms'] or 0:6.0f} {d['scroll_p95'] or 0:5.1f} {d['controls'] or 0:5.0f} {d['scripts'] or 0:4.0f}  {'; '.join(d['verdicts'])}")
print('screens judged', judged, 'disagree', disagree)
