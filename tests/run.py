#!/usr/bin/env python3
"""Round-1 acceptance tests and benchmarks for lite (Part A).

  python3 tests/run.py unit        cargo unit tests (socket user check, reply cap, sites)
  python3 tests/run.py a-a         SIGKILL lite with a frozen tab -> no processes after 10 s
  python3 tests/run.py a-b         edited form survives going over budget
  python3 tests/run.py a-c         frozen tab: "frozen 1" and flat CPU for 10 s
  python3 tests/run.py a-d [runs]  T1: 15 real URLs, persistent profile (default 3 runs)
  python3 tests/run.py a-e         T2: 10 switches to frozen and 10 to asleep tabs
  python3 tests/run.py a-f [runs]  T3: scroll frame times, lite vs plain WebKit, GPU on/off
  python3 tests/run.py crash       A3: crashed page -> Reload works
  python3 tests/run.py part-a      unit, a-a, a-b, a-c, crash (the quick ones)
  python3 tests/run.py b-a         socket path/modes, wrong-user unit test, page and web process cannot see lite
  python3 tests/run.py b-b [runs]  snapshot, re-render, click the old ref -> refused, nothing clicked
  python3 tests/run.py b-c [runs]  covered button -> refused, naming the cover
  python3 tests/run.py b-d         20 click/fill/press steps on fixtures, page scripts on
  python3 tests/run.py b-e         eval without --debug -> refused
  python3 tests/run.py b-f [runs]  T4: bench/ai-tasks.md with lite, then agent-browser (bench/t4.py)
  python3 tests/run.py i23 [runs]  idea 23: fixed waits vs auto-settle on 10 delayed steps
  python3 tests/run.py part-b      b-a, b-b, b-c, b-d, b-e

Every result is appended to bench/results.json, failures included.
"""
import json, os, signal, subprocess, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lite import Lite, FIX, ROOT, RUN, record, median, pct, tab_cpu_usec, power_profile, ramguard

# The 15 URLs from research/fifteen.py, same order.
FIFTEEN = '''https://en.wikipedia.org/wiki/London https://www.bbc.co.uk/news https://github.com/servo/servo https://news.ycombinator.com/ https://www.theguardian.com/uk
https://developer.mozilla.org/en-US/docs/Web/HTML https://stackoverflow.com/questions https://www.gov.uk/ https://www.reuters.com/ https://docs.rs/gtk4/latest/gtk4/
https://archlinux.org/ https://www.rust-lang.org/ https://www.imdb.com/ https://www.nhs.uk/ https://en.wikipedia.org/wiki/Rust_(programming_language)'''.split()


def say(*a):
    print(*a, flush=True)


def wait_for(fn, secs, step=0.25):
    end = time.time() + secs
    while time.time() < end:
        v = fn()
        if v:
            return v
        time.sleep(step)
    return None


def frozen_tab(l):
    t = l.ctl('tabs')
    x = next((x for x in t['tabs'] if x['state'] == 'frozen'), None)
    if x:
        x['cg'] = l.cgroup + f"/t{x['id']}"
    return x


def cg_frozen(path):
    return 'frozen 1' in open(path + '/cgroup.events').read()


# --------------------------------------------------------------------------- unit
def t_unit():
    r = subprocess.run([os.path.expanduser('~/Work/ai-workstation-lab/bin/agent-run'), '-q', '-m', '2G', '-n', 'lite-test', '--',
                        'cargo', 'test', '--release', '-j2', '--offline', '--bin', 'lite'],
                       cwd=ROOT, capture_output=True, text=True, timeout=1200)
    out = r.stdout + r.stderr
    ok = r.returncode == 0
    say(out[-1500:])
    line = next((x for x in out.splitlines() if x.startswith('test result')), 'no result line')
    record([{'test': 'unit', 'metric': 'cargo test', 'pass': ok, 'detail': line, 'script': 'tests/run.py unit'}])
    return ok


# --------------------------------------------------------------------------- A-a
def t_aa():
    """First automated test (round-1 decision 'Frozen orphans')."""
    l = Lite('a-a', args=[FIX + '/busy.html'], env={'LITE_GRACE_MS': '500'})
    try:
        l.ctl('open', FIX + '/plain.html')
        ft = wait_for(lambda: frozen_tab(l), 15)
        if not ft or not cg_frozen(ft['cg']):
            say('A-a: could not get a frozen tab', ft)
            record([{'test': 'A-a', 'metric': 'orphans after SIGKILL', 'pass': False, 'detail': 'no frozen tab to test with',
                     'script': 'tests/run.py a-a'}])
            return False
        # Snapshot every process we own, with start times so PID reuse cannot fool us.
        before = {}
        for p in l.all_pids():
            try:
                before[p] = open(f'/proc/{p}/stat').read().rsplit(')', 1)[1].split()[19]
            except OSError:
                pass
        say(f'A-a: {len(before)} processes, frozen tab {ft["id"]}; SIGKILL lite pid {l.pid}')
        t0 = time.time()
        os.kill(l.pid, signal.SIGKILL)  # lite's own PID, which this test started

        def alive():
            left = []
            for p, st in before.items():
                try:
                    if open(f'/proc/{p}/stat').read().rsplit(')', 1)[1].split()[19] == st:
                        left.append(p)
                except OSError:
                    pass
            return left

        gone = wait_for(lambda: not alive(), 10, 0.1)
        secs = round(time.time() - t0, 2)
        left = alive()
        ok = bool(gone) and not left
        say(f'A-a: {"PASS" if ok else "FAIL"} - left {left} after {secs} s')
        record([{'test': 'A-a', 'metric': 'orphans 10 s after SIGKILL with a frozen tab', 'pass': ok,
                 'value': len(left), 'unit': 'processes', 'seconds_to_clean': secs, 'procs_before': len(before),
                 'script': 'tests/run.py a-a'}])
        return ok
    finally:
        l.stop()


# --------------------------------------------------------------------------- A-b
TYPE_JS = '''const el = document.getElementById("notes"); el.focus();
// execCommand gives trusted input events like real typing (faked ones no longer count, round 2).
document.execCommand("insertText", false, "lite keeps this text");
return el.value;'''


def t_ab():
    # A low freeze ceiling makes "over budget" happen with local pages, so every
    # hidden tab must sleep; the edited form must stay awake regardless.
    l = Lite('a-b', args=['--debug', FIX + '/form.html'], env={'LITE_GRACE_MS': '500', 'LITE_FREEZE_MB': '150'})
    try:
        time.sleep(1.5)
        typed = l.ctl('eval', TYPE_JS).get('value')
        time.sleep(0.5)
        for i in range(6):
            l.ctl('open', FIX + ('/long.html' if i % 2 else '/busy.html'))
            time.sleep(1.5)
        time.sleep(4)
        t = l.ctl('tabs')
        form = t['tabs'][0]
        m = l.ctl('mem')
        say('A-b: counts', t['counts'], 'form tab', form['state'], form['keep'], 'total MB', m['pss']['mb'])
        sw = l.ctl('tab', form['id'])
        back = l.ctl('eval', 'return document.getElementById("notes").value').get('value')
        over = m['pss']['mb'] >= 150
        ok = back == typed == 'lite keeps this text' and form['state'] == 'awake' and over
        say(f'A-b: {"PASS" if ok else "FAIL"} typed={typed!r} back={back!r} over_budget={over}')
        record([{'test': 'A-b', 'metric': 'form text after going over budget', 'pass': ok, 'typed': typed, 'after': back,
                 'form_tab_state': form['state'], 'counts': t['counts'], 'total_mb': m['pss']['mb'], 'freeze_mb': 150,
                 'switch_ms': sw.get('ms'),
                 'note': 'typing is synthetic input events via eval (untrusted); real keyboard typing not tested',
                 'script': 'tests/run.py a-b'}])
        return ok
    finally:
        l.stop()


# --------------------------------------------------------------------------- A-c
def t_ac():
    l = Lite('a-c', args=[FIX + '/busy.html'], env={'LITE_GRACE_MS': '500'})
    try:
        time.sleep(2)
        t = l.ctl('tabs')['tabs'][0]
        cg1 = l.cgroup + f"/t{t['id']}"
        a0 = tab_cpu_usec(cg1)
        time.sleep(2)
        awake_ms_per_s = (tab_cpu_usec(cg1) - a0) / 1000 / 2
        l.ctl('open', FIX + '/plain.html')
        ft = wait_for(lambda: frozen_tab(l), 15)
        if not ft:
            record([{'test': 'A-c', 'metric': 'frozen CPU', 'pass': False, 'detail': 'tab never froze', 'script': 'tests/run.py a-c'}])
            return False
        time.sleep(1)  # let the reclaim finish
        ev = cg_frozen(ft['cg'])
        c0 = tab_cpu_usec(ft['cg'])
        samples = []
        for _ in range(10):
            time.sleep(1)
            samples.append(tab_cpu_usec(ft['cg']))
        used_ms = (samples[-1] - c0) / 1000
        still = cg_frozen(ft['cg'])
        ok = ev and still and used_ms < 10
        say(f'A-c: {"PASS" if ok else "FAIL"} frozen1={ev}/{still} cpu over 10 s = {used_ms:.2f} ms (awake: {awake_ms_per_s:.0f} ms/s)')
        record([{'test': 'A-c', 'metric': 'frozen tab CPU over 10 s', 'pass': ok, 'value': round(used_ms, 2), 'unit': 'ms CPU',
                 'frozen_1': ev and still, 'awake_cpu_ms_per_s': round(awake_ms_per_s), 'script': 'tests/run.py a-c'}])
        return ok
    finally:
        l.stop()


# --------------------------------------------------------------------------- A-d (T1)
def sys_used():
    m = {l.split(':')[0]: int(l.split()[1]) for l in open('/proc/meminfo')}
    z = open('/sys/block/zram0/mm_stat').read().split()
    return ((m['MemTotal'] - m['MemAvailable']) * 1024 + int(z[2])) / 2**20


def t_ad(runs=3):
    profile = os.path.join(RUN, 'profile-t1')  # persistent across the 3 runs
    rows = []
    for run in range(1, runs + 1):
        base = sys_used()
        l = Lite(f't1-run{run}', args=[FIFTEEN[0]], profile=profile)
        peak = {'pss': 0, 'cg': 0}
        try:
            def sample():
                m = l.ctl('mem')
                peak['pss'] = max(peak['pss'], m['pss']['mb'])
                peak['cg'] = max(peak['cg'], (m['cg'] or {}).get('mb', 0))
                return m
            for i, u in enumerate(FIFTEEN):
                if i:
                    l.ctl('open', u)
                for _ in range(3):  # 9 s per URL, as fifteen.py
                    time.sleep(3)
                    sample()
                say(f'T1 run {run}: {i + 1}/15 pss {peak["pss"]} peak')
            m9 = sample()
            sys9 = sys_used() - base
            counts9 = l.ctl('tabs')['counts']
            # Settle to 120 s after the last URL (9 s already passed).
            end = time.time() + 111
            while time.time() < end:
                time.sleep(3)
                sample()
            m120 = sample()
            sys120 = sys_used() - base
            tabs = l.ctl('tabs')
            log = l.ctl('log')['log']
            row = {'test': 'A-d', 'metric': 'T1 15 tabs total memory', 'run': run, 'unit': 'MB',
                   'pss_9s': m9['pss']['mb'], 'cg_9s': m9['cg']['mb'], 'sys_delta_9s': round(sys9),
                   'pss_120s': m120['pss']['mb'], 'cg_120s': m120['cg']['mb'], 'sys_delta_120s': round(sys120),
                   'cg_by_type_120s': m120['cg']['by_type_mb'], 'pss_parts_120s': m120['pss'],
                   'peak_pss': peak['pss'], 'peak_cg': peak['cg'], 'counts_9s': counts9, 'counts_120s': tabs['counts'],
                   'titles_missing': [t['id'] for t in tabs['tabs'] if not t['title']],
                   'unconfirmed_notes': [x for x in log if 'cross-site' in x or 'answered while frozen' in x or 'never said' in x],
                   'profile': 'persistent run/profile-t1', 'gpu': 'default', 'script': 'tests/run.py a-d'}
            say(json.dumps(row)[:1200])
            rows.append(row)
            record([row])
        finally:
            l.stop()
        time.sleep(5)
    p = [r['pss_120s'] for r in rows]
    if rows:
        c = [r['cg_120s'] for r in rows]
        s = [r['sys_delta_120s'] for r in rows]
        gap = max(max(c[i], s[i]) / p[i] - 1 for i in range(len(rows)))
        ok = median(p) < 500 and max(p) < 500 and gap <= 0.15
        summary = {'test': 'A-d', 'metric': 'T1 summary at 120 s', 'runs': len(rows), 'unit': 'MB',
                   'pss_median': median(p), 'pss_worst': max(p), 'cg_median': median(c), 'cg_worst': max(c),
                   'sys_median': median(s), 'sys_worst': max(s),
                   'pss_9s_median': median([r['pss_9s'] for r in rows]),
                   'peak_pss_worst': max(r['peak_pss'] for r in rows), 'peak_cg_worst': max(r['peak_cg'] for r in rows),
                   'max_gap_vs_pss': round(gap, 3), 'pass': ok,
                   'claim': 'T1 met' if ok else ('T1 NOT claimed: figure 2 or 3 is over 15% above figure 1' if gap > 0.15 else 'T1 missed'),
                   'script': 'tests/run.py a-d'}
        say(json.dumps(summary))
        record([summary])
        return ok
    return False


# --------------------------------------------------------------------------- A-e (T2)
def t_ae():
    rows = []
    # Frozen: two light real pages, alternate. The hidden one freezes after the grace.
    l = Lite('t2', args=['https://en.wikipedia.org/wiki/London'], env={'LITE_GRACE_MS': '1000'},
             profile=os.path.join(RUN, 'profile-t1'))
    try:
        a = l.ctl('tabs')['tabs'][0]['id']
        time.sleep(8)
        b = l.ctl('open', 'https://www.gov.uk/')['tab']
        time.sleep(8)
        fz, other = [], []
        target = a
        for i in range(10):
            ok = wait_for(lambda: (frozen_tab(l) or {}).get('id') == target, 12)
            r = l.ctl('tab', target)
            (fz if r.get('from') == 'frozen' and ok else other).append(r.get('ms'))
            say('T2 frozen switch', i + 1, r)
            target = b if target == a else a
            time.sleep(1)
        # Asleep: three more tabs so the least recent one is always asleep.
        c = l.ctl('open', 'https://archlinux.org/')['tab']
        time.sleep(8)
        order = [a, b, c]
        asl, other2 = [], []
        for i in range(10):
            tabs = {t['id']: t for t in l.ctl('tabs')['tabs']}
            target = next((x for x in order if tabs[x]['state'] == 'asleep'), None)
            if target is None:
                time.sleep(3)
                continue
            r = l.ctl('tab', target)
            (asl if r.get('from') == 'asleep' and r.get('ok') else other2).append(r.get('ms'))
            say('T2 asleep switch', i + 1, r)
            time.sleep(5)
        counts = l.ctl('tabs')['counts']
    finally:
        l.stop()
    row = {'test': 'A-e', 'metric': 'T2 tab switch time', 'unit': 'ms',
           'frozen_n': len(fz), 'frozen_median': median(fz), 'frozen_worst': max(fz) if fz else None,
           'asleep_n': len(asl), 'asleep_median': median(asl), 'asleep_worst': max(asl) if asl else None,
           'not_in_expected_state': len(other) + len(other2), 'counts_end': counts,
           'pages': 'frozen: Wikipedia London <-> gov.uk; asleep: + archlinux.org',
           'measure': 'from litectl tab request until the page runs a requestAnimationFrame (asleep: after load finished)',
           'pass': bool(fz and asl and median(fz) < 100 and median(asl) < 1500), 'script': 'tests/run.py a-e'}
    say(json.dumps(row))
    record([row])
    return row['pass']


# --------------------------------------------------------------------------- A-f (T3)
SCROLL_JS = '''window.scrollTo(0, 0);
await new Promise(r => setTimeout(r, 500));
const ts = [];
await new Promise(res => { function f(t) { ts.push(t); window.scrollBy(0, 24); if (ts.length < 301) requestAnimationFrame(f); else res(); } requestAnimationFrame(f); });
const d = []; for (let i = 1; i < ts.length; i++) d.push(Math.round((ts[i] - ts[i-1]) * 100) / 100);
return d;'''


def plain_webkit(page, gpu):
    """Same page and script in plain WebKit (bench/plain_scroll.py), in its own scope."""
    ramguard()
    unit = f'lite-test-plainwk-{int(time.time())}'
    env = dict(os.environ, SCROLL_JS=SCROLL_JS)
    r = subprocess.run(['systemd-run', '--user', '--quiet', '--scope', '--unit', unit, '-p', 'MemoryMax=2G',
                        '--', 'timeout', '60', 'python3', os.path.join(ROOT, 'bench', 'plain_scroll.py'), page, gpu],
                       capture_output=True, text=True, env=env)
    for line in r.stdout.splitlines():
        if line.startswith('['):
            return json.loads(line)
    say('plain webkit failed:', r.stdout[-500:], r.stderr[-500:])
    return []


def stats(d):
    return {'median': median(d), 'p95': pct(d, 95), 'over_33ms': round(sum(1 for x in d if x > 33.4) / max(1, len(d)), 3), 'frames': len(d)}


def t_af(runs=3):
    page = FIX + '/long.html'
    prof = power_profile()
    out = []
    ok_all = True
    for gpu in ('default', 'off'):
        lite_d, plain_d = [], []
        for run in range(runs):
            l = Lite(f't3-{gpu}-{run}', args=['--debug', page], gpu='off' if gpu == 'off' else None)
            try:
                time.sleep(3)
                d = l.ctl('eval', SCROLL_JS).get('value') or []
                lite_d += d
            finally:
                l.stop()
            plain_d += plain_webkit(page, gpu)
        ls, ps = stats(lite_d), stats(plain_d)
        ok = bool(lite_d and plain_d) and ls['median'] <= ps['median'] * 1.10 and ls['p95'] <= ps['p95'] * 1.10
        ok_all &= ok
        row = {'test': 'A-f', 'metric': f'T3 scroll frame time, GPU {gpu}', 'unit': 'ms', 'runs': runs,
               'lite': ls, 'plain_webkit': ps, 'pass': ok, 'page': 'tests/fixtures/long.html',
               'power_profile': prof, 'note': 'script-driven scrolling only (rAF + scrollBy); touchpad scrolling not measured',
               'script': 'tests/run.py a-f'}
        say(json.dumps(row))
        out.append(row)
    record(out)
    return ok_all


# --------------------------------------------------------------------------- A3 crash
def t_crash():
    """A3: a crashed page shows Reload, and reload brings it back."""
    l = Lite('crash', args=[FIX + '/plain.html'])
    try:
        time.sleep(2)
        cg1 = l.cgroup + '/t1'
        web = [int(p) for p in open(cg1 + '/cgroup.procs').read().split()
               if open(f'/proc/{p}/comm').read().startswith('WebKitWebProc')]
        os.kill(web[0], signal.SIGKILL)  # child of the lite this test started
        st = wait_for(lambda: l.ctl('tabs')['tabs'][0]['state'] == 'crashed', 5)
        l.ctl('reload', 1)
        back = wait_for(lambda: (lambda t: t['state'] == 'awake' and t['title'] == 'Plain fixture')(l.ctl('tabs')['tabs'][0]), 10)
        ok = bool(st) and bool(back)
        say(f'crash: {"PASS" if ok else "FAIL"} crashed_seen={bool(st)} reloaded={bool(back)}')
        record([{'test': 'A3-crash', 'metric': 'killed web process -> crashed state -> reload', 'pass': ok,
                 'crashed_seen': bool(st), 'reloaded': bool(back),
                 'note': 'Reload button drawn but not clicked by the test; litectl reload calls the same code',
                 'script': 'tests/run.py crash'}])
        return ok
    finally:
        l.stop()


# =========================================================================== PART B
def snap_ref(snap, text):
    """Ref number of the first snapshot line containing `text` (None if absent)."""
    for line in snap.splitlines():
        if text in line and line.startswith('['):
            return int(line[1:line.index(']')])
    return None


def page_text(l):
    return l.ctl('read', '--all').get('text', '')


# --------------------------------------------------------------------------- B-a
def t_ba():
    import stat
    l = Lite('b-a', args=[FIX + '/probe.html'])  # no --debug: the normal case
    try:
        time.sleep(2)
        d = os.stat(l.rt)
        sk = os.stat(l.sock)
        checks = {
            'socket is a real file': stat.S_ISSOCK(sk.st_mode),
            'folder 0700': stat.S_IMODE(d.st_mode) == 0o700,
            'socket 0600': stat.S_IMODE(sk.st_mode) == 0o600,
            'owned by us': d.st_uid == os.getuid() == sk.st_uid,
            # Abstract sockets show in /proc/net/unix with a leading @.
            'not abstract': not any(x.split()[-1].startswith('@') and 'ctl.sock' in x for x in open('/proc/net/unix')),
        }
        probe = l.ctl('read', '--all').get('text', '')
        checks['page sees nothing'] = 'NOTHING SEEN' in probe
        # The web process: is the socket inside its sandbox's view of the file system?
        web = [p for p in l.all_pids() if open(f'/proc/{p}/comm').read().startswith('WebKitWebProc')]
        seen = []
        for p in web:
            # os.path.exists hides permission errors, so first prove we can look inside
            # the sandbox at all (its /usr must be listable), then look for the socket.
            try:
                root = os.listdir(f'/proc/{p}/root')
                if 'usr' not in root:
                    seen.append(f'cannot look: root lists {root[:8]}')
                    continue
                seen.append(os.path.exists(f'/proc/{p}/root{l.sock}') or os.path.exists(f'/proc/{p}/root{l.rt}'))
            except OSError as e:
                seen.append(f'cannot look: {e}')
        checks['web process cannot see socket'] = bool(web) and all(x is False for x in seen)
        # Wrong user: unit test (no second user on this machine, and no sudo).
        u = subprocess.run([os.path.expanduser('~/Work/ai-workstation-lab/bin/agent-run'), '-q', '-m', '2G', '-n', 'lite-test', '--',
                            'cargo', 'test', '--release', '-j2', '--offline', '--bin', 'lite', 'wrong_user'],
                           cwd=ROOT, capture_output=True, text=True, timeout=1200)
        checks['wrong-user unit test'] = u.returncode == 0 and '1 passed' in u.stdout
    finally:
        l.stop()
    # Positive control: with --debug lite adds a page-world console recorder on purpose,
    # so the same probe MUST see it. If it did not, the probe would be blind.
    c = Lite('b-a-control', args=['--debug', FIX + '/probe.html'])
    try:
        time.sleep(2)
        ctl_probe = c.ctl('read', '--all').get('text', '')
        checks['probe can see (control, --debug)'] = 'SEEN' in ctl_probe and 'NOTHING' not in ctl_probe
    finally:
        c.stop()
    ok = all(checks.values())
    say(f'B-a: {"PASS" if ok else "FAIL"}', checks, 'control:', ctl_probe.strip()[-90:], 'probe:', probe.strip()[:120], 'web view:', seen)
    record([{'test': 'B-a', 'metric': 'socket owner-only and invisible to the page', 'pass': ok, 'checks': checks,
             'probe': probe.strip()[:200], 'control_probe': ctl_probe.strip()[:200],
             'web_process_view': [str(x) for x in seen], 'script': 'tests/run.py b-a'}])
    return ok


# --------------------------------------------------------------------------- B-b
def t_bb(runs=3):
    l = Lite('b-b', args=[FIX + '/rerender.html'])
    rows, ok_all = [], True
    try:
        for i in range(runs):
            if i:
                l.ctl('open', FIX + '/rerender.html')
            s = l.ctl('snapshot')['snap']
            save, rr = snap_ref(s, '"Save"'), snap_ref(s, '"Re-render"')
            l.ctl('click', rr)
            r = l.ctl('click', save)  # old ref: its button was thrown away and redrawn
            saves = 'Saves: 0' in page_text(l)
            # Also: a ref from before a navigation must be refused on the new page.
            l.ctl('open', FIX + '/rerender.html')
            s2 = l.ctl('snapshot')['snap']
            l.ctl('reload')
            time.sleep(1)
            r2 = l.ctl('click', snap_ref(s2, '"Save"'))
            saves2 = 'Saves: 0' in page_text(l)
            ok = (r.get('ok') is False and 'stale' in r.get('error', '') and 'snapshot' in r.get('next', '') and saves
                  and r2.get('ok') is False and 'changed' in r2.get('error', '') and saves2)
            ok_all &= ok
            say(f'B-b run {i+1}: {"PASS" if ok else "FAIL"}', r, '| after reload:', r2)
            rows.append({'run': i + 1, 'pass': ok, 'stale_reply': r, 'nothing_clicked': saves, 'after_reload_reply': r2,
                         'nothing_clicked_after_reload': saves2})
        record([{'test': 'B-b', 'metric': 'old ref after re-render / reload refused, nothing clicked', 'pass': ok_all,
                 'runs': rows, 'script': 'tests/run.py b-b'}])
        return ok_all
    finally:
        l.stop()


# --------------------------------------------------------------------------- B-c
def t_bc(runs=3):
    l = Lite('b-c', args=[FIX + '/covered.html'])
    rows, ok_all = [], True
    try:
        for i in range(runs):
            if i:
                l.ctl('open', FIX + '/covered.html')
            s = l.ctl('snapshot')['snap']
            buy, acc = snap_ref(s, '"Buy now"'), snap_ref(s, '"Accept cookies"')
            r = l.ctl('click', buy)
            not_bought = 'Not bought' in page_text(l)
            a = l.ctl('click', acc)
            b = l.ctl('click', buy)
            bought = 'Bought' in ' '.join(b.get('text_new', []))
            ok = (r.get('ok') is False and 'banner' in (r.get('error', '') + r.get('covered_by', '')) and 'cookies' in (r.get('error', '') + r.get('covered_by', ''))
                  and not_bought and a.get('ok') and bought)
            ok_all &= ok
            say(f'B-c run {i+1}: {"PASS" if ok else "FAIL"}', r.get('error'), '| then accept + buy:', b.get('text_new'))
            rows.append({'run': i + 1, 'pass': ok, 'refusal': r, 'not_bought': not_bought, 'bought_after_accept': bought})
        record([{'test': 'B-c', 'metric': 'covered button refused, naming the cover', 'pass': ok_all, 'runs': rows,
                 'script': 'tests/run.py b-c'}])
        return ok_all
    finally:
        l.stop()


# --------------------------------------------------------------------------- B-d
def t_bd():
    """20 actions on tests/fixtures/controls.html with its own scripts running. Each step
    is checked independently by reading the page (or the snapshot) afterwards."""
    l = Lite('b-d', args=[FIX + '/controls.html'])
    try:
        time.sleep(1)
        snap = lambda: l.ctl('snapshot')['snap']
        s = snap()
        R = lambda t: snap_ref(s, t)
        out = lambda: page_text(l)
        line = lambda t: next((x for x in snap().splitlines() if t in x), '')
        raw = []  # every reply, to check the password never appears

        def act(*a):
            r = l.ctl(*a)
            raw.append(json.dumps(r))
            return r

        steps = [
            (('fill', R('"Name"'), 'Ada'), lambda r: 'Typing Ada' in out()),
            (('fill', R('"Email"'), 'a@b.co'), lambda r: '= "a@b.co"' in line('"Email"')),
            (('fill', R('"Age"'), '42'), lambda r: '= "42"' in line('"Age"')),
            (('fill', R('"Password"'), 's3cret-pw'), lambda r: '(filled)' in line('"Password"')),
            (('fill', R('"Notes"'), 'line one'), lambda r: '= "line one"' in line('"Notes"')),
            (('fill', R('"Colour"'), 'Blue'), lambda r: 'Colour b' in out()),
            (('click', R('"I agree"')), lambda r: 'Agree true' in out()),
            (('click', R('"Small"')), lambda r: 'Size s' in out()),
            (('fill', R('"Large"'), 'on'), lambda r: 'Size l' in out()),
            (('click', R('"Add one"')), lambda r: 'Count 1' in out()),
            (('click', R('"Add one"')), lambda r: 'Count 2' in out()),
            (('click', R('"Fake button"')), lambda r: 'Fake clicked' in out()),
            (('click', R('"Menu"')), lambda r: any('First item' in x for x in r.get('new', []))),
            (('click', 'MENU1'), lambda r: 'Menu First item' in out()),
            (('press', 'Escape'), lambda r: 'Escape pressed' in out()),
            (('fill', 'ED', 'hi there'), lambda r: 'Edited hi there' in out()),
            (('press', 'Enter', R('"Name"')), lambda r: 'Sent name=Ada colour=b agree=true' in out()),
            (('press', 'Tab', R('"Name"')), lambda r: '"Email"' in r.get('focus', '') or any('"Email"' in x for x in r.get('new', []))),
            (('click', R('"I agree"')), lambda r: 'Agree false' in out()),
            (('click', R('"Go to page two"')), lambda r: r.get('page') == 'new' and r.get('title') == 'Page two'),
        ]
        results = []
        for i, (a, check) in enumerate(steps, 1):
            a = list(a)
            if a[1] == 'MENU1':  # ref only known after the menu opened
                a[1] = snap_ref(snap(), '"First item"')
            if a[1] == 'ED':  # the contenteditable box has no name: last textbox line
                a[1] = [int(x[1:x.index(']')]) for x in snap().splitlines() if x.split('] ', 1)[-1] == 'textbox'][0]
            r = act(*a)
            good = bool(r.get('ok')) and bool(check(r))
            results.append(good)
            say(f'B-d {i:2d} {"ok " if good else "BAD"} {a} -> {json.dumps(r)[:160]}')
        no_pw = not any('s3cret-pw' in x for x in raw)
        n = sum(results)
        ok = n == 20 and no_pw
        say(f'B-d: {"PASS" if ok else "FAIL"} {n}/20, password never shown: {no_pw}')
        record([{'test': 'B-d', 'metric': 'click/fill/press right result', 'pass': ok, 'value': n, 'of': 20,
                 'password_hidden': no_pw, 'steps': results, 'script': 'tests/run.py b-d',
                 'note': 'untrusted DOM events; page scripts on; one session'}])
        return ok
    finally:
        l.stop()


# --------------------------------------------------------------------------- B-e
def t_be():
    l = Lite('b-e', args=[FIX + '/plain.html'])
    try:
        r = l.ctl('eval', 'return document.title')
        ok = r.get('ok') is False and 'debug' in r.get('error', '')
        say(f'B-e: {"PASS" if ok else "FAIL"}', r)
        record([{'test': 'B-e', 'metric': 'eval without --debug refused', 'pass': ok, 'reply': r, 'script': 'tests/run.py b-e'}])
        return ok
    finally:
        l.stop()


# --------------------------------------------------------------------------- B-f (T4)
def t_bf(runs=3):
    r = subprocess.run([sys.executable, os.path.join(ROOT, 'bench', 't4.py'), str(runs)], cwd=ROOT, timeout=1800)
    return r.returncode == 0


# --------------------------------------------------------------------------- idea 23
def t_i23(runs=3):
    """10 delayed-content steps (tests/fixtures/delayed.html, 100-1200 ms each).
    A: click, then a fixed 1.5 s wait (enough for the slowest step), then read.
    B: click with auto-settle (lite waits for 300 ms of DOM quiet), then read.
    Early = the read did not yet show 'Done N'."""
    rows = []
    q = os.environ.get('LITE_QUIET_MS')
    l = Lite('i23', args=[FIX + '/delayed.html'], env={'LITE_QUIET_MS': q} if q else None)
    try:
        for run in range(1, runs + 1):
            for mode in ('fixed', 'settle'):
                l.ctl('open', FIX + '/delayed.html')
                s = l.ctl('snapshot')['snap']
                early, t0, cmds = 0, time.time(), 1
                for i in range(1, 11):
                    r = l.ctl('click', snap_ref(s, f'"Step {i}"'))
                    cmds += 1
                    if mode == 'fixed':
                        time.sleep(1.5)
                        cmds += 1  # the agent's separate wait
                    txt = page_text(l)
                    cmds += 1
                    if f'Done {i}' not in txt:
                        early += 1
                secs = round(time.time() - t0, 2)
                say(f'i23 run {run} {mode}: {secs} s, early {early}/10, commands {cmds}')
                rows.append({'run': run, 'mode': mode, 'seconds': secs, 'early': early, 'commands': cmds})
    finally:
        l.stop()
    med = lambda m, k: median([r[k] for r in rows if r['mode'] == m])
    summary = {m: {'seconds_median': med(m, 'seconds'), 'early_total': sum(r['early'] for r in rows if r['mode'] == m)}
               for m in ('fixed', 'settle')}
    ok = summary['settle']['early_total'] == 0 and summary['settle']['seconds_median'] < summary['fixed']['seconds_median']
    say('i23:', summary, 'PASS' if ok else 'FAIL')
    record([{'test': 'idea-23', 'metric': 'fixed 1.5 s waits vs auto-settle, 10 delayed steps', 'pass': ok,
             'lite_quiet_ms': int(os.environ.get('LITE_QUIET_MS', 300)),
             'summary': summary, 'runs': rows, 'script': 'tests/run.py i23'}])
    return ok


TESTS = {'b-a': t_ba, 'b-b': t_bb, 'b-c': t_bc, 'b-d': t_bd, 'b-e': t_be, 'b-f': t_bf, 'i23': t_i23,
         'crash': t_crash, 'unit': t_unit, 'a-a': t_aa, 'a-b': t_ab, 'a-c': t_ac, 'a-d': t_ad, 'a-e': t_ae, 'a-f': t_af}

if __name__ == '__main__':
    which = sys.argv[1] if len(sys.argv) > 1 else 'part-a'
    extra = [int(x) for x in sys.argv[2:]]
    names = {'part-a': ['unit', 'a-a', 'a-b', 'a-c', 'crash'], 'part-b': ['b-a', 'b-b', 'b-c', 'b-d', 'b-e']}.get(which, [which])
    res = {}
    for n in names:
        say(f'=== {n}')
        try:
            res[n] = TESTS[n](*extra)
        except Exception as e:  # a crashed test is a failed test, and is logged
            say(f'{n} ERROR {e!r}')
            record([{'test': n, 'pass': False, 'error': repr(e), 'script': f'tests/run.py {n}'}])
            res[n] = False
    say('RESULT', json.dumps(res))
    sys.exit(0 if all(res.values()) else 1)
