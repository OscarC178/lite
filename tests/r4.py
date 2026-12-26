#!/usr/bin/env python3
"""Round-4 tests. Each is meant to FAIL on the round-3 build and PASS on round 4.

  python3 tests/r4.py crash [N]   local file -> web link, another local file, a web page;
                                  sleeping the second tab must not crash any other tab
  python3 tests/r4.py wake [N]    quick wake and hide of local-file tabs loses no tab
  python3 tests/r4.py tabs        25 long-titled tabs: every `tabs --json` page parses,
                                  following `next` finds all 25, visible tab on page one,
                                  plain replies under 4,000 characters
  python3 tests/r4.py memfig      `mem` shows lite's figure and the container's, labelled
  python3 tests/r4.py lone        Light does not learn a lone outside script host

Which build: LITE_BIN= and LITECTL= (default: this app's target/release). Results: one
JSON line per test to $R4_OUT (default bench/r4-results.jsonl) with the binary's sha256.
"""
import json, os, subprocess, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lite import Lite, FIX, ROOT  # noqa: E402
from r2 import Server, ref, sha, ctl_text  # noqa: E402
import re, urllib.parse  # noqa: E402
import r2  # noqa: E402

BIN = os.environ.get('LITE_BIN', os.path.join(ROOT, 'target/release/lite'))
LITECTL = os.environ.get('LITECTL', os.path.join(ROOT, 'target/release/litectl'))
OUT = os.environ.get('R4_OUT', os.path.join(ROOT, 'bench', 'r4-results.jsonl'))
r2.LITECTL = LITECTL


def say(*a):
    print(*a, flush=True)


def save(row):
    row.update({'bin': BIN, 'bin_sha': sha(BIN), 'time': time.strftime('%F %T')})
    with open(OUT, 'a') as f:
        f.write(json.dumps(row) + '\n')
    say('RESULT', json.dumps(row)[:1200])
    return row['pass']


def start(name, args=(), env=None, profile=None):
    e = dict(env or {})
    e['LITE_BIN'] = BIN
    os.environ['LITE_BIN'] = BIN
    return Lite(name, args=args, env=e, profile=profile)


def cg_map(l):
    """{cgroup name: [(pid, comm)]} for lite's tree, to see where processes sit."""
    out = {}
    for d, _, _ in os.walk(l.cgroup):
        try:
            pids = [int(x) for x in open(d + '/cgroup.procs').read().split()]
        except OSError:
            continue
        names = []
        for p in pids:
            try:
                names.append((p, open(f'/proc/{p}/comm').read().strip()))
            except OSError:
                pass
        out[os.path.relpath(d, l.cgroup)] = names
    return out


def crashed(l):
    tabs = l.ctl('tabs')
    st = {t['id']: t['state'] for t in tabs.get('tabs', [])}
    log = [x for x in l.ctl('log').get('log', []) if 'ended' in x]
    return st, log, ('crashed' in st.values()) or bool(log)


# --------------------------------------------------------------------------- crash
def t_crash(reps=8):
    """Row 101 steps: local file, follow its link to the web, another local file, a web
    page; then let the second tab sleep. Counts runs where any tab crashed."""
    sv = Server()
    rows = []
    env = {'LITE_GRACE_MS': '300', 'LITE_FREEZE_MB': '1'}
    env.update({k: v for k, v in os.environ.items() if k in ('LITE_KILL_LEFTOVERS', 'LITE_LEFTOVER_CHECK')})
    try:
        for i in range(reps):
            l = start(f'r4-crash-{i}', [f'{FIX}/tolink.html?to={sv.h}/next'], env=env)
            try:
                time.sleep(1.5)
                s = l.ctl('snapshot')['snap']
                l.ctl('click', ref(s, 'Out to the web'))
                time.sleep(2)
                l.ctl('open', f'{FIX}/page2.html')
                time.sleep(2)
                l.ctl('snapshot')
                c = l.ctl('open', f'{sv.h}/done')['tab']
                time.sleep(1.5)
                l.ctl('snapshot')
                before = cg_map(l)
                end = time.time() + 6
                while time.time() < end:
                    l.ctl('budget')
                    time.sleep(0.5)
                # The visible tab must still answer.
                snap = l.ctl('snapshot')
                st, log, bad = crashed(l)
                bad = bad or 'Done page' not in (snap.get('snap') or '')
                rows.append({'states': st, 'crashed': bad, 'ended': log[-4:], 'cg_before': before, 'cg_after': cg_map(l),
                             'log': [x for x in l.ctl('log')['log'] if 'placed' in x or 'leftover' in x or 'ended' in x][-10:]})
                say(f'run {i}: crashed={bad} states={st}')
            finally:
                l.stop()
    finally:
        sv.stop()
    n = sum(r['crashed'] for r in rows)
    return save({'test': 'r4-sleep-crash-101', 'pass': n == 0, 'crashed_runs': n, 'runs_total': reps,
                 'env': env, 'runs': rows})


# --------------------------------------------------------------------------- tabs
def t_tabs(n=25):
    """Row 104: 25 tabs with long titles. Every `tabs --json` page parses, following the
    `more` hints reaches all 25, the shown tab is on page one, plain pages < 4,000."""
    sv = Server()
    try:
        url = lambda i: f'{sv.h}/slow?ms=0&t=' + urllib.parse.quote(f'Tab {i:02d} ' + 'a very long title made of many words ' * 2)
        l = start('r4-tabs', [url(0)])
        try:
            for i in range(1, n):
                l.ctl('open', url(i))
                time.sleep(0.25)
            time.sleep(3)
            l.ctl('tab', 7)  # a tab in the middle is the shown one
            time.sleep(1)
            seen, pages, parsed_all, plain_max, shown_first, frm = [], 0, True, 0, None, None
            while pages < 30:
                args = ['tabs'] + (['--from', frm] if frm else [])
                rc, raw = ctl_text(l, '--json', *args)
                rc2, plain = ctl_text(l, *args)
                plain_max = max(plain_max, len(plain))
                try:
                    j = json.loads(raw)
                except ValueError:
                    parsed_all = False
                    break
                if 'tabs' not in j:
                    parsed_all = False
                    break
                if pages == 0:
                    shown_first = any(t.get('vis') for t in j['tabs'])
                seen += [t['id'] for t in j['tabs']]
                pages += 1
                m = re.search(r'--from (\d+)', j.get('more') or '')
                if not m:
                    break
                frm = m.group(1)
            ids = sorted(set(seen))
            checks = {'every --json page parses': parsed_all, 'all tabs reached': len(ids) == n,
                      'shown tab on page one': bool(shown_first), 'plain pages under 4000': plain_max < 4000}
            return save({'test': 'r4-tabs-pages-104', 'pass': all(checks.values()), 'checks': checks,
                         'pages': pages, 'ids': ids, 'plain_max': plain_max})
        finally:
            l.stop()
    finally:
        sv.stop()


# --------------------------------------------------------------------------- memfig
def t_memfig():
    """Row 100: `mem` and the window show lite's figure and the container's, labelled;
    the budget uses the higher. Local page; see bench/r4mem.py for real sites."""
    l = start('r4-memfig', [f'{FIX}/long.html'])
    try:
        time.sleep(6)
        m = l.ctl('mem')
        rc, plain = ctl_text(l, 'mem')
        win = m.get('window') or ''
        lite, cont, bud = m.get('mb'), m.get('container_mb'), m.get('budget_mb')
        checks = {'window shows both, labelled': 'lite' in win and 'container' in win,
                  'mem gives lite_mb and container_mb': m.get('lite_mb') is not None and cont is not None,
                  'budget is the higher': bud is not None and lite is not None and cont is not None and bud >= max(lite, cont) - 15,
                  'plain mem prints both': 'lite_mb' in plain and 'container_mb' in plain}
        return save({'test': 'r4-memfig-100', 'pass': all(checks.values()), 'checks': checks,
                     'mem': {k: m.get(k) for k in ('mb', 'lite_mb', 'container_mb', 'budget_mb', 'window', 'figure')}})
    finally:
        l.stop()


# --------------------------------------------------------------------------- lone
def t_lone():
    """Row 95: a page whose only outside scripts come from 127.0.0.2. After one and after
    three Full visits, Light still blocks 127.0.0.2. An old learned entry is ignored."""
    from r3 import Servers, ran
    sv = Servers()
    res, checks = {}, {}
    try:
        page = f'http://localhost:{sv.a.port}/light?out={sv.own}&own={sv.own}'
        for visits in (1, 3):
            prof = os.path.join(ROOT, 'run', f'profile-r4-lone-{visits}-{int(time.time())}')
            l = start(f'r4-lone-{visits}', [page], profile=prof)
            try:
                time.sleep(4.5)  # lite looks at the scripts a page loaded 3 s after load
                for _ in range(visits - 1):
                    l.ctl('reload')
                    time.sleep(4.5)
                full = ran(l)
                l.ctl('mode', 'light')
                time.sleep(2.5)
                res[visits] = {'full': full, 'light': ran(l)}
            finally:
                l.stop()
            checks[f'{visits} Full visit(s): 127.0.0.2 blocked in Light'] = res[visits]['light'] == ['inline', 'self']
        # An entry learned by the old rule, written into a new profile before start.
        prof = os.path.join(ROOT, 'run', f'profile-r4-lone-old-{int(time.time())}')
        os.makedirs(prof, exist_ok=True)
        with open(os.path.join(prof, 'script-hosts.json'), 'w') as f:
            json.dump({'version': 1, 'script_hosts': {'127.0.0.2': ['localhost']}}, f)
        with open(os.path.join(prof, 'site-modes.json'), 'w') as f:
            json.dump({'version': 1, 'sites': {'localhost': 'light'}}, f)
        l = start('r4-lone-old', [page], profile=prof)
        try:
            time.sleep(2.5)
            res['old'] = {'light': ran(l), 'mode': l.ctl('mode').get('mode')}
        finally:
            l.stop()
        checks['old learned entry ignored'] = res['old']['light'] == ['inline', 'self'] and res['old']['mode'] == 'light'
    finally:
        sv.stop()
    return save({'test': 'r4-lone-host-95', 'pass': all(checks.values()), 'checks': checks, 'detail': res})


TESTS = {'crash': t_crash, 'tabs': t_tabs, 'memfig': t_memfig, 'lone': t_lone}

if __name__ == '__main__':
    which = sys.argv[1] if len(sys.argv) > 1 else 'all'
    arg = [int(sys.argv[2])] if len(sys.argv) > 2 else []
    names = list(TESTS) if which == 'all' else [which]
    results = {}
    for n in names:
        try:
            results[n] = TESTS[n](*arg)
        except Exception as e:  # a crash in a test is a failure, recorded
            results[n] = save({'test': f'r4-{n}', 'pass': False, 'error': repr(e)[:300]})
    say('SUMMARY', json.dumps(results))
    sys.exit(0 if all(results.values()) else 1)
