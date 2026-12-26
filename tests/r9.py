#!/usr/bin/env python3
"""Round-9 tests. Run each with its setting off (expected to fail) and on.

  python3 tests/r9.py shield [N]   Pay and Transfer under a see-through busy layer after one
                                   press: 3 click attempts give exactly 1 press, N rounds each
  python3 tests/r9.py similar      broken.html: console names a similar defined function
  python3 tests/r9.py look         litectl look: answer given, "X of Y characters given" line
  python3 tests/r9.py findscroll   find TEXT --scroll finds an item a scroll-loaded list adds late
Settings under test come from the environment. Results: $R9_OUT (default bench/r9-results.jsonl).
"""
import json, os, re, subprocess, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import r5  # noqa: E402
from r5 import start, say, FIX, ref  # noqa: E402

r5.OUT = os.environ.get('R9_OUT', os.path.join(r5.ROOT, 'bench', 'r9-results.jsonl'))
SETTINGS = {k: v for k, v in os.environ.items() if k.startswith('LITE_') and k not in ('LITE_BIN',)}
LITECTL = r5.LITECTL


def litectl(l, *args, env=None, timeout=90):
    """Run the real litectl against this lite; returns (exit code, text, seconds)."""
    e = dict(os.environ, LITE_RUNTIME_DIR=l.rt, LITE_AUTOSTART='off', **(env or {}))
    t = time.time()
    p = subprocess.run([LITECTL, *args], capture_output=True, text=True, env=e, timeout=timeout)
    return p.returncode, p.stdout + p.stderr, time.time() - t


def t_shield(reps=10):
    """Ledger 194: a see-through busy layer put over a pressed button must stop repeats."""
    rows = []
    l = start('r9-shield', [f'{FIX}/shield.html'], env=SETTINGS)
    try:
        time.sleep(1.2)
        for i in range(reps):
            if i:
                l.ctl('reload'); time.sleep(0.8)
            for name in ('Pay', 'Transfer'):
                s = l.ctl('snapshot').get('snap', '')
                d = ref(s, name)
                for _ in range(3):
                    l.ctl('click', d)
                txt = l.ctl('read', '--all').get('text', '')
                m = re.search(name + r' (\d+)', txt)
                presses = int(m.group(1)) if m else -1
                rows.append({'i': i, 'button': name, 'presses': presses, 'pass': presses == 1})
                say(rows[-1])
    finally:
        l.stop()
    ok = sum(r['pass'] for r in rows)
    return r5.save({'test': 'r9-shield', 'settings': SETTINGS, 'pass': ok == len(rows), 'ok': ok, 'of': len(rows), 'rows': rows})


def t_waits(reps=3):
    """Idea B: 10 delayed steps x reps (delayed.html, 100-1200 ms) and 10 End presses on a
    scroll-loaded list (ioscroll.html), no --wait. Early = the reply lacks the result
    that appears afterwards. Run once per waiting setting (LITE_QUIET_MS, LITE_SMART_WAIT)."""
    rows = []
    l = start('r9-waits', [f'{FIX}/delayed.html'], env=SETTINGS)
    try:
        time.sleep(1.2)
        for rep in range(reps):
            if rep:
                l.ctl('reload'); time.sleep(0.8)
            for i in range(1, 11):
                s = l.ctl('snapshot').get('snap', '')
                d = ref(s, f'Step {i}')
                t0 = time.time()
                r = l.ctl('click', d)
                ms = int((time.time() - t0) * 1000)
                got = json.dumps(r.get('text_new') or []) + json.dumps(r.get('text_gone') or [])
                early = f'Done {i}' not in got
                time.sleep(0.2 if not early else 1.4)
                final = f'Done {i}' in l.ctl('read', '--all').get('text', '')
                rows.append({'kind': 'delayed', 'rep': rep, 'i': i, 'ms': ms, 'early': early, 'final_ok': final})
                say(rows[-1])
        l.ctl('open', f'{FIX}/ioscroll.html'); time.sleep(1.5)
        l.ctl('snapshot')
        for i in range(10):
            t0 = time.time()
            r = l.ctl('press', 'End')
            ms = int((time.time() - t0) * 1000)
            shown = any('Item number' in x for x in (r.get('text_new') or []))
            time.sleep(0.8)
            after = l.ctl('find', 'Item number').get('matches', 0)
            rows.append({'kind': 'scroll', 'i': i, 'ms': ms, 'early': not shown and after >= 20 + 10 * (i + 1)})
            say(rows[-1])
    finally:
        l.stop()
    d = [r for r in rows if r['kind'] == 'delayed']
    sc = [r for r in rows if r['kind'] == 'scroll']
    med = lambda xs: sorted(xs)[len(xs) // 2] if xs else None
    return r5.save({'test': 'r9-waits', 'settings': SETTINGS, 'pass': not any(r['early'] for r in rows),
                    'early_delayed': sum(r['early'] for r in d), 'of_delayed': len(d),
                    'early_scroll': sum(r['early'] for r in sc), 'of_scroll': len(sc),
                    'sum_ms_delayed': sum(r['ms'] for r in d), 'median_ms_delayed': med([r['ms'] for r in d]),
                    'median_ms_scroll': med([r['ms'] for r in sc]), 'rows': rows})


SITES15 = ['https://en.wikipedia.org/wiki/Sutton_Hoo_helmet', 'https://www.bbc.co.uk/news', 'https://news.ycombinator.com/',
           'https://www.gov.uk/', 'https://developer.mozilla.org/en-US/', 'https://www.theguardian.com/uk',
           'https://www.python.org/', 'https://www.rust-lang.org/', 'https://archlinux.org/', 'https://www.w3.org/',
           'https://www.nhs.uk/', 'https://www.metoffice.gov.uk/', 'https://lwn.net/', 'https://www.openstreetmap.org/',
           'https://www.imdb.com/']


def t_leftovers(wait=60):
    """Ledger 191: open 15 real sites at once, close 14 while they load; after `wait` s
    no web process is left beyond the tabs that are still open, and the kept tab works."""
    import glob
    l = start('r9-left', ['about:blank'], env=SETTINGS)
    out = {}
    try:
        for u in SITES15:
            l.ctl('open', u)
        time.sleep(8)
        tabs = r5.tabs_all(l)
        keep = [t for t in tabs if 'wikipedia' in (t.get('uri') or '')][0]['id']
        for t in tabs:
            if t['id'] != keep:
                l.ctl('close', t['id'])
        l.ctl('tab', keep)
        time.sleep(wait)
        def webs():
            n = []
            for f in glob.glob(l.cgroup + '/**/cgroup.procs', recursive=True):
                for p in open(f).read().split():
                    try:
                        if open(f'/proc/{p}/comm').read().startswith('WebKitWebProces'):
                            n.append((f.split('/')[-2], int(p)))
                    except OSError:
                        pass
            return n
        w = webs()
        tabs = r5.tabs_all(l)
        snap = l.ctl('snapshot')
        out = {'web_procs': w, 'tabs': [(t['id'], t.get('state')) for t in tabs], 'kept_tab_ok': bool(snap.get('ok')),
               'crashed': [t['id'] for t in tabs if t.get('state') == 'crashed'],
               'log': [x for x in l.ctl('log').get('log', []) if 'quiet' in x or 'leftover' in x][-8:]}
        out['pass'] = len(w) <= len([t for t in tabs if t.get('state') in ('awake', 'frozen')]) and out['kept_tab_ok'] and not out['crashed']
    finally:
        l.stop()
    return r5.save({'test': 'r9-leftovers', 'settings': SETTINGS, **out})


def t_loginport(reps=10):
    """Ledger 176 (fake op only): an item saved for https://127.0.0.1:P1/ must never fill
    https://127.0.0.1:P2/ (same host, other port): 0 fills in `reps`. Control: the right
    port fills. Also two logins at once: the second is refused while op runs."""
    import http.server, socketserver, ssl, threading, shutil, tempfile
    import lite
    run = os.path.join(lite.RUN, 'r9-login')
    shutil.rmtree(run, ignore_errors=True)
    opd = os.path.join(run, 'op')
    os.makedirs(opd)
    cert, key = os.path.join(run, 'c.pem'), os.path.join(run, 'k.pem')
    subprocess.run(['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1', '-subj', '/CN=127.0.0.1',
                    '-addext', 'subjectAltName=IP:127.0.0.1', '-keyout', key, '-out', cert], check=True, capture_output=True)
    fixdir = FIX.replace('file://', '')

    class H(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *a, **k):
            super().__init__(*a, directory=fixdir, **k)

        def log_message(self, *a):
            pass
    socketserver.TCPServer.allow_reuse_address = True
    srvs = []
    for _ in range(2):
        sv = socketserver.ThreadingTCPServer(('127.0.0.1', 0), H)
        cx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        cx.load_cert_chain(cert, key)
        sv.socket = cx.wrap_socket(sv.socket, server_side=True)
        threading.Thread(target=sv.serve_forever, daemon=True).start()
        srvs.append(sv)
    p1, p2 = (sv.server_address[1] for sv in srvs)
    json.dump([{'id': 'i1', 'title': 'Test site', 'urls': [{'href': f'https://127.0.0.1:{p1}/'}],
                'user': 'alice@example.org', 'password': 'MARKER-PW-r9port'}], open(os.path.join(opd, 'items.json'), 'w'))
    env = dict(SETTINGS, LITE_OP_BIN=os.path.join(r5.ROOT, 'tests', 'fake-op', 'op'), LITE_FAKE_OP_DIR=opd,
               LITE_TEST_CERT=cert, LITE_TEST_CERT_HOST='127.0.0.1')
    rows = []
    l = start('r9-login', ['about:blank'], env=env)
    try:
        for case, port, n in (('right-port', p1, 2), ('wrong-port', p2, reps)):
            for i in range(n):
                l.ctl('open', f'https://127.0.0.1:{port}/signin.html'); time.sleep(1.2); l.ctl('snapshot')
                r = l.ctl('login')
                txt = l.ctl('read', '--all').get('text', '')
                filled = 'user=alice@example.org' in txt
                ok = filled if case == 'right-port' else (not filled and r.get('ok') is not True)
                rows.append({'case': case, 'i': i, 'filled': filled, 'pass': ok, 'reply': r.get('did') or r.get('error')})
                say(rows[-1])
        # Two at once: op sleeps 2 s.
        open(os.path.join(opd, 'sleep'), 'w').write('2')
        l.ctl('open', f'https://127.0.0.1:{p1}/signin.html'); time.sleep(1.2); l.ctl('snapshot')
        res = {}
        th = threading.Thread(target=lambda: res.update(first=l.ctl('login', timeout=20)))
        th.start(); time.sleep(0.5)
        second = l.ctl('login', timeout=20)
        th.join()
        ok = res['first'].get('ok') is True and second.get('ok') is False and 'another login' in (second.get('error') or '')
        rows.append({'case': 'two-at-once', 'pass': ok, 'first': res['first'].get('did') or res['first'].get('error'), 'second': second.get('error')})
        say(rows[-1])
    finally:
        l.stop()
        for sv in srvs:
            sv.shutdown()
    wrong = sum(r['filled'] for r in rows if r['case'] == 'wrong-port')
    return r5.save({'test': 'r9-loginport', 'settings': SETTINGS, 'pass': all(r['pass'] for r in rows), 'wrong_port_fills': wrong, 'rows': rows})


class Http:
    """Fixture server on 127.0.0.1 (stopped by its own PID)."""
    def __init__(self):
        self.p = subprocess.Popen([sys.executable, '-u', '-m', 'http.server', '0', '--bind', '127.0.0.1'],
                                  cwd=FIX.replace('file://', ''), stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        line = self.p.stdout.readline()
        self.base = 'http://127.0.0.1:' + re.search(r'port (\d+)', line).group(1)

    def stop(self):
        self.p.terminate(); self.p.wait(5)


def t_daily(reps=3):
    """Downloads (download.html: reply says so, file saved under LITE_DOWNLOAD_DIR, a
    second copy never overwrites) and uploads (upload.html: page sees name and text)."""
    import tempfile
    dl = tempfile.mkdtemp(prefix='dl-', dir=os.environ.get('TMPDIR'))
    up = os.path.join(dl, '..', 'r9-up.txt')
    open(up, 'w').write('hello upload r9\n')
    srv = Http()
    rows = []
    l = start('r9-daily', ['about:blank'], env=dict(SETTINGS, LITE_DOWNLOAD_DIR=dl))
    try:
        for i in range(reps):
            l.ctl('open', srv.base + '/download.html'); time.sleep(1.2)
            code, out, _ = litectl(l, 'click', 'Get the note')
            time.sleep(1.5)
            files = sorted(os.listdir(dl))
            ok = 'download: started' in out and len([f for f in files if f.startswith('note')]) == i + 1
            rows.append({'case': 'download', 'i': i, 'pass': ok, 'files': files})
            say(rows[-1])
            l.ctl('open', srv.base + '/upload.html'); time.sleep(1.2)
            litectl(l, 'snapshot')
            code, out, _ = litectl(l, 'upload', '1', up)
            time.sleep(0.4)
            txt = l.ctl('read', '--all').get('text', '')
            ok = code == 0 and 'Chosen r9-up.txt (16 bytes): hello upload r9' in txt
            rows.append({'case': 'upload', 'i': i, 'pass': ok, 'out': out[:200]})
            say(rows[-1])
    finally:
        l.stop(); srv.stop()
    return r5.save({'test': 'r9-daily', 'settings': SETTINGS, 'pass': all(r['pass'] for r in rows), 'rows': rows})


def t_ai(reps=3):
    """litectl look / find --scroll / similar names on fixtures (over http).
    Checks: two pages in one call with 'X of Y characters given'; long page gives the
    matching item; a missing word gives 0 and no item; scroll-loaded SB-0047 found with
    --scroll; SB-0099 never found; signup.html error names sendSignUp."""
    srv = Http()
    rows = []
    l = start('r9-ai', ['about:blank'], env=SETTINGS)
    try:
        for i in range(reps):
            b = srv.base
            c, out, sec = litectl(l, 'look', b + '/plain.html', b + '/page2.html')
            rows.append({'case': 'two-pages', 'i': i, 'pass': c == 0 and 'Nothing happening here' in out and 'You followed the link' in out and out.count('characters of this page') == 2, 's': round(sec, 2)})
            c, out, sec = litectl(l, 'look', b + '/long.html', '--for', 'Row 371', '--for', 'zebra crossing')
            rows.append({'case': 'long-item', 'i': i, 'pass': c == 0 and 'Row 371 Lorem' in out and '"zebra crossing": 0' in out and len(out) < 4000, 's': round(sec, 2)})
            c, out, sec = litectl(l, 'look', '--scroll', b + '/seeds.html', '--for', 'SB-0047', '--for', 'SB-0099')
            rows.append({'case': 'scroll-list', 'i': i, 'pass': c == 0 and 'SB-0047 sorrel' in out and '"SB-0099": 0' in out, 's': round(sec, 2)})
            c, out, sec = litectl(l, 'find', 'SB-0099', '--scroll')
            rows.append({'case': 'missing-never-found', 'i': i, 'pass': 'matches: 0' in out, 's': round(sec, 2)})
            c, out, sec = litectl(l, 'look', b + '/signup.html', 'click Join')
            rows.append({'case': 'similar-name', 'i': i, 'pass': 'sendSignUp' in out, 's': round(sec, 2)})
            for r in rows[-5:]:
                say(r)
        tabs = r5.tabs_all(l)
        rows.append({'case': 'tabs-reused', 'pass': len(tabs) <= 2, 'tabs': len(tabs)})
        say(rows[-1])
    finally:
        l.stop(); srv.stop()
    per = {}
    for r in rows:
        per.setdefault(r['case'], [0, 0])
        per[r['case']][0] += r['pass']; per[r['case']][1] += 1
    return r5.save({'test': 'r9-ai', 'settings': SETTINGS, 'pass': all(r['pass'] for r in rows), 'per_case': per, 'rows': rows})


def t_cookie(reps=10):
    """A cookie screen 1.5 s after load: `steps 'open URL' 'click Reject all'` rejects it
    in one command, reps of reps (LITE_NAME_WAIT)."""
    srv = Http()
    rows = []
    l = start('r9-cookie', ['about:blank'], env=SETTINGS)
    try:
        for i in range(reps):
            c, out, sec = litectl(l, 'steps', f'open {srv.base}/cookie.html?{i}', 'click Reject all')
            time.sleep(0.3)
            txt = l.ctl('read', '--all').get('text', '')
            rows.append({'i': i, 'pass': c == 0 and 'Cookies rejected' in txt, 's': round(sec, 2)})
            say(rows[-1])
    finally:
        l.stop(); srv.stop()
    ok = sum(r['pass'] for r in rows)
    return r5.save({'test': 'r9-cookie', 'settings': SETTINGS, 'pass': ok == len(rows), 'ok': ok, 'of': len(rows), 'rows': rows})


def t_biglook(n=3000):
    """Red team r9: look --for on a long list with no headings (every item matches) must
    reply in under 5 s, and the `given:` line must not claim more than was delivered."""
    srv = Http()
    l = start('r9-biglook', ['about:blank'], env=SETTINGS)
    try:
        c, out, sec = litectl(l, 'look', f'{srv.base}/biglist.html?{n}', '--for', 'needle', timeout=120)
        m = re.search(r'given: (\d+) of (\d+)', out)
        given = int(m.group(1)) if m else -1
        cut = 'answer cut' in out
        # Items are about 46 characters; the reply holds at most 12000 characters, so a
        # cut reply must give clearly less than the whole page.
        honest = given >= 0 and (not cut or given <= 13000)
        row = {'n': n, 'rc': c, 's': round(sec, 2), 'given': given, 'cut': cut, 'pass': c == 0 and sec < 5 and honest}
        say(row)
        say(out[:400])
    finally:
        l.stop(); srv.stop()
    return r5.save({'test': 'r9-biglook', 'settings': SETTINGS, 'pass': row['pass'], 'rows': [row]})


def t_blobdl():
    """Red team r9: a blob: download made by a script must be saved and listed."""
    srv = Http()
    d = os.path.join(os.environ.get('TMPDIR', '/tmp'), 'blobdl-%d' % os.getpid())
    os.makedirs(d, exist_ok=True)
    l = start('r9-blobdl', [f'{srv.base}/blobdl.html'], env=dict(SETTINGS, LITE_DOWNLOAD_DIR=d))
    try:
        time.sleep(1.5)
        c, out, sec = litectl(l, 'click', 'Export')
        time.sleep(1.5)
        files = os.listdir(d)
        body = open(os.path.join(d, files[0])).read() if files else ''
        row = {'rc': c, 'files': files, 'pass': 'a,b' in body}
        say(row); say(out[:300])
    finally:
        l.stop(); srv.stop()
    return r5.save({'test': 'r9-blobdl', 'settings': SETTINGS, 'pass': row['pass'], 'rows': [row]})


if __name__ == '__main__':
    which = sys.argv[1]
    arg = [int(a) for a in sys.argv[2:]]
    fn = globals()['t_' + which]
    sys.exit(0 if fn(*arg) else 1)
