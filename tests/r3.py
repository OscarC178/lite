#!/usr/bin/env python3
"""Round-3 tests. Each is meant to FAIL on the round-2 build and PASS on round 3.

  python3 tests/r3.py memfig     memory figure includes unmapped shared memory by default
  python3 tests/r3.py home       a new tab starts blank (home page off by default)
  python3 tests/r3.py ctrl       litectl removes terminal control codes from page text
  python3 tests/r3.py split      wait matches text split by inline tags; hidden text never
  python3 tests/r3.py marks      pages that send a form or type by themselves still sleep;
                                 a form sent after a click still keeps its tab
  python3 tests/r3.py light      Light / No scripts per site: blocking, own hosts, other
                                 tabs, restart, cross-site move, waking, edited-form warning
  python3 tests/r3.py dialog     the window's switch: Cancel keeps the text, Reload switches
  python3 tests/r3.py all

Which build: LITE_BIN= and LITECTL= (default: this app's target/release). Results: one
JSON line per test to $R3_OUT (default bench/r3-results.jsonl) with the binary's sha256.
"""
import json, os, socket, subprocess, sys, tempfile, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lite import Lite, FIX, ROOT, RUN  # noqa: E402
from r2 import Server, ref, tab, hide, wait_for, sha, ctl_text  # noqa: E402
import r2  # noqa: E402

BIN = os.environ.get('LITE_BIN', os.path.join(ROOT, 'target/release/lite'))
LITECTL = os.environ.get('LITECTL', os.path.join(ROOT, 'target/release/litectl'))
OUT = os.environ.get('R3_OUT', os.path.join(ROOT, 'bench', 'r3-results.jsonl'))
r2.LITECTL = LITECTL


def say(*a):
    print(*a, flush=True)


def save(row):
    row.update({'bin': BIN, 'bin_sha': sha(BIN), 'time': time.strftime('%F %T')})
    with open(OUT, 'a') as f:
        f.write(json.dumps(row) + '\n')
    say('RESULT', json.dumps(row)[:900])
    return row['pass']


def start(name, args, env=None, profile=None):
    e = dict(env or {})
    e['LITE_BIN'] = BIN
    os.environ['LITE_BIN'] = BIN
    return Lite(name, args=args, env=e, profile=profile)


# --------------------------------------------------------------------------- memfig
def t_memfig():
    l = start('r3-memfig', [FIX + '/plain.html'])
    try:
        time.sleep(4)
        m = l.ctl('mem')
    finally:
        l.stop()
    pss = (m.get('pss') or {}).get('mb') or 0
    un = m.get('unmapped_shmem_mb') or 0
    checks = {'figure names unmapped shared memory': 'unmapped' in (m.get('figure') or ''),
              'mb = pss + unmapped (within 2 MB)': abs((m.get('mb') or 0) - (pss + un)) <= 2,
              'container total given': m.get('container_mb') is not None}
    return save({'test': 'r3-1-memory-figure', 'pass': all(checks.values()), 'checks': checks,
                 'mb': m.get('mb'), 'pss': pss, 'unmapped': un, 'container_mb': m.get('container_mb')})


# --------------------------------------------------------------------------- home
def t_home():
    l = start('r3-home', [])
    try:
        time.sleep(2)
        t = l.ctl('tabs')['tabs']
    finally:
        l.stop()
    uri = t[0]['uri'] if t else None
    return save({'test': 'r3-3-new-tab-blank', 'pass': uri == 'about:blank', 'uri': (uri or '')[:60]})


# --------------------------------------------------------------------------- ctrl
BAD = 'A\x1b]52;c;ZXZpbA==\x07B\x1b[2KC\u0085D\u009b31mE\rF'


def t_ctrl():
    """A stand-in lite socket answers with control codes in page fields; the real
    litectl must print none of them (new lines only)."""
    d = tempfile.mkdtemp(prefix='r3ctrl-', dir=os.environ.get('TMPDIR'))
    path = os.path.join(d, 'ctl.sock')
    srv = socket.socket(socket.AF_UNIX)
    srv.bind(path)
    srv.listen(4)
    reply = {'ok': True, 'title': BAD, 'url': 'https://x/' + BAD, 'text': 'line1\n' + BAD, 'new': [BAD], 'log': [BAD]}

    def serve():
        for _ in range(3):
            try:
                c, _ = srv.accept()
            except OSError:
                return
            c.recv(65536)
            c.sendall((json.dumps(reply) + '\n').encode())
            c.close()
    th = threading.Thread(target=serve, daemon=True)
    th.start()
    outs = {}
    for cmd in ('read', 'tabs', 'log'):
        r = subprocess.run([LITECTL, cmd], capture_output=True, text=True, timeout=10, env=dict(os.environ, LITE_RUNTIME_DIR=d))
        outs[cmd] = r.stdout
    srv.close()
    bad = {k: sorted({hex(ord(c)) for c in v if (ord(c) < 32 and c != '\n') or 0x7f <= ord(c) <= 0x9f}) for k, v in outs.items()}
    ok = not any(bad.values()) and 'line1\n' in outs['read']
    return save({'test': 'r3-4-control-codes', 'pass': ok, 'codes_left': bad})


# --------------------------------------------------------------------------- split
def t_split():
    l = start('r3-split', [FIX + '/split.html'])
    res = {}
    try:
        time.sleep(1.5)
        for want in ('Order placed', 'Secret goal', 'Tiny goal'):
            ctl_text(l, 'reload')
            time.sleep(1.2)
            s = l.ctl('snapshot')['snap']
            rc, txt = ctl_text(l, 'click', ref(s, 'Place order'), '--wait', want, '--timeout', '2')
            res[want] = {'rc': rc, 'out': txt[-300:]}
    finally:
        l.stop()
    ok_split = res['Order placed']['rc'] == 0
    hidden_no = all(res[w]['rc'] == 1 for w in ('Secret goal', 'Tiny goal'))
    hidden_not_shown = all('Secret goal' not in res[w]['out'] and 'Tiny goal' not in res[w]['out'] for w in ('Secret goal', 'Tiny goal'))
    seen_split = 'Order placed' in res['Secret goal']['out']
    checks = {'split text matches': ok_split, 'off-screen and zero-size text do not match': hidden_no,
              'and are not shown in seen_on_page': hidden_not_shown, 'seen_on_page shows joined text': seen_split}
    return save({'test': 'r3-5-split-text-wait', 'pass': all(checks.values()), 'checks': checks, 'detail': res})


# --------------------------------------------------------------------------- marks
def t_marks():
    srv = Server()
    env = {'LITE_GRACE_MS': '200', 'LITE_FREEZE_MB': '1'}
    l = start('r3-marks', [srv.h + '/autopost'], env=env)
    checks, detail = {}, {}
    try:
        time.sleep(2.5)
        t_type = l.ctl('open', srv.h + '/autotype')['tab']
        time.sleep(2)
        t_click = l.ctl('open', srv.h + '/clickpost')['tab']
        time.sleep(1.2)
        s = l.ctl('snapshot')['snap']
        l.ctl('click', ref(s, 'Send later'))
        time.sleep(1.5)
        hide(l, srv.h + '/next')
        time.sleep(1.5)
        l.ctl('budget')
        time.sleep(0.5)
        tabs = {t['id']: t for t in l.ctl('tabs')['tabs']}
        detail['tabs'] = {k: {x: v.get(x) for x in ('state', 'keep', 'marks_ignored', 'touched', 'title')} for k, v in tabs.items()}
        checks['self-posting page sleeps'] = tabs[1]['state'] == 'asleep'
        checks['self-typing page sleeps'] = tabs[t_type]['state'] == 'asleep'
        checks['form sent after a click keeps its tab'] = tabs[t_click]['state'] != 'asleep' and 'form-answer' in tabs[t_click]['keep']
        bots = srv.count()['bot']
        # Waking the self-posting tab: loads again (by GET), no refusal note, form not re-sent.
        l.ctl('tab', 1)
        time.sleep(2)
        t1 = tab(l, 1)
        con = l.ctl('console').get('lines') or []
        detail['wake'] = {'state': t1['state'], 'title': t1['title'], 'bot_before': bots, 'bot_after': srv.count()['bot'],
                          'console': con[-4:]}
        checks['self-posting tab wakes with a page'] = t1['state'] == 'awake' and bool(t1['title'])
        checks['no refusal note on waking'] = not any('did not send a form again' in x for x in con)
        log = l.ctl('log')['log']
        detail['log'] = [x for x in log if 'mark' in x or 'touched' in x or 'GET' in x][-10:]
    finally:
        l.stop()
        srv.stop()
    return save({'test': 'r3-2-false-keep-marks', 'pass': all(checks.values()), 'checks': checks, 'detail': detail})


# --------------------------------------------------------------------------- light
class Servers:
    """Page server (127.0.0.1, also reached as localhost) and an 'own host' server on 127.0.0.2."""

    def __init__(self):
        self.a = Server()
        import random
        self.port_b = random.randint(40000, 50000)
        self.b = subprocess.Popen([sys.executable, '-I', os.path.join(ROOT, 'tests', 'srv.py'), str(self.port_b), str(self.port_b), '127.0.0.2'],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(0.8)
        self.out = f'http://127.0.0.1:{self.a.port}'
        self.own = f'http://127.0.0.2:{self.port_b}'
        self.page = f'http://localhost:{self.a.port}/light?out={self.out}&own={self.own}'
        self.page_b = f'{self.out}/light?out={self.out}&own={self.own}'  # same page on another site

    def stop(self):
        self.a.stop()
        self.b.kill()
        self.b.wait()


def ran(l):
    t = l.ctl('read', '--all').get('text', '')
    line = next((x for x in t.splitlines() if x.startswith('scripts:')), '')
    return sorted(w for w in ('inline', 'out', 'own', 'self') if f'ran {w}' in line)


def t_light():
    sv = Servers()
    prof = os.path.join(RUN, f'profile-r3-light-{int(time.time())}')
    env = {'LITE_OWN_HOSTS': 'localhost=127.0.0.2', 'LITE_GRACE_MS': '300', 'LITE_FREEZE_MB': '1'}
    checks, d = {}, {}
    try:
        l = start('r3-light', [sv.page], env=env, profile=prof)
        try:
            time.sleep(2)
            d['full'] = ran(l)
            checks['new site starts on Full, all scripts run'] = d['full'] == ['inline', 'out', 'own', 'self'] and \
                l.ctl('mode').get('mode') == 'full'
            r = l.ctl('mode', 'light')
            time.sleep(2)
            d['light'] = ran(l)
            checks['Light: outside script blocked, own host and own scripts run'] = r.get('ok') and d['light'] == ['inline', 'own', 'self']
            # Another site in another tab is not affected.
            l.ctl('open', sv.page_b)
            time.sleep(2)
            d['other_tab'] = ran(l)
            checks['other tab (other site) unaffected'] = d['other_tab'] == ['inline', 'out', 'own', 'self']
            # Cross-site move from that Full site into the Light site, by a link.
            l.ctl('open', f'{sv.out}/go?to=' + sv.page.replace('&', '%26'))
            time.sleep(1.2)
            s = l.ctl('snapshot')['snap']
            l.ctl('click', ref(s, 'Go to the light page'))
            time.sleep(2.5)
            d['cross_site'] = ran(l)
            d['cross_site_log'] = [x for x in l.ctl('log')['log'] if 'mode was' in x]
            checks['cross-site move arrives in Light'] = d['cross_site'] == ['inline', 'own', 'self']
            # No scripts.
            r = l.ctl('mode', 'noscripts')
            time.sleep(2)
            d['noscripts'] = ran(l)
            checks['No scripts: no page script runs'] = d['noscripts'] == []
            l.ctl('mode', 'light')
            time.sleep(2)
            # Edited form: litectl refuses without --confirm, text kept.
            s = l.ctl('snapshot')['snap']
            l.ctl('fill', ref(s, 'Draft'), 'keep me')
            r = l.ctl('mode', 'full')
            val = l.ctl('read', '--all').get('text', '')
            d['refuse'] = {'ok': r.get('ok'), 'error': r.get('error'), 'next': r.get('next')}
            snap = l.ctl('snapshot')['snap']
            checks['edited form: refused without --confirm'] = r.get('ok') is False and '--confirm' in (r.get('next') or '')
            checks['edited form: text kept, mode unchanged'] = 'keep me' in snap and l.ctl('mode').get('mode') == 'light'
            r = l.ctl('mode', 'full', '--confirm')
            time.sleep(2)
            d['confirm'] = ran(l)
            checks['--confirm switches and reloads'] = r.get('ok') and d['confirm'] == ['inline', 'out', 'own', 'self']
            l.ctl('mode', 'light')
            time.sleep(2)
            # Waking: put the Light tab to sleep, then wake it.
            cur = next(t['id'] for t in l.ctl('tabs')['tabs'] if t['vis'])
            hide(l, sv.out + '/next')

            def hidden_state():
                l.ctl('budget')
                return tab(l, cur)['state'] in ('asleep', 'frozen')
            wait_for(hidden_state, 8, 0.5)  # placement of the new tab can take up to 3 s
            st = tab(l, cur)['state']
            l.ctl('tab', cur)
            time.sleep(2)
            d['wake'] = {'state_hidden': st, 'ran': ran(l)}
            checks['after waking still Light'] = st in ('asleep', 'frozen') and d['wake']['ran'] == ['inline', 'own', 'self']
        finally:
            l.stop()
        # Restart with the same profile: the site is still Light.
        l = start('r3-light2', [sv.page], env=env, profile=prof)
        try:
            time.sleep(2.5)
            d['restart'] = ran(l)
            checks['mode survives restart'] = d['restart'] == ['inline', 'own', 'self'] and l.ctl('mode').get('mode') == 'light'
            mf = os.path.join(prof, 'site-modes.json')
            checks['saved file is owner-only'] = os.path.exists(mf) and (os.stat(mf).st_mode & 0o777) == 0o600
        finally:
            l.stop()
    finally:
        sv.stop()
    return save({'test': 'r3-A-light-mode-local', 'pass': all(checks.values()), 'checks': checks, 'detail': d})


def t_dialog():
    sv = Servers()
    res = {}
    try:
        for answer in ('cancel', 'reload'):
            prof = os.path.join(RUN, f'profile-r3-dialog-{answer}-{int(time.time())}')
            l = start(f'r3-dialog-{answer}', [sv.page], env={'LITE_TEST_ANSWER': answer, 'LITE_OWN_HOSTS': 'localhost=127.0.0.2'}, profile=prof)
            try:
                time.sleep(2)
                s = l.ctl('snapshot')['snap']
                l.ctl('fill', ref(s, 'Draft'), 'keep me')
                l.ctl('ui-mode', 'light')
                time.sleep(2.5)
                snap = l.ctl('snapshot')['snap']
                res[answer] = {'mode': l.ctl('mode').get('mode'), 'text_kept': 'keep me' in snap, 'ran': ran(l)}
            finally:
                l.stop()
    finally:
        sv.stop()
    checks = {'Cancel: text kept, still Full': res['cancel']['text_kept'] and res['cancel']['mode'] == 'full',
              'Reload: now Light, page reloaded': res['reload']['mode'] == 'light' and res['reload']['ran'] == ['inline', 'own', 'self']}
    return save({'test': 'r3-A-switch-dialog', 'pass': all(checks.values()), 'checks': checks, 'detail': res})


def t_reuse(reps=3):
    """A tab that moved to another site leaves its old process in its cgroup; WebKit may
    give that process to a new tab of the old site. Putting the first tab to sleep must
    not crash the second."""
    sv = Servers()
    rows = []
    try:
        for i in range(reps):
            l = start(f'r3-reuse-{i}', [f'{sv.out}/go?to=' + sv.page.replace('&', '%26')], env={'LITE_GRACE_MS': '300', 'LITE_FREEZE_MB': '1'})
            try:
                time.sleep(1.5)
                s = l.ctl('snapshot')['snap']
                l.ctl('click', ref(s, 'Go to the light page'))
                time.sleep(2)
                b = l.ctl('open', sv.out + '/next')['tab']
                time.sleep(4)
                c = hide(l, sv.out + '/done')
                end = time.time() + 8
                while time.time() < end:
                    l.ctl('budget')
                    time.sleep(0.5)
                tabs = {t['id']: t['state'] for t in l.ctl('tabs')['tabs']}
                log = [x for x in l.ctl('log')['log'] if 'ended' in x or 'placed' in x]
                rows.append({'states': tabs, 'log': log[-6:], 'crashed': 'crashed' in tabs.values() or any('Crashed' in x for x in log)})
            finally:
                l.stop()
    finally:
        sv.stop()
    ok = not any(r['crashed'] for r in rows)
    return save({'test': 'r3-reused-process-crash', 'pass': ok, 'crashed_runs': sum(r['crashed'] for r in rows), 'runs': rows})


TESTS = {'memfig': t_memfig, 'home': t_home, 'ctrl': t_ctrl, 'split': t_split, 'marks': t_marks, 'light': t_light,
         'dialog': t_dialog, 'reuse': t_reuse}

if __name__ == '__main__':
    which = sys.argv[1] if len(sys.argv) > 1 else 'all'
    names = list(TESTS) if which == 'all' else [which]
    results = {}
    for n in names:
        try:
            results[n] = TESTS[n]()
        except Exception as e:  # a crash in a test is a failure, recorded
            results[n] = save({'test': f'r3-{n}', 'pass': False, 'error': repr(e)[:300]})
    say('SUMMARY', json.dumps(results))
    sys.exit(0 if all(results.values()) else 1)
