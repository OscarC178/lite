#!/usr/bin/env python3
"""Work item 9: the home page's browser checks, run in lite itself.

  python3 tests/r2home.py DATA.json SAMPLE.json

DATA.json is the object from bench/scorecard.py (kept outside the app folder); SAMPLE.json
is a sample object with hostile text. lite runs with --debug (for eval) and a high freeze
limit so the home tab stays awake while hidden (its own idle behaviour is measured).
Results: one JSON line to $R2_OUT (default bench/r2-results.jsonl).
"""
import json, os, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lite import Lite, ROOT, power_profile, tab_cpu_usec  # noqa: E402
from r2 import Server, ctl_text  # noqa: E402

OUT = os.environ.get('R2_OUT', os.path.join(ROOT, 'bench', 'r2-results.jsonl'))


def ev(l, js):
    r = l.ctl('eval', js)
    return r.get('value') if r.get('ok') else {'error': r.get('error')}


def tab_pss_mb(l, tab_id):
    total = 0
    try:
        pids = open(f'{l.cgroup}/t{tab_id}/cgroup.procs').read().split()
    except OSError:
        return 999
    for p in pids:
        try:
            for line in open(f'/proc/{p}/smaps_rollup'):
                if line.startswith('Pss:'):
                    total += int(line.split()[1])
        except OSError:
            pass
    return round(total / 1024, 1) if pids else 999


def main(data_path, sample_path):
    data = json.load(open(data_path))
    # rows with a figure; rows with no median are shown as "not measured yet"
    want_rows = sum(1 for r in data['rows'] if r['browser'] in ('lite', 'chromium', 'webkit')
                    and isinstance(r.get('median'), (int, float)))
    srv = Server()
    checks, info = {}, {}
    profile = os.path.join(ROOT, 'run', f'profile-r2home-{int(time.time())}')
    env = {'LITE_HOME_DATA': data_path, 'LITE_FREEZE_MB': '5000', 'LITE_GRACE_MS': '600000'}
    l = Lite('r2home', args=['--debug'], env=env, profile=profile)
    try:
        time.sleep(2)
        home = ev(l, 'return location.href')
        info['home_url'] = home
        checks['1 new tab opens the home page'] = home.startswith('file://') and home.endswith('/home.html')
        con = l.ctl('console')
        info['console'] = con
        # lite's own "(navigated to ...)" notes are not page errors
        checks['1 no console errors'] = not [x for x in (con.get('lines') or []) if not x.startswith('(navigated')]
        # 2: data reached the page through the user script, despite the page's CSP
        n_vals = ev(l, 'return document.querySelectorAll("#tables td .val").length')
        n_na = ev(l, 'return document.querySelectorAll("#tables td .na").length')
        info['figures_shown'] = n_vals
        info['not_measured_cells'] = n_na
        info['rows_in_data'] = want_rows
        checks['2 every figure traces to a row (shown = rows)'] = n_vals == want_rows
        checks['2 gaps say "not measured yet"'] = isinstance(n_na, int) and n_na > 0
        # 11: no network: nothing but the page itself
        net = l.ctl('net')
        info['net'] = {k: net.get(k) for k in ('rows', 'main', 'status') if k in net}
        res = net.get('rows') or net.get('resources') or []
        checks['11 no network requests'] = len(res) <= 1 and not any(str(x).startswith('http') for x in res)
        # 12: #round=N survives reload
        ev(l, 'location.hash = "#round=1"; return 1')
        l.ctl('reload')
        time.sleep(1.5)
        checks['12 round in the address survives reload'] = ev(l, 'return document.getElementById("round").value') == '1'
        # 8: sample data with hostile text
        sample = open(sample_path).read()
        ev(l, 'window.__alerted = 0; window.alert = () => { window.__alerted++; }; return 1')
        ev(l, f'liteHome.load({json.dumps(sample)}); return 1')
        time.sleep(0.5)
        b = ev(l, 'const b = document.getElementById("banner"); return [!b.hidden, b.textContent, '
                  'document.querySelectorAll("#tables b, #tables img, main img").length, window.__alerted]')
        info['sample'] = b
        checks['8 sample banner shows'] = isinstance(b, list) and b[0] is True
        checks['8 hostile text stays text (no elements, no alert)'] = isinstance(b, list) and b[2] == 0 and b[3] == 0
        l.ctl('reload')
        time.sleep(1.5)
        # 6: no sideways scroll at the current width
        w = ev(l, 'return [document.documentElement.scrollWidth, innerWidth, [...document.querySelectorAll("body *")]'
                  '.filter(e => e.getBoundingClientRect().right > innerWidth).slice(0, 6).map(e => e.tagName + "." + e.className + " " + e.getBoundingClientRect().right.toFixed(2) + " sw" + e.scrollWidth + " cw" + e.clientWidth), document.documentElement.clientWidth]')
        info['width'] = w
        # compare with clientWidth: innerWidth is rounded down under fractional scaling
        checks['6 no sideways scroll at this window width'] = isinstance(w, list) and w[0] <= w[3]
        # 10: memory: a home tab against a blank tab (both after the first tab)
        l.ctl('open', 'about:blank')
        t_blank = l.ctl('tabs')['tabs'][-1]['id']
        time.sleep(2)  # two opens back to back can mis-place a web process (seen in r1 too)
        l.ctl('open', home)
        t_home = l.ctl('tabs')['tabs'][-1]['id']
        time.sleep(6)
        # Pss of each tab's own processes (cgroup figures depend on which tab first
        # touched the shared libraries)
        mem = {t: tab_pss_mb(l, t) for t in (t_blank, t_home)}
        info['mem_tab_pss_mb'] = {'blank': mem[t_blank], 'home': mem[t_home]}
        checks['10 home tab under 15 MB over a blank tab'] = mem[t_home] - mem[t_blank] < 15
        # 9: no work when hidden: the home tab behind another, CPU over 10 s
        l.ctl('open', 'about:blank')
        time.sleep(2)
        cg = f'{l.cgroup}/t{t_home}'
        c0 = tab_cpu_usec(cg)
        time.sleep(10)
        used_ms = (tab_cpu_usec(cg) - c0) / 1000
        info['hidden_home_cpu_ms_10s'] = used_ms
        st = next(t['state'] for t in l.ctl('tabs')['tabs'] if t['id'] == t_home)
        info['hidden_home_state'] = st
        checks['9 hidden home tab: under 50 ms CPU in 10 s, still awake'] = used_ms < 50 and st == 'awake'
        # back to tab 1 for the address box. (Opening a file: page in a new tab after
        # another tab went from file: to http crashes the new tab when the old one
        # sleeps; seen in round 1 too, so the tabs above are opened first.)
        l.ctl('tab', 1)
        time.sleep(1.5)
        # 4: address box: javascript: refused with a message, an http address navigates
        snap = l.ctl('snapshot')['snap']
        box = next(int(x[1:x.index(']')]) for x in snap.splitlines() if x.startswith('[') and ('textbox' in x or 'searchbox' in x))
        l.ctl('fill', box, 'javascript:alert(1)')
        l.ctl('press', 'Enter', box)
        time.sleep(0.5)
        err = ev(l, 'return [document.getElementById("go-error").textContent, location.protocol, window.__alerted || 0]')
        info['js_refused'] = err
        checks['4 javascript: refused with a message'] = isinstance(err, list) and bool(err[0]) and err[1] == 'file:'
        l.ctl('fill', box, srv.h + '/next')
        rc, text = ctl_text(l, 'press', 'Enter', box, '--wait', 'Next page')
        info['nav'] = text[-200:]
        uri = l.ctl('tabs')['tabs'][0]['uri']
        checks['4 address box navigates'] = uri.startswith(srv.h)
    finally:
        l.stop()
    l = Lite('r2home2', args=['--debug'], env=env, profile=profile)
    try:
        time.sleep(2)
        sites_after = ev(l, 'return document.querySelectorAll("#sites .site").length')
        info['sites_after_restart'] = sites_after
        # the only site was added by the address box in the first session
        checks['3 top sites kept across a restart'] = isinstance(sites_after, int) and sites_after >= 1
    finally:
        l.stop()
        srv.stop()
    ok = all(checks.values())
    row = {'test': 'r2-9-home', 'pass': ok, 'checks': checks, 'info': info, 'time': time.strftime('%F %T'),
           'power_profile': power_profile(), 'not_checked': ['5 light/dark/contrast/reduced motion (system settings)',
                                                            '6 widths 800 and 1000 px', '7 keyboard walk-through']}
    with open(OUT, 'a') as f:
        f.write(json.dumps(row) + '\n')
    print('RESULT', json.dumps(row), flush=True)
    return ok


if __name__ == '__main__':
    sys.exit(0 if main(sys.argv[1], sys.argv[2]) else 1)
