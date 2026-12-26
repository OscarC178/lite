#!/usr/bin/env python3
"""Round 2, work items 7 and 8: the five T4 tasks (bench/ai-tasks.md) plus two extra ones,
driven with waits for the expected text instead of re-reading.

  python3 bench/t4w.py [runs] [modes]     default 3 runs; modes = comma list of
      lite-read   lite, old driver (re-read every 0.5 s), plain replies
      lite-wait   lite, `--wait TEXT` on the action whose result is expected
      lite-fast   lite with LITE_FAST_ACT=on, same driver as lite-wait
      ab-wait     agent-browser, `wait --text TEXT` after the action
  then, for lite-fast only, an open + snapshot on 18 real pages (empty snapshots).

Extra tasks: 6 = an 800 ms silent change (wait.html "Change silently"), 7 = a link that
appears 50 ms after a click and must be followed (wait.html "Show link").
For every task: success, commands, characters the agent reads, seconds. Checks for the
fast setting: early reads (the --wait reply came before the text was there), empty
replies where the agent then has to snapshot, and "no visible change" said when the
page did change. Checks use lite's socket and are not counted as agent reads.
One browser at a time: every lite closes before agent-browser starts.
Output: one JSON document to $T4W_OUT (default bench/t4w.json); bench/results.json is
not touched.
"""
import json, os, re, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, '..', 'tests'))
import t4  # noqa: E402
from t4 import Meter, lite_ref, ab_ref, AB_ENV, LITECTL, SESSION  # noqa: E402
from lite import Lite, FIX, median, ramguard, power_profile  # noqa: E402

OUT = os.environ.get('T4W_OUT', os.path.join(HERE, 't4w.json'))
SITES = '''https://en.wikipedia.org/wiki/London https://www.bbc.co.uk/news https://github.com/servo/servo https://news.ycombinator.com/ https://www.theguardian.com/uk
https://developer.mozilla.org/en-US/docs/Web/HTML https://stackoverflow.com/questions https://www.gov.uk/ https://www.reuters.com/ https://docs.rs/gtk4/latest/gtk4/
https://archlinux.org/ https://www.rust-lang.org/ https://www.imdb.com/ https://www.nhs.uk/ https://en.wikipedia.org/wiki/Rust_(programming_language)
https://www.python.org/ https://www.w3.org/ https://example.org/'''.split()
WAITF = FIX + '/wait.html'
NAMES = ['1 login', '2 covered', '3 controls', '4 menu', '5 delayed', '6 silent 800 ms', '7 link after 50 ms']


class Checks:
    """Fast-setting checks, read over lite's socket (not counted)."""

    def __init__(self):
        self.early = 0
        self.empty = 0
        self.false_nochange = 0
        self.notes = []


def lite_tasks(m, l, ck):
    """`--wait TEXT` on the action whose result is expected."""
    def act(*args, want=None):
        out = m.run(*args, '--wait', want) if want else m.run(*args)
        if want and not out.startswith('error'):
            txt = l.ctl('read', '--all').get('text') or ''
            if want not in txt:
                ck.early += 1
                ck.notes.append(f'early: {args} {want}')
        return out

    def ok_rc(out):
        return not out.startswith('error')

    def t1():
        m.run('open', FIX + '/login.html')
        s = m.run('snapshot')
        m.run('fill', lite_ref(s, '"Username"'), 'ada')
        m.run('fill', lite_ref(s, '"Password"'), 'analytical')
        return ok_rc(act('click', lite_ref(s, 'button "Sign in"'), want='Welcome, ada'))

    def t2():
        m.run('open', FIX + '/covered.html')
        s = m.run('snapshot')
        out = act('click', lite_ref(s, '"Buy now"'), want='Bought')
        if 'covered by' in out:
            m.run('click', lite_ref(s, '"Accept cookies"'))
            out = act('click', lite_ref(s, '"Buy now"'), want='Bought')
        return ok_rc(out)

    def t3():
        m.run('open', FIX + '/controls.html')
        s = m.run('snapshot')
        m.run('fill', lite_ref(s, '"Name"'), 'Ada')
        m.run('fill', lite_ref(s, '"Colour"'), 'Green')
        m.run('click', lite_ref(s, '"I agree"'))
        return ok_rc(act('click', lite_ref(s, '"Send"'), want='Sent name=Ada colour=g agree=true'))

    def t4_():
        m.run('open', FIX + '/controls.html')
        s = m.run('snapshot')
        out = m.run('click', lite_ref(s, '"Menu"'))
        r = re.search(r'\[(\d+)\] link \\?"Second item', out)
        if not r:  # reply did not list the menu: the agent has to look again
            ck.empty += 1
            ck.notes.append('menu reply had no items')
            r = re.search(r'\[(\d+)\] link \\?"Second item', m.run('snapshot'))
        return ok_rc(act('click', r.group(1), want='Menu Second item'))

    def t5():
        m.run('open', FIX + '/delayed.html')
        s = m.run('snapshot')
        return ok_rc(act('click', lite_ref(s, '"Step 7"'), want='Done 7'))

    def t6():
        m.run('open', WAITF + '?d=800')
        s = m.run('snapshot')
        return ok_rc(act('click', lite_ref(s, '"Change silently"'), want='Silent answer'))

    def t7():
        m.run('open', WAITF + '?d=50')
        s = m.run('snapshot')
        out = m.run('click', lite_ref(s, '"Show link"'))
        if 'no visible change' in out:
            time.sleep(1)
            if 'Part two' in (l.ctl('read', '--all').get('text') or ''):
                ck.false_nochange += 1
                ck.notes.append('"no visible change" but the link came')
        r = re.search(r'\[(\d+)\] link \\?"Part two', out)
        if not r:
            ck.empty += 1
            ck.notes.append('link reply had no link')
            r = re.search(r'\[(\d+)\] link \\?"Part two', m.run('snapshot'))
        return ok_rc(act('click', r.group(1), want='Reached part two'))

    return [t1, t2, t3, t4_, t5, t6, t7]


def lite_read_tasks(m, l, ck):
    """The round-1 driver (re-read every 0.5 s) for tasks 1-5, plus 6 and 7 the same way."""
    base = t4.lite_tasks(m)

    def t6():
        m.run('open', WAITF + '?d=800')
        s = m.run('snapshot')
        return t4.lite_done(m, m.run('click', lite_ref(s, '"Change silently"')), 'Silent answer')

    def t7():
        m.run('open', WAITF + '?d=50')
        s = m.run('snapshot')
        out = m.run('click', lite_ref(s, '"Show link"'))
        r = re.search(r'\[(\d+)\] link \\?"Part two', out) or re.search(r'\[(\d+)\] link \\?"Part two', m.run('snapshot'))
        return t4.lite_done(m, m.run('click', r.group(1)), 'Reached part two')

    return base + [t6, t7]


def ab_tasks(m, _l, _ck):
    r = lambda *a: m.run(*a, env=AB_ENV)

    def done(want):
        out = r('wait', '--text', want)
        return 'rror' not in out and 'imeout' not in out

    def t1():
        r('open', FIX + '/login.html')
        s = r('snapshot', '-i')
        r('fill', ab_ref(s, '"Username"'), 'ada')
        r('fill', ab_ref(s, '"Password"'), 'analytical')
        r('click', ab_ref(s, 'button "Sign in"'))
        return done('Welcome, ada')

    def t2():
        r('open', FIX + '/covered.html')
        s = r('snapshot', '-i')
        out = r('click', ab_ref(s, '"Buy now"'))
        if 'covered' in out.lower():
            r('click', ab_ref(s, '"Accept cookies"'))
            r('click', ab_ref(s, '"Buy now"'))
        return done('Bought')

    def t3():
        r('open', FIX + '/controls.html')
        s = r('snapshot', '-i')
        r('fill', ab_ref(s, '"Name"'), 'Ada')
        r('select', ab_ref(s, 'Colour'), 'Green')
        r('check', ab_ref(s, '"I agree"'))
        r('click', ab_ref(s, '"Send"'))
        return done('Sent name=Ada colour=g agree=true')

    def t4_():
        r('open', FIX + '/controls.html')
        s = r('snapshot', '-i')
        r('click', ab_ref(s, '"Menu"'))
        s = r('snapshot', '-i')
        r('click', ab_ref(s, '"Second item"'))
        return done('Menu Second item')

    def t5():
        r('open', FIX + '/delayed.html')
        s = r('snapshot', '-i')
        r('click', ab_ref(s, '"Step 7"'))
        return done('Done 7')

    def t6():
        r('open', WAITF + '?d=800')
        s = r('snapshot', '-i')
        r('click', ab_ref(s, '"Change silently"'))
        return done('Silent answer')

    def t7():
        r('open', WAITF + '?d=50')
        s = r('snapshot', '-i')
        r('click', ab_ref(s, '"Show link"'))
        r('wait', '--text', 'Part two')
        s = r('snapshot', '-i')
        r('click', ab_ref(s, '"Part two"'))
        return done('Reached part two')

    return [t1, t2, t3, t4_, t5, t6, t7]


def run_tasks(tool, make, base, l, ck):
    rows = []
    for i in range(len(NAMES)):
        m = Meter(base)
        task = make(m, l, ck)[i]
        t0 = time.time()
        try:
            ok, err = bool(task()), None
        except Exception as e:
            ok, err = False, repr(e)[:200]
        rows.append({'task': NAMES[i], 'ok': ok, 'cmds': m.cmds, 'chars': m.chars, 'secs': round(time.time() - t0, 2),
                     'error': err, 'trace': None if ok else m.log})
        print(f'  {tool} {NAMES[i]}: {"ok " if ok else "FAIL"} {m.cmds} cmds {m.chars} chars {rows[-1]["secs"]} s {err or ""}', flush=True)
    return rows


def snapshots(l):
    """Open each real page and snapshot at once: count empty or near-empty replies."""
    rows = []
    for url in SITES:
        t0 = time.time()
        r = subprocess.run([LITECTL, '--sock', l.sock, 'open', url], capture_output=True, text=True, timeout=80)
        s = subprocess.run([LITECTL, '--sock', l.sock, 'snapshot'], capture_output=True, text=True, timeout=80).stdout
        refs = sum(1 for x in s.splitlines() if x.startswith('['))
        rows.append({'url': url, 'refs': refs, 'empty': refs == 0, 'secs': round(time.time() - t0, 2), 'open_rc': r.returncode,
                     'head': None if refs else (r.stdout + ' | ' + s)[:300]})
        print(f'  snapshot {url}: {refs} refs', flush=True)
        # close it again so tabs do not pile up
        tabs = json.loads(subprocess.run([LITECTL, '--sock', l.sock, '--json', 'tabs'], capture_output=True, text=True).stdout).get('tabs', [])
        if len(tabs) > 1:
            subprocess.run([LITECTL, '--sock', l.sock, 'close', str(tabs[-1]['id'])], capture_output=True)
    return rows


def main(runs=3, modes=('lite-read', 'lite-wait', 'lite-fast', 'ab-wait')):
    res = {'runs': [], 'power_profile': power_profile(), 'time': time.strftime('%F %T')}
    for run in range(1, runs + 1):
        for mode in modes:
            ck = Checks()
            if mode.startswith('lite'):
                env = {'LITE_FAST_ACT': 'on' if mode == 'lite-fast' else 'off'}
                l = Lite(f't4w-{mode}-{run}', args=['about:blank'], env=env)
                try:
                    make = lite_read_tasks if mode == 'lite-read' else lite_tasks
                    rows = run_tasks(mode, make, [LITECTL, '--sock', l.sock], l, ck)
                    snaps = snapshots(l) if (mode == 'lite-fast' and run == 1) else None
                finally:
                    l.stop()
            else:
                ramguard()
                base = ['agent-browser', '--session', SESSION]
                subprocess.run(base + ['open', 'about:blank'], env=AB_ENV, capture_output=True, timeout=120)
                try:
                    rows = run_tasks(mode, ab_tasks, base, None, ck)
                finally:
                    subprocess.run(base + ['close'], env=AB_ENV, capture_output=True, timeout=60)
                snaps = None
            res['runs'].append({'mode': mode, 'run': run, 'rows': rows, 'early_reads': ck.early, 'empty_replies': ck.empty,
                                'false_no_change': ck.false_nochange, 'notes': ck.notes, 'snapshots': snaps})
    summ = {}
    for mode in modes:
        rs = [r for r in res['runs'] if r['mode'] == mode]
        per = [{'ok': sum(x['ok'] for x in r['rows']), 'cmds': sum(x['cmds'] for x in r['rows']),
                'chars': sum(x['chars'] for x in r['rows']), 'secs': round(sum(x['secs'] for x in r['rows']), 2)} for r in rs]
        summ[mode] = {k: median([p[k] for p in per]) for k in ('ok', 'cmds', 'chars', 'secs')}
        summ[mode]['secs_worst'] = max(p['secs'] for p in per)
        summ[mode]['early_reads'] = sum(r['early_reads'] for r in rs)
        summ[mode]['empty_replies'] = sum(r['empty_replies'] for r in rs)
        summ[mode]['false_no_change'] = sum(r['false_no_change'] for r in rs)
        for n in NAMES:
            xs = [x for r in rs for x in r['rows'] if x['task'] == n]
            summ[mode][n] = {'ok': f"{sum(x['ok'] for x in xs)}/{len(xs)}", 'secs': median([x['secs'] for x in xs]),
                             'chars': median([x['chars'] for x in xs]), 'cmds': median([x['cmds'] for x in xs])}
        sn = [s for r in rs if r['snapshots'] for s in r['snapshots']]
        if sn:
            summ[mode]['real_snapshots'] = {'pages': len(sn), 'empty': sum(s['empty'] for s in sn)}
    res['summary'] = summ
    res['agent_browser'] = subprocess.run(['agent-browser', '--version'], capture_output=True, text=True).stdout.strip()
    json.dump(res, open(OUT, 'w'), indent=1)
    print(json.dumps({m: {k: v for k, v in s.items() if not k[0].isdigit()} for m, s in summ.items()}, indent=1))


if __name__ == '__main__':
    runs = int(sys.argv[1]) if len(sys.argv) > 1 else 3
    modes = tuple(sys.argv[2].split(',')) if len(sys.argv) > 2 else ('lite-read', 'lite-wait', 'lite-fast', 'ab-wait')
    main(runs, modes)
