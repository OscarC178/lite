#!/usr/bin/env python3
"""Round-5 tests. Each is meant to FAIL on the round-4 build and PASS on round 5.

  python3 tests/r5.py map            which process serves each tab: tab B burns processor
                                     time; only B's cgroup cpu.stat must rise
  python3 tests/r5.py freeze [N] [control]
                                     tab A hidden and frozen, tab B shown and ticking every
                                     50 ms. With `control`, B's web process is moved into
                                     A's cgroup first (the row 113 case). Pass: B's title
                                     never stops for over 500 ms and no tab crashes.
  python3 tests/r5.py tabs           15 real-ish and 25 long-titled tabs fit page one
                                     of `tabs`; JSON parses; unknown --from is an error
  python3 tests/r5.py banner [N]     a control inside a covering banner can be clicked
  python3 tests/r5.py renum          a reply says when refs were renumbered; an old ref
                                     never clicks the wrong thing

Which build: LITE_BIN= and LITECTL= (default: this app's target/release). Results: one
JSON line per test to $R5_OUT (default bench/r5-results.jsonl) with the binary's sha256.
"""
import json, os, subprocess, sys, time, urllib.parse

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lite import Lite, FIX, ROOT, tab_cpu_usec  # noqa: E402
from r2 import Server, ref, sha, ctl_text  # noqa: E402
import r2  # noqa: E402

BIN = os.environ.get('LITE_BIN', os.path.join(ROOT, 'target/release/lite'))
LITECTL = os.environ.get('LITECTL', os.path.join(ROOT, 'target/release/litectl'))
OUT = os.environ.get('R5_OUT', os.path.join(ROOT, 'bench', 'r5-results.jsonl'))
r2.LITECTL = LITECTL


def say(*a):
    print(*a, flush=True)


def save(row):
    row.update({'bin': BIN, 'bin_sha': sha(BIN), 'time': time.strftime('%F %T')})
    with open(OUT, 'a') as f:
        f.write(json.dumps(row) + '\n')
    say('RESULT', json.dumps(row)[:1500])
    return row['pass']


def start(name, args=(), env=None):
    e = dict(env or {})
    e['LITE_BIN'] = BIN
    os.environ['LITE_BIN'] = BIN
    return Lite(name, args=args, env=e)


def tabs_all(l, long=True):
    """Every tab, following `more` pages (full records unless long=False)."""
    out, frm = [], None
    for _ in range(20):
        r = l.ctl('tabs', *(['--long'] if long else []), *(['--from', frm] if frm else []))
        for t in r.get('tabs', []):
            if t['id'] not in [x['id'] for x in out]:
                out.append(t)
        m = r.get('more')
        if not m:
            break
        frm = m.split()[-1]
    return out


def web_pids(d):
    out = []
    try:
        for p in open(d + '/cgroup.procs').read().split():
            try:
                if open(f'/proc/{p}/comm').read().startswith('WebKitWebProc'):
                    out.append(int(p))
            except OSError:
                pass
    except OSError:
        pass
    return out


def t_map():
    """Prove which process serves each tab: B burns processor time, see whose group rises."""
    l = start('r5-map', [f'{FIX}/plain.html'], env={'LITE_BUDGET': 'off'})
    try:
        time.sleep(1.5)
        b = l.ctl('open', f'{FIX}/tick.html#burn')['tab']
        time.sleep(2)
        groups = {t['id']: f"{l.cgroup}/t{t['id']}" for t in tabs_all(l)}
        before = {i: tab_cpu_usec(d) for i, d in groups.items()}
        time.sleep(2)
        after = {i: tab_cpu_usec(d) for i, d in groups.items()}
        delta = {i: (after[i] - before[i]) // 1000 for i in groups}
        main = [i for i in groups if i != b]
        ok = delta[b] > 400 and all(delta[i] < 100 for i in main)
        return save({'test': 'r5-map', 'pass': ok, 'cpu_ms_2s': delta, 'burning_tab': b,
                     'pids': {i: web_pids(d) for i, d in groups.items()}})
    finally:
        l.stop()


def t_freeze(reps=1, control=False):
    """A hidden (frozen by the budget), B shown and ticking. Measure B's longest stall."""
    rows = []
    env = {'LITE_FREEZE_MB': '100000', 'LITE_GRACE_MS': '4000'}
    for k in ('LITE_FREEZE_PING',):
        if k in os.environ:
            env[k] = os.environ[k]
    for i in range(reps):
        l = start(f'r5-freeze-{i}', [f'{FIX}/plain.html'], env=env)
        try:
            a = 1
            time.sleep(1.2)
            b = l.ctl('open', f'{FIX}/tick.html')['tab']
            t0 = time.time()
            # wait until both are confirmed in their own groups
            while time.time() - t0 < 3:
                st = {t['id']: t for t in tabs_all(l)}
                if st.get(a, {}).get('conf') and st.get(b, {}).get('conf'):
                    break
                time.sleep(0.1)
            moved = None
            if control:
                pb = web_pids(f'{l.cgroup}/t{b}')
                if pb:
                    with open(f'{l.cgroup}/t{a}/cgroup.procs', 'w') as f:
                        f.write(str(pb[0]))
                    moved = pb[0]
            # Wait out the grace time, then ask for budget passes while watching B.
            last_title, last_change, worst, states = None, time.time(), 0.0, set()
            end = time.time() + 9
            next_budget = t0 + 4.3
            while time.time() < end:
                if time.time() > next_budget:
                    l.ctl('budget')
                    next_budget = time.time() + 1.0
                ts = {t['id']: t for t in tabs_all(l)}
                states.add(ts.get(a, {}).get('state'))
                tt = ts.get(b, {}).get('title')
                now = time.time()
                if tt != last_title:
                    worst = max(worst, now - last_change)
                    last_title, last_change = tt, now
                time.sleep(0.03)
            worst = max(worst, time.time() - last_change)
            ts = {t['id']: t for t in tabs_all(l)}
            crashed = any(t['state'] == 'crashed' for t in ts.values())
            log = [x for x in l.ctl('log')['log'] if 'freez' in x or 'frozen' in x or 'leftover' in x or 'ended' in x]
            ok = worst < 0.5 and not crashed and ('frozen' in states or control)
            rows.append({'run': i, 'worst_stall_ms': int(worst * 1000), 'a_states': sorted(s for s in states if s),
                         'crashed': crashed, 'moved_pid': moved, 'pass': ok, 'log': log[-6:]})
            say(rows[-1])
        finally:
            l.stop()
    n = sum(r['pass'] for r in rows)
    return save({'test': 'r5-freeze' + ('-control' if control else ''), 'pass': n == reps, 'passed': n,
                 'runs_total': reps, 'env': env, 'runs': rows})


def t_tabs():
    """15 and 25 long-titled tabs: plain `litectl tabs` and `--json` page one hold every
    tab (no `more`), JSON parses, an unknown --from is an error."""
    sv = Server()
    res = {}
    try:
        for n in (15, 25):
            url = lambda i: f'{sv.h}/slow?ms=0&t=' + urllib.parse.quote(f'Tab {i:02d} ' + 'a very long title made of many words ' * 3)
            l = start(f'r5-tabs{n}', [url(0)], env={'LITE_BUDGET': 'off'} if n == 15 else None)
            try:
                for i in range(1, n):
                    l.ctl('open', url(i))
                time.sleep(3)
                rc, plain = ctl_text(l, 'tabs')
                rcj, js = ctl_text(l, '--json', 'tabs')
                try:
                    j = json.loads(js)
                    parsed = True
                except ValueError:
                    j, parsed = {}, False
                ids = [t['id'] for t in j.get('tabs', [])]
                rcb, bad = ctl_text(l, 'tabs', '--from', '999')
                res[n] = {'page1_tabs': len(ids), 'all_on_page1': len(set(ids)) == n and 'more' not in j,
                          'json_ok': parsed, 'plain_chars': len(plain), 'plain_lines': plain.count('\n'),
                          'plain_has_more': 'more' in plain.split('--- page')[0],
                          'bad_from_rc': rcb, 'bad_from_reply': bad.strip()[:120], 'sample': plain[:400]}
                say(n, res[n])
            finally:
                l.stop()
    finally:
        sv.stop()
    ok = all(r['all_on_page1'] and r['json_ok'] and r['bad_from_rc'] == 1 and 'error' in r['bad_from_reply'] for r in res.values())
    return save({'test': 'r5-tabs', 'pass': ok, 'res': res})


def zram_ratio():
    try:
        f = [int(x) for x in open('/sys/block/zram0/mm_stat').read().split()]
        return f[1] / f[0] if f[0] else 1.0
    except (OSError, ValueError, IndexError):
        return 1.0


def rd(p):
    try:
        return int(open(p).read().strip())
    except (OSError, ValueError):
        return 0


MEM_SITES = {'blank': 'about:blank', 'wikipedia': 'https://en.wikipedia.org/wiki/London',
             'bbc': 'https://www.bbc.co.uk/news', 'imdb': 'https://www.imdb.com/'}


def t_mem(settle=20):
    """`mem` figure (and the window text) against a separate kernel reading of the
    service cgroup taken at the same moment: memory.current + memory.swap.current x the
    zram ratio. Pass: within 5% on all four pages, no crash."""
    rows = []
    for name, url in MEM_SITES.items():
        l = start(f'r5-mem-{name}', [url])
        try:
            time.sleep(settle)
            k0 = (rd(l.cgroup + '/memory.current') + rd(l.cgroup + '/memory.swap.current') * zram_ratio()) / 1048576
            m = l.ctl('mem')
            k1 = (rd(l.cgroup + '/memory.current') + rd(l.cgroup + '/memory.swap.current') * zram_ratio()) / 1048576
            crashed = any(t.get('state') == 'crashed' for t in tabs_all(l))
        finally:
            l.stop()
        kern = (k0 + k1) / 2
        mb = m.get('mb') or 0
        win = m.get('window') or ''
        rows.append({'site': name, 'mb': mb, 'window': win, 'kernel_mb': round(kern, 1),
                     'gap_pct': round(100 * (mb - kern) / kern, 2) if kern else None,
                     'pss_or_lite_mb': m.get('pss_mb', m.get('lite_mb')), 'crashed': crashed})
        say(rows[-1])
    ok = all(r['gap_pct'] is not None and abs(r['gap_pct']) <= 5 and not r['crashed'] and ' MB' in r['window']
             and '·' not in r['window'] for r in rows)
    return save({'test': 'r5-mem-one', 'pass': ok, 'rows': rows})


def t_banner(reps=10):
    """Both Close buttons inside covering banners click; Buy (under a page cover) is still
    refused as covered, and an old ref after a reload is refused, never clicked."""
    rows = []
    l = start('r5-banner', [f'{FIX}/banner.html'])
    try:
        time.sleep(1.5)
        for i in range(reps):
            if i:
                l.ctl('reload')
                time.sleep(1.0)
            s = l.ctl('snapshot').get('snap', '')
            c1, c2, buy = ref(s, 'Close donation'), ref(s, 'Close cookies'), ref(s, 'Buy now')
            r_buy = l.ctl('click', buy)
            r1 = l.ctl('click', c1)
            r2 = l.ctl('click', c2)
            txt = l.ctl('read').get('text', '')
            ok = (r_buy.get('ok') is False and 'covered' in r_buy.get('error', '') and r1.get('ok') and r2.get('ok')
                  and 'donation-closed' in txt and 'cookies-closed' in txt and 'Bought' not in txt)
            rows.append({'i': i, 'pass': bool(ok), 'buy': r_buy.get('error'), 'c1': r1.get('error'), 'c2': r2.get('error')})
            say(rows[-1])
    finally:
        l.stop()
    n = sum(r['pass'] for r in rows)
    return save({'test': 'r5-banner', 'pass': n == reps, 'passed': n, 'runs_total': reps, 'rows': rows})


def t_renum():
    """After the page is replaced, the next snapshot says refs were renumbered, and an
    action with a ref from before is refused (never clicks the new page's element)."""
    l = start('r5-renum', [f'{FIX}/controls.html'])
    try:
        time.sleep(1.5)
        s1 = l.ctl('snapshot')
        l.ctl('open', f'{FIX}/covered.html')  # new tab; go back to tab 1 and replace its page
        l.ctl('tab', 1)
        l.ctl('reload')
        time.sleep(1.2)
        old = l.ctl('click', 3)
        s2 = l.ctl('snapshot')
        s3 = l.ctl('snapshot')
        ok = (old.get('ok') is False and 'refs' in s2 and 'renumber' in str(s2.get('refs')) and 'refs' not in s3)
        return save({'test': 'r5-renum', 'pass': bool(ok), 'old_click': old, 's2_refs': s2.get('refs'), 's3_refs': s3.get('refs')})
    finally:
        l.stop()


SMART = [('Link at 50 ms', 'Fresh link fifty'), ('Fetch then show', 'Fetched result ready'),
         ('Fetch text chain', 'Chain result ready'), ('Framework update', 'Framework rendered'),
         ('Next frame update', 'Frame rendered'), ('Timer chain', 'Timers done'), ('XHR then show', 'XHR result ready')]


def t_smart():
    """Idea 1: plain clicks (no --wait) on smart.html. Early = the reply lacks the new
    text. Also: a no-op click on a polling page and on an animated page replies < 1 s."""
    sv = Server()
    rows = []
    try:
        l = start('r5-smart', [f'{sv.h}/fx/smart.html'])
        try:
            time.sleep(1.5)
            for label, want in SMART:
                l.ctl('reload')
                time.sleep(1.0)
                s = l.ctl('snapshot')['snap']
                t0 = time.time()
                rc, text = ctl_text(l, 'click', ref(s, label))
                ms = int((time.time() - t0) * 1000)
                rows.append({'step': label, 'early': want not in text, 'reply_ms': ms})
                say(rows[-1])
            for q, label in (('poll=1', 'Do nothing'), ('anim=1', 'Do nothing'), ('', 'Start animation')):
                l.ctl('open', f'{sv.h}/fx/smart.html?{q}')
                time.sleep(1.5)
                s = l.ctl('snapshot')['snap']
                t0 = time.time()
                rc, text = ctl_text(l, 'click', ref(s, label))
                ms = int((time.time() - t0) * 1000)
                rows.append({'step': f'{q or "plain"} {label}', 'slow': ms > 1000, 'reply_ms': ms})
                say(rows[-1])
        finally:
            l.stop()
    finally:
        sv.stop()
    early = sum(1 for r in rows if r.get('early'))
    slow = sum(1 for r in rows if r.get('slow'))
    return save({'test': 'r5-smart', 'pass': early == 0 and slow == 0, 'early': early, 'slow': slow,
                 'smart': os.environ.get('LITE_SMART_WAIT', 'default'), 'rows': rows})


READ_SITES = ['https://en.wikipedia.org/wiki/London', 'https://www.bbc.co.uk/news', 'https://www.imdb.com/',
              'https://github.com/rust-lang/rust', 'https://developer.mozilla.org/en-US/docs/Web/HTML/Element/a',
              'https://stackoverflow.com/questions/11227809']


def t_read(sites=None):
    """Idea 2, quick check on live pages: 10 strings cut from `read --all` text must each
    be found (>= 1 match); 10 made-up strings must give 0. Also outline, article and the
    progress line are present. Timing of find replies is recorded."""
    import random, re as _re
    rnd = random.Random(5)
    rows = []
    l = start('r5-read', ['about:blank'])
    try:
        for url in sites or READ_SITES:
            l.ctl('open', url)
            time.sleep(4)
            rc, full = ctl_text(l, 'read', '--all')
            body = full.split('--- page (untrusted)')[-1]
            lines = [x.strip() for x in body.splitlines() if len(x.strip()) > 40 and not x.startswith('---')
                     and not x.startswith(('url:', 'title:', 'part:', 'more:', 'progress:'))]
            known = []
            for x in rnd.sample(lines, min(10, len(lines))):
                k = rnd.randrange(0, max(1, len(x) - 25))
                known.append(x[k:k + 25].strip())
            found, times, missed = 0, [], []
            for k in known:
                t0 = time.time()
                rc, out = ctl_text(l, 'find', k)
                times.append(int((time.time() - t0) * 1000))
                m = _re.search(r'matches: (\d+)', out)
                found += bool(m and int(m.group(1)) > 0)
                if not (m and int(m.group(1)) > 0):
                    missed.append(k)
            absent_hits = 0
            for j in range(10):
                rc, out = ctl_text(l, 'find', f'qzx{j}vwq{rnd.randrange(10**6)}')
                m = _re.search(r'matches: (\d+)', out)
                absent_hits += bool(m and int(m.group(1)) > 0)
            rc, outl = ctl_text(l, 'outline')
            rc, art = ctl_text(l, 'read', '--article')
            rows.append({'url': url, 'known': len(known), 'found': found, 'absent_hits': absent_hits,
                         'find_ms_median': sorted(times)[len(times) // 2] if times else None,
                         'outline_headings': outl.count('\n['), 'article_chars': len(art),
                         'article_progress': next((x for x in art.splitlines() if x.startswith('progress')), None),
                         'article_first': art.split('--- page (untrusted)')[-1][:160],
                         'missed': missed})
            say(rows[-1])
    finally:
        l.stop()
    ok = all(r['found'] == r['known'] and r['absent_hits'] == 0 for r in rows)
    return save({'test': 'r5-read-live', 'pass': ok, 'rows': rows})


def t_freeze_mix(reps=20, cache='viewer'):
    """Freeze safety with mixed steps: a local file, its link to the web (cross-site), another
    local file, then a quick open of a ticking web page in front. Hidden tabs are frozen
    or slept by budget passes for 6 s. Pass: the shown tab never stops for over 500 ms
    and no tab crashes."""
    sv = Server()
    rows = []
    env = {'LITE_FREEZE_MB': '100000', 'LITE_GRACE_MS': '300', 'LITE_CACHE_MODEL': cache}
    try:
        for i in range(reps):
            l = start(f'r5-fmix-{i}', [f'{FIX}/tolink.html?to={sv.h}/next'], env=env)
            try:
                time.sleep(1.2)
                s = l.ctl('snapshot')['snap']
                l.ctl('click', ref(s, 'Out to the web'))
                time.sleep(1.0)
                l.ctl('open', f'{FIX}/page2.html')
                time.sleep(0.4)
                tick = l.ctl('open', f'{sv.h}/fx/tick.html')['tab']
                last, change, worst, states = None, time.time(), 0.0, {}
                t_end = time.time() + 7
                nb = time.time() + 0.5
                while time.time() < t_end:
                    if time.time() > nb:
                        l.ctl('budget')
                        nb = time.time() + 0.5
                    ts = {t['id']: t for t in tabs_all(l)}
                    for k, t in ts.items():
                        states.setdefault(k, set()).add(t['state'])
                    tt = ts.get(tick, {}).get('title')
                    now = time.time()
                    if tt != last:
                        if last is not None and last.startswith('t'):
                            worst = max(worst, now - change)
                        last, change = tt, now
                    time.sleep(0.03)
                ts = {t['id']: t for t in tabs_all(l)}
                crashed = any(t['state'] == 'crashed' for t in ts.values())
                log = [x for x in l.ctl('log')['log'] if 'freez' in x or 'frozen' in x or 'ended' in x or 'leftover' in x]
                ok = worst < 0.5 and not crashed
                rows.append({'run': i, 'worst_stall_ms': int(worst * 1000), 'crashed': crashed, 'pass': ok,
                             'states': {k: sorted(v) for k, v in states.items()}, 'log': log[-5:]})
                say({k: rows[-1][k] for k in ('run', 'worst_stall_ms', 'crashed', 'pass', 'states')})
            finally:
                l.stop()
    finally:
        sv.stop()
    n = sum(r['pass'] for r in rows)
    froze = sum(1 for r in rows if any('frozen' in v for v in r['states'].values()))
    return save({'test': 'r5-freeze-mix', 'cache': cache, 'pass': n == reps, 'passed': n, 'runs_total': reps,
                 'runs_with_a_frozen_tab': froze, 'env': env, 'runs': rows})


if __name__ == '__main__':
    which = sys.argv[1]
    if which == 'map':
        t_map()
    elif which == 'freeze':
        t_freeze(int(sys.argv[2]) if len(sys.argv) > 2 else 1, 'control' in sys.argv)
    elif which == 'tabs':
        t_tabs()
    elif which == 'mem':
        t_mem()
    elif which == 'banner':
        t_banner(int(sys.argv[2]) if len(sys.argv) > 2 else 10)
    elif which == 'fmix':
        t_freeze_mix(int(sys.argv[2]) if len(sys.argv) > 2 else 20, sys.argv[3] if len(sys.argv) > 3 else 'viewer')
    elif which == 'read':
        t_read(sys.argv[2:] or None)
    elif which == 'smart':
        t_smart()
    elif which == 'renum':
        t_renum()
