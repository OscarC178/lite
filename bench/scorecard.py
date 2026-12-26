#!/usr/bin/env python3
"""Make the home page's data object (format: `home-data.md`) from result files.

  python3 bench/scorecard.py OUT.json RESULTS.json [BASELINE.json ...]

RESULTS.json: a list of rows {metric, browser, round, median, worst, runs, unit, date,
source} (the lab's results file). BASELINE.json: {"results": [{metric, build, median,
worst, runs, unit}]} from a baseline harness; `build` names are mapped to browsers
(Chromium, plain WebKitGTK, lite) and all its rows are filed under --round=N, the
round of the lite build it was measured against (default 1: round 2's baseline ran the
round 1 build).

Every metric label becomes its own metric id (a slug of the label), with the label kept,
so each figure on the page traces back to exactly one input row. Rows for browsers the
page does not show (agent-browser, Chromium+MemSaver) are left out and counted.
The output file is meant to live outside the app folder; start lite with
LITE_HOME_DATA=OUT.json to show it.
"""
import json, re, sys, time

BUILD = {'Chromium': 'chromium', 'plain WebKitGTK': 'webkit', 'ENV/app (lite)': 'lite'}
HIGHER = ('done, of', 'kept after', 'tabs loaded before', '(1 = kept)')


def slug(label):
    s = re.sub(r'[^a-z0-9]+', '-', label.lower()).strip('-')
    return s[:80] or 'metric'


def area(label):
    l = label.lower()
    for key, name in (('memory', 'Memory'), ('ram ', 'Memory'), ('peak', 'Memory'), ('scroll', 'Smoothness'),
                      ('start', 'Start'), ('load', 'Page speed'), ('click', 'Page speed'), ('switch', 'Tabs'),
                      ('cpu', 'Power'), ('ai ', 'AI use'), ('processes left', 'Stability'), ('form text', 'Stability')):
        if key in l:
            return name
    return 'Other'


def better(label):
    return 'higher' if any(h in label.lower() for h in HIGHER) else 'lower'


def main(out, results, baselines, rnd=1):
    rows, metrics, seen, notes = [], [], set(), []

    def add(label, browser, r, median, worst, runs, unit, date, script):
        mid = slug(label)
        if mid not in seen:
            seen.add(mid)
            metrics.append({'id': mid, 'area': area(label), 'label': label[:120], 'better': better(label), 'unit': unit})
        rows.append({'metric': mid, 'browser': browser, 'round': r, 'median': median, 'worst': worst,
                     'runs': runs, 'unit': unit, 'date': date, 'script': script})

    for r in json.load(open(results)):
        if r.get('browser') not in ('lite', 'chromium', 'webkit'):
            notes.append(f"{r.get('browser')}: {r.get('metric')} = {r.get('median')} {r.get('unit')} (round {r.get('round')})")
            continue
        add(r['metric'], r['browser'], r.get('round'), r.get('median'), r.get('worst'), r.get('runs'), r.get('unit'),
            r.get('date'), r.get('source') or r.get('script'))
    for b in baselines:
        d = json.load(open(b))
        for r in d.get('results', []):
            br = BUILD.get(r.get('build'))
            if not br:
                notes.append(f"{r.get('build')}: {r.get('metric')} = {r.get('median')} {r.get('unit')}")
                continue
            # A baseline is filed under the lite build it measured against (--round).
            add(r['metric'], br, rnd, r.get('median'), r.get('worst'), r.get('runs'),
                r.get('unit'), None, 'runs/' + b.split('/runs/')[-1])
    obj = {'version': 1, 'sample': False, 'generated': time.strftime('%F %T'), 'rows': rows, 'metrics': metrics,
           'log': []}
    json.dump(obj, open(out, 'w'), indent=1)
    print(f'{len(rows)} rows, {len(metrics)} metrics, {len(notes)} rows left out (browser not shown) -> {out}')


if __name__ == '__main__':
    a = [x for x in sys.argv[1:] if not x.startswith('--round')]
    rnd = next((int(x.split('=')[1]) for x in sys.argv[1:] if x.startswith('--round=')), 1)
    if len(a) < 2:
        sys.exit(__doc__)
    main(a[0], a[1], a[2:], rnd)
