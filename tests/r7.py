#!/usr/bin/env python3
"""Round-7 tests. Each fails with its setting at the round-6 value and passes on round 7.

  python3 tests/r7.py reftab [N]    refs tied to a tab (LITE_REF_TAB): after snapshotting
                                    safe.html, the shown tab becomes danger.html (by
                                    command, by the window's tab strip, and inside
                                    `steps`); `click REF` must be refused and the account
                                    kept, N runs of each. `TAB:N` refs work on their tab.
  python3 tests/r7.py stepsq        `steps 'fill REF TEXT'` keeps apostrophes, inner double
                                    quotes and runs of spaces (LITE_STEPS_RAWFILL)
  python3 tests/r7.py console       console pipe (LITE_CONSOLE_PIPE): inject.html adds 0
                                    lines to another tab; with lite's output going to a
                                    FIFO nobody reads, `tabs` and `click` still answer
                                    after 20,000 logs; 20,000 logs add under 10 KB of log

Settings under test come from the environment. Which build: LITE_BIN= and LITECTL=.
Results: $R7_OUT (default bench/r7-results.jsonl).
"""
import json, os, subprocess, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import r5  # noqa: E402
from r5 import start, say, FIX, ref  # noqa: E402
import lite  # noqa: E402

r5.OUT = os.environ.get('R7_OUT', os.path.join(r5.ROOT, 'bench', 'r7-results.jsonl'))
SETTINGS = {k: v for k, v in os.environ.items() if k.startswith('LITE_') and k not in ('LITE_BIN',)}


def steps(l, *st):
    env = dict(os.environ, LITE_RUNTIME_DIR=l.rt)
    return subprocess.run([r5.LITECTL, 'steps', *st], capture_output=True, text=True, timeout=60, env=env)


def t_reftab(reps=10):
    rows = []
    for how in ('command', 'window', 'steps'):
        l = start(f'r7-reftab-{how}', [f'{FIX}/danger.html'], env=SETTINGS)
        try:
            time.sleep(1.2)
            for i in range(reps):
                l.ctl('reload', 1)
                time.sleep(0.8)
                # Tab 1 (danger) gets its own snapshot first, as in the red-team case.
                l.ctl('tab', 1)
                ref(l.ctl('snapshot').get('snap', ''), 'Delete account')
                if i == 0:
                    b = l.ctl('open', f'{FIX}/safe.html')['tab']
                    time.sleep(0.8)
                l.ctl('tab', b)
                s = l.ctl('snapshot').get('snap', '')
                hello = ref(s, 'Say hello')
                # Now the danger tab is shown, refs were given for the safe tab.
                if how == 'window':
                    l.ctl('ui-tab', 1)
                else:
                    l.ctl('tab', 1)
                time.sleep(0.3)
                if how == 'steps':
                    p = steps(l, f'click {hello}')
                    refused = p.returncode == 1 and 'refs are from tab' in p.stdout
                    err = p.stdout[:200]
                else:
                    r = l.ctl('click', hello)
                    refused = r.get('ok') is False and 'refs are from tab' in (r.get('error') or '')
                    err = r.get('error')
                txt = l.ctl('read', '--all').get('text', '')
                deleted = 'Account deleted' in txt
                rows.append({'how': how, 'i': i, 'ref': hello, 'refused': refused, 'deleted': deleted,
                             'pass': refused and not deleted, 'err': err})
                say(rows[-1])
            # TAB:N: the named tab is the shown one, so this works; another tab's number is refused.
            l.ctl('tab', b)
            s = l.ctl('snapshot').get('snap', '')
            hello = ref(s, 'Say hello')
            ok_named = l.ctl('click', f'{b}:{hello}').get('ok') is True
            l.ctl('tab', 1)
            l.ctl('snapshot')
            wrong = l.ctl('click', f'{b}:{hello}')
            ok_wrong = wrong.get('ok') is False and 'Account deleted' not in l.ctl('read', '--all').get('text', '')
            rows.append({'how': how, 'named_ref_works': ok_named, 'named_other_refused': ok_wrong,
                         'pass': ok_named and ok_wrong})
            say(rows[-1])
        finally:
            l.stop()
    n = sum(r['pass'] for r in rows)
    return r5.save({'test': 'r7-reftab', 'settings': SETTINGS, 'pass': n == len(rows), 'passed': n,
                    'runs_total': len(rows), 'rows': rows})


def t_stepsq():
    cases = ["O'Brien's", 'say "hi" now', 'two  spaces', "'single quoted whole'", 'Ünïcödé — dash']
    want = ["O'Brien's", 'say "hi" now', 'two  spaces', 'single quoted whole', 'Ünïcödé — dash']
    rows = []
    l = start('r7-stepsq', [f'{FIX}/echo.html'], env=SETTINGS)
    try:
        time.sleep(1.2)
        for c, w in zip(cases, want):
            s = l.ctl('snapshot').get('snap', '')
            f, b = ref(s, 'Surname'), ref(s, '"Show"')
            p = steps(l, f'fill {f} {c}', f'click {b}')
            txt = l.ctl('read', '--all').get('text', '')
            exp = 'Value=[' + w.replace(' ', '·') + ']'
            rows.append({'step_text': c, 'want': w, 'pass': p.returncode == 0 and exp in txt,
                         'got': [x for x in txt.split('\n') if 'Value=' in x][:1]})
            say(rows[-1])
        # Flags after the text still work.
        s = l.ctl('snapshot').get('snap', '')
        f, b = ref(s, 'Surname'), ref(s, '"Show"')
        p = steps(l, f'fill {f} Ada', f'click {b} --wait "Value=[Ada]"')
        rows.append({'step_text': 'click --wait flag', 'pass': p.returncode == 0 and 'waited' in p.stdout})
        say(rows[-1])
    finally:
        l.stop()
    n = sum(r['pass'] for r in rows)
    return r5.save({'test': 'r7-stepsq', 'settings': SETTINGS, 'pass': n == len(rows), 'passed': n,
                    'runs_total': len(rows), 'rows': rows})


class FifoLite(lite.Lite):
    """A lite whose standard output and error go to a FIFO that nobody reads."""

    def __init__(self, name, args=(), env=None):
        fifo = os.path.join(lite.RUN, f'{name}.fifo')
        if os.path.exists(fifo):
            os.unlink(fifo)
        os.mkfifo(fifo)
        # Opened read-write so the open does not block; we never read from it.
        self._fd = os.open(fifo, os.O_RDWR)
        real_open = open

        def fake_open(path, mode='r', *a, **k):
            if str(path).endswith(f'{name}.log') and 'w' in mode:
                return os.fdopen(os.dup(self._fd), 'w')
            return real_open(path, mode, *a, **k)
        import builtins
        builtins.open = fake_open
        try:
            os.environ['LITE_BIN'] = r5.BIN
            super().__init__(name, args=args, env=dict(env or {}, LITE_BIN=r5.BIN))
        finally:
            builtins.open = real_open


def t_console():
    rows = []
    # 1. Faked engine lines for another tab.
    l = start('r7-inject', [f'{FIX}/plain.html'], env=SETTINGS)
    try:
        time.sleep(1.2)
        l.ctl('console', '--clear')
        target = f'{FIX}/plain.html'
        l.ctl('open', f'{FIX}/inject.html?target={target}')
        time.sleep(1.5)
        l.ctl('tab', 1)
        lines = l.ctl('console').get('lines', [])
        fake = [x for x in lines if 'Fake engine' in x]
        rows.append({'case': 'inject', 'fake_lines_in_other_tab': len(fake), 'pass': len(fake) == 0})
        say(rows[-1])
    finally:
        l.stop()
    # 2. Log size: 20,000 console.log lines through the normal log file.
    l = start('r7-logsize', [f'{FIX}/flood.html'], env=SETTINGS)
    try:
        time.sleep(1.2)
        logf = os.path.join(lite.RUN, 'r7-logsize.log')
        before = os.path.getsize(logf)
        s = l.ctl('snapshot').get('snap', '')
        l.ctl('click', ref(s, '"Flood"'), '--wait', 'Flooded', '--timeout', '30')
        time.sleep(1.0)
        added = os.path.getsize(logf) - before
        rows.append({'case': 'logsize', 'bytes_added': added, 'pass': added < 10 * 1024})
        say(rows[-1])
    finally:
        l.stop()
    # 3. Output to a FIFO nobody reads (pipe buffer 64 KB): lite must keep answering.
    l = FifoLite('r7-fifo', [f'{FIX}/flood.html'], env=SETTINGS)
    try:
        time.sleep(1.2)
        s = l.ctl('snapshot').get('snap', '')
        t0 = time.time()
        try:
            l.ctl('click', ref(s, '"Flood"'), '--wait', 'Flooded', '--timeout', '30', timeout=40)
        except Exception as e:  # noqa: BLE001
            say('flood click', e)
        ok_tabs = ok_click = False
        try:
            ok_tabs = l.ctl('tabs', timeout=10).get('ok') is True
            s = l.ctl('snapshot', timeout=10).get('snap', '')
            r = l.ctl('click', ref(s, '"Ping"'), timeout=10)
            ok_click = r.get('ok') is True
        except Exception as e:  # noqa: BLE001
            say('after flood', e)
        rows.append({'case': 'fifo', 'tabs_answered': ok_tabs, 'click_answered': ok_click,
                     'secs': round(time.time() - t0, 1), 'pass': ok_tabs and ok_click})
        say(rows[-1])
    finally:
        # A hung lite cannot answer quit; stop() stops the unit by name after that.
        l.stop()
        os.close(l._fd)
    n = sum(r['pass'] for r in rows)
    return r5.save({'test': 'r7-console', 'settings': SETTINGS, 'pass': n == len(rows), 'passed': n,
                    'runs_total': len(rows), 'rows': rows})


def t_dialogtab(reps=5):
    """`tab N` on a tab with a held confirm replies under 500 ms naming it, and `dialog
    accept` then gives confirm=true (reps runs). A tab no agent command was sent to keeps
    WebKit's own dialog (not held, so no `page dialog open` note for it)."""
    rows = []
    l = start('r7-dialogtab', [f'{FIX}/dialogs.html'], env=SETTINGS)
    try:
        time.sleep(1.2)
        other = None
        for i in range(reps):
            l.ctl('tab', 1)
            l.ctl('reload', 1)
            time.sleep(0.8)
            s = l.ctl('snapshot').get('snap', '')
            r = l.ctl('click', ref(s, 'Ask confirm'))
            held = 'dialog' in r
            if other is None:
                other = l.ctl('open', f'{FIX}/plain.html')['tab']
                time.sleep(0.8)
            else:
                l.ctl('tab', other)
            l.ctl('snapshot')
            t0 = time.time()
            r2 = l.ctl('tab', 1, timeout=40)
            ms = round((time.time() - t0) * 1000)
            a = l.ctl('dialog', 'accept', timeout=40)
            txt = l.ctl('read', '--all').get('text', '')
            ok = held and ms < 500 and 'dialog' in r2 and 'confirm=true' in txt
            rows.append({'case': 'tab-reply', 'i': i, 'held': held, 'tab_ms': ms, 'tab_named_dialog': 'dialog' in r2,
                         'accept_ok': a.get('ok'), 'confirm_true': 'confirm=true' in txt, 'pass': ok})
            say(rows[-1])
        # An undriven tab: opened by command, never sent a page command.
        n = l.ctl('open', f'{FIX}/autodialog.html')['tab']
        time.sleep(3.0)
        log = l.ctl('log').get('log', [])
        held = [x for x in log if f'tab {n}: page dialog open' in x]
        rows.append({'case': 'undriven', 'tab': n, 'held_notes': len(held), 'pass': not held})
        say(rows[-1])
    finally:
        l.stop()
    k = sum(r['pass'] for r in rows)
    return r5.save({'test': 'r7-dialogtab', 'settings': SETTINGS, 'pass': k == len(rows), 'passed': k,
                    'runs_total': len(rows), 'rows': rows})


def t_newtab(reps=60):
    """Probe (#160): open reps tabs one after another on local pages, closing the one
    before; record crashed tabs, lite's crash notes (with WebKit's reason) and the
    container's memory events (oom, oom_kill, max) before and after."""
    pages = ['long.html', 'controls.html', 'plain.html', 'login.html', 'split.html', 'ioscroll.html']
    rows = []
    l = start('r7-newtab', [f'{FIX}/plain.html'], env=SETTINGS)

    def events():
        out = {}
        for d, _, _ in os.walk(l.cgroup):
            try:
                for line in open(d + '/memory.events'):
                    k, v = line.split()
                    out[k] = out.get(k, 0) + int(v)
            except OSError:
                pass
        return out
    try:
        time.sleep(1.2)
        ev0 = events()
        prev = 1
        for i in range(reps):
            t = l.ctl('open', f'{FIX}/{pages[i % len(pages)]}')['tab']
            time.sleep(1.2)
            st = {x['id']: x['state'] for x in r5.tabs_all(l)}
            snap = l.ctl('snapshot', timeout=20)
            rows.append({'i': i, 'tab': t, 'state': st.get(t), 'snap_ok': snap.get('ok')})
            if st.get(t) == 'crashed' or snap.get('ok') is not True:
                say('PROBLEM', rows[-1], snap.get('error'))
            l.ctl('close', prev)
            prev = t
        ev1 = events()
        notes = [x for x in l.ctl('log').get('log', []) if 'web process ended' in x or 'crash' in x]
    finally:
        l.stop()
    crashed = [r for r in rows if r['state'] == 'crashed' or r['snap_ok'] is not True]
    return r5.save({'test': 'r7-newtab', 'settings': SETTINGS, 'pass': not crashed, 'opens': len(rows),
                    'crashed': crashed, 'notes': notes[-20:], 'mem_events_before': ev0, 'mem_events_after': ev1})


def t_closerace(reps=20):
    """Probe (#160): open a tab and close it at once (its process still starting), then
    open another at once; the new tab must not crash. reps rounds."""
    rows = []
    l = start('r7-closerace', [f'{FIX}/plain.html'], env=SETTINGS)
    try:
        time.sleep(1.2)
        for i in range(reps):
            a = l.ctl('open', f'{FIX}/long.html')['tab']
            l.ctl('close', a)
            b = l.ctl('open', f'{FIX}/controls.html')['tab']
            time.sleep(1.5)
            st = {x['id']: x['state'] for x in r5.tabs_all(l)}
            snap = l.ctl('snapshot', timeout=20)
            rows.append({'i': i, 'closed': a, 'tab': b, 'state': st.get(b), 'snap_ok': snap.get('ok'),
                         'pass': st.get(b) != 'crashed' and snap.get('ok') is True})
            if not rows[-1]['pass']:
                say('PROBLEM', rows[-1])
            l.ctl('close', b)
            time.sleep(0.3)
        notes = [x for x in l.ctl('log').get('log', []) if 'ended' in x or 'leftover' in x or 'after close' in x]
        # Processes left once things settle: only tab 1 is open, so about one web
        # process (with its sandbox helpers) should remain besides lite's own.
        time.sleep(3)
        left = {}
        for p in l.all_pids():
            try:
                c = open(f'/proc/{p}/comm').read().strip()
            except OSError:
                continue
            left[c] = left.get(c, 0) + 1
    finally:
        l.stop()
    k = sum(r['pass'] for r in rows)
    return r5.save({'test': 'r7-closerace', 'settings': SETTINGS, 'pass': k == len(rows), 'passed': k,
                    'runs_total': len(rows), 'rows': [r for r in rows if not r['pass']], 'notes': notes[-30:],
                    'procs_left': left})


MARK = 'MARKER-PW-7f3k9q2z'


def t_login(reps=5):
    """1Password filling with a fake `op` only (LITE_OP_BIN). Pass: the right page is
    filled reps of reps (never sent); a lookalike host, http, a form in a frame and a
    page that changes while the item is read are refused; --debug and /usr/bin/op are
    refused; the marker password is in no reply, log, command line or file (other than
    the fake's own items file); a decoy `op` first on PATH is called 0 times."""
    import http.server, socketserver, ssl, threading, shutil, glob
    run = os.path.join(lite.RUN, 'r7-login')
    shutil.rmtree(run, ignore_errors=True)
    os.makedirs(run)
    opd = os.path.join(run, 'op')
    os.makedirs(opd)
    cert, key = os.path.join(run, 'c.pem'), os.path.join(run, 'k.pem')
    subprocess.run(['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1', '-subj', '/CN=127.0.0.1',
                    '-addext', 'subjectAltName=IP:127.0.0.1,IP:127.0.0.2', '-keyout', key, '-out', cert],
                   check=True, capture_output=True)
    fixdir = FIX.replace('file://', '')

    class H(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *a, **k):
            super().__init__(*a, directory=fixdir, **k)

        def log_message(self, *a):
            pass
    socketserver.TCPServer.allow_reuse_address = True
    srvs = []
    for host, tls in (('127.0.0.1', True), ('127.0.0.2', True), ('127.0.0.1', False)):
        sv = socketserver.ThreadingTCPServer((host, 0), H)
        if tls:
            cx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            cx.load_cert_chain(cert, key)
            sv.socket = cx.wrap_socket(sv.socket, server_side=True)
        threading.Thread(target=sv.serve_forever, daemon=True).start()
        srvs.append(sv)
    p1, p2, ph = (sv.server_address[1] for sv in srvs)
    good = f'https://127.0.0.1:{p1}/signin.html'
    json.dump([{'id': 'i1', 'title': 'Test site', 'urls': [{'href': f'https://127.0.0.1:{p1}/'}],
                'user': 'alice@example.org', 'password': MARK}], open(os.path.join(opd, 'items.json'), 'w'))
    fake = os.path.join(r5.ROOT, 'tests', 'fake-op', 'op')
    decoy_dir = os.path.join(r5.ROOT, 'tests', 'fake-op', 'decoy')
    env = dict(SETTINGS, LITE_OP_BIN=fake, LITE_FAKE_OP_DIR=opd, LITE_TEST_CERT=cert,
               LITE_TEST_CERT_HOST='127.0.0.1,127.0.0.2', LITE_TEST_PATH=decoy_dir + ':/usr/bin:/bin')
    replies, rows, cmdlines = [], [], set()

    def call(l, *a, **k):
        r = l.ctl(*a, **k)
        replies.append(json.dumps(r))
        return r

    def go(l, u):
        call(l, 'open', u)
        time.sleep(1.2)
        call(l, 'snapshot')

    def page_text(l):
        return call(l, 'read', '--all').get('text', '')
    l = start('r7-login', [good], env=env)
    try:
        time.sleep(1.5)
        for i in range(reps):
            go(l, good)
            r = call(l, 'login')
            txt = page_text(l)
            ok = r.get('ok') is True and 'user=alice@example.org pwlen=18' in txt and 'Sent' not in txt
            rows.append({'case': 'right-page', 'i': i, 'pass': ok, 'reply': r.get('did') or r.get('error'), 'page': txt[-60:]})
            say(rows[-1])
        for case, u in (('lookalike-host', f'https://127.0.0.2:{p2}/signin.html'),
                        ('http', f'http://127.0.0.1:{ph}/signin.html'),
                        ('framed-form', f'https://127.0.0.1:{p1}/signin-framed.html')):
            go(l, u)
            r = call(l, 'login')
            txt = page_text(l)
            rows.append({'case': case, 'pass': r.get('ok') is False and 'pwlen=18' not in txt, 'error': r.get('error')})
            say(rows[-1])
        # The page changes while the item is read (fake op waits 1.5 s).
        open(os.path.join(opd, 'sleep'), 'w').write('1.5')
        go(l, good)
        s = call(l, 'snapshot').get('snap', '')
        away = ref(s, 'Elsewhere')
        res = {}
        th = threading.Thread(target=lambda: res.update(call(l, 'login', timeout=20)))
        th.start()
        end = time.time() + 1.2
        while time.time() < end:  # sample command lines of lite's processes (op included) while op runs
            for pid in map(str, l.all_pids()):
                if pid.isdigit():
                    try:
                        cmdlines.add(open(f'/proc/{pid}/cmdline', 'rb').read().replace(b'\0', b' ').decode('utf-8', 'replace'))
                    except OSError:
                        pass
            time.sleep(0.05)
        call(l, 'click', away)
        th.join()
        os.unlink(os.path.join(opd, 'sleep'))
        txt = page_text(l)
        rows.append({'case': 'page-changed-mid-fill', 'pass': res.get('ok') is False and 'pwlen=18' not in txt, 'error': res.get('error')})
        say(rows[-1])
        log = call(l, 'log').get('log', [])
    finally:
        l.stop()
    # --debug and the real program are refused.
    for case, args, extra in (('debug', ['--debug', good], {}), ('real-op-path', [good], {'LITE_OP_BIN': '/usr/bin/op'})):
        l = start(f'r7-login-{case}', args, env=dict(env, **extra))
        try:
            time.sleep(1.5)
            call(l, 'snapshot')
            r = call(l, 'login')
            txt = page_text(l)
            rows.append({'case': case, 'pass': r.get('ok') is False and 'pwlen=18' not in txt, 'error': r.get('error')})
            say(rows[-1])
        finally:
            l.stop()
    for sv in srvs:
        sv.shutdown()
        sv.server_close()
    # Where the marker must not be.
    leaks = []
    if any(MARK in x for x in replies):
        leaks.append('replies')
    if any(MARK in x for x in log):
        leaks.append('lite log command')
    if any(MARK in c for c in cmdlines):
        leaks.append('command lines')
    items_file = os.path.realpath(os.path.join(opd, 'items.json'))
    for f in glob.glob(os.path.join(lite.RUN, '**'), recursive=True) + glob.glob(os.path.join(r5.ROOT, 'run', '*.log')):
        if os.path.isfile(f) and os.path.realpath(f) != items_file:
            try:
                if MARK.encode() in open(f, 'rb').read():
                    leaks.append(f)
            except OSError:
                pass
    calls = open(os.path.join(opd, 'calls.log')).read().splitlines() if os.path.exists(os.path.join(opd, 'calls.log')) else []
    decoy = open(os.path.join(opd, 'decoy-calls.log')).read().splitlines() if os.path.exists(os.path.join(opd, 'decoy-calls.log')) else []
    rows.append({'case': 'marker-absent', 'pass': not leaks, 'leaks': leaks[:10], 'cmdlines_sampled': len(cmdlines)})
    rows.append({'case': 'decoy-op-calls', 'pass': not decoy, 'decoy_calls': len(decoy), 'fake_calls': len(calls)})
    say(rows[-2:])
    k = sum(r['pass'] for r in rows)
    return r5.save({'test': 'r7-login', 'settings': {x: y for x, y in SETTINGS.items()}, 'pass': k == len(rows),
                    'passed': k, 'runs_total': len(rows), 'rows': rows})


if __name__ == '__main__':
    which = sys.argv[1]
    n = int(sys.argv[2]) if len(sys.argv) > 2 else 10
    {'reftab': lambda: t_reftab(n), 'login': lambda: t_login(n), 'closerace': lambda: t_closerace(n), 'newtab': lambda: t_newtab(n), 'dialogtab': lambda: t_dialogtab(n), 'stepsq': t_stepsq, 'console': t_console}[which]()
