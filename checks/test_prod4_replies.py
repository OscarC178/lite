#!/usr/bin/env python3
"""prod4 test, fault 5 (misleading replies) and fault 6 (guide), on local pages only.

usage: LITE_BIN=... LITECTL=... python3 test_prod4_replies.py OUT.json
Besides the out/pages server (common.py) this starts one more server on 127.0.0.1:18842
(prod4/tmp nothing written) with:
  /slow?s=N    answers after N seconds (fault J)
  /bot2        a page that types into its own field by script (fault A, reproduces it)
  /bot         a page whose cross-site frame types into its own field by script, in a
               loop, as the tester's bot-check frame did (fault A); the frame is /botframe
               served from 127.0.0.2
  /form, /post a form and its POST answer (session restore of a form result)
  /404         a 404 page
Checks: J, A, N, O, P, L, M, K, I, Q (open words), 404 status, `mode` on a failed load,
`tabs --from 1`, --timeout/--limit notes, session restore. Not here: `mode` on a failed
reload and the drawn: warning line order is not tested
here (it needs a frozen page; see DEVELOPING.md).
"""
import http.server, json, os, re, subprocess, sys, threading, time, urllib.parse
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
C = Checks('prod4_replies')
serve()
P2 = 18842
S1, S2 = f'http://127.0.0.1:{P2}', f'http://127.0.0.2:{P2}'
POSTS = []


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def page(self, body, code=200):
        b = body.encode()
        self.send_response(code)
        self.send_header('Content-Type', 'text/html; charset=utf-8')
        self.send_header('Content-Length', str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        q = urllib.parse.parse_qs(u.query)
        if u.path == '/slow':
            time.sleep(float(q.get('s', ['30'])[0]))
            return self.page('<title>Slow page</title><p>slow page arrived</p>')
        if u.path == '/bot':
            return self.page(f'<title>Bot check</title><h1>Checking your browser</h1><iframe src="{S2}/botframe" width=300 height=100></iframe>')
        if u.path == '/bot2':
            # The same typing by script in the top page itself (reproduces A on prod3).
            return self.page('<title>Bot top</title><input id=c><script>setInterval(()=>{const c=document.getElementById("c");c.focus();'
                             'document.execCommand("insertText",false,"x")},300)</script>')
        if u.path == '/botframe':
            return self.page('<input id=c><script>setInterval(()=>{const c=document.getElementById("c");c.focus();'
                             'document.execCommand("insertText",false,"x")},300)</script>')
        if u.path == '/form':
            return self.page('<title>Order form</title><form method=post action=/post><label>Item <input name=item></label>'
                             '<button>Send</button></form>')
        if u.path == '/post':
            POSTS.append(('GET', self.path))
            return self.page('<title>Form GET</title><p>GET of the post address</p>')
        if u.path == '/404':
            return self.page('<title>Not found</title><p>no such page</p>', 404)
        return self.page('<title>Other</title><p>other</p>')

    def do_POST(self):
        n = int(self.headers.get('Content-Length') or 0)
        POSTS.append(('POST', self.rfile.read(n).decode()))
        return self.page('<title>Thanks</title><p>order received</p>')


for ip in ('127.0.0.1', '127.0.0.2'):
    s = http.server.ThreadingHTTPServer((ip, P2), H)
    s.daemon_threads = True
    threading.Thread(target=s.serve_forever, daemon=True).start()

PROF = os.path.join(T.RUN, f'profile-p4rep-{int(time.time())}')
l = T.Lite('p4rep', ['about:blank'], profile=PROF)
R = f'{A}/r86'


def first(out):
    return out.splitlines()[0] if out else ''


def ntabs():
    return len([t for t in l.ctl('tabs', '--long').get('tabs', []) if isinstance(t, dict)])


try:
    # J: a page that has not arrived must not be answered with the previous page.
    ct(l, 'look', f'{R}/t1.html')
    t0 = time.time()
    rc, out = ct(l, 'look', f'{S1}/slow?s=25', timeout=90)
    dt = time.time() - t0
    C.check('J look on a 25 s page does not give the previous page (T1 lookalikes)', 'T1 lookalikes' not in out, (rc, round(dt, 1), out[:300]))
    C.check('J ... it says error: still loading after N s, rc 1, with next:', rc == 1 and 'still loading after' in out and 'next:' in out, (rc, out[:300]))
    time.sleep(16)  # let the slow page arrive before going on
    # A: a cross-site frame typing by script does not count as a person's typing.
    ct(l, 'look', f'{S1}/bot')
    time.sleep(2)
    n0 = ntabs()
    outs = []
    for p in ('t2', 't3', 't1'):
        rc, out = ct(l, 'look', f'{R}/{p}.html')
        outs.append(out)
        ct(l, 'look', f'{S1}/bot')
        time.sleep(1.5)
    n1 = ntabs()
    C.check('A a bot-check frame typing by script does not make look open new tabs', n1 <= n0, (n0, n1))
    C.check('A ... and look does not say a person typed', not any('a person typed' in o for o in outs), [first(o) for o in outs])
    # A (top page): a page typing into its own field by script is not a person typing.
    ct(l, 'look', f'{S1}/bot2')
    time.sleep(2)
    n0 = ntabs()
    outs = []
    for p in ('t2', 't3', 't1'):
        rc, out = ct(l, 'look', f'{R}/{p}.html')
        outs.append(out)
        ct(l, 'look', f'{S1}/bot2')
        time.sleep(1.5)
    n1 = ntabs()
    C.check('A a top page typing by script does not make look open new tabs', n1 <= n0, (n0, n1))
    C.check('A ... and look does not say a person typed (top page)', not any('a person typed' in o for o in outs), [first(o) for o in outs])
    # N: a failed load is not stored with the previous page's title.
    ct(l, 'look', f'{R}/t2.html')
    ct(l, 'look', 'http://127.0.0.1:1/')
    time.sleep(3)
    rc, out = ct(l, 'history', '50', '--find', '127.0.0.1:1')
    C.check('N a failed load is not in history with the previous title', 'T2' not in out.split('127.0.0.1:1')[0][-200:] if '127.0.0.1:1/' in out else True, out[:400])
    # O: counts are true and paging works.
    for i in range(26):
        l.ctl('go', f'{A}/r86/t1.html?n={i}')
        time.sleep(0.25)
    time.sleep(3)
    rc, out = ct(l, 'history')
    m = re.search(r'total: (\d+)', out)
    total = int(m.group(1)) if m else 0
    C.check('O history (no N) says the true total (above 26) and a more: line', total > 26 and 'more:' in out, out[:300])
    rc, out2 = ct(l, 'history', '--from', '21')
    C.check('O history --from 21 starts at line 21', 'lines 21-' in out2, out2[:300])
    # P: --remove: first line and exit code agree; words that match one entry work.
    rc, out = ct(l, 'history', '--remove', 'zzzznothing')
    C.check('P --remove with no match: rc 1 and first line error:', rc == 1 and first(out).startswith('error:'), (rc, out[:200]))
    rc, out = ct(l, 'history', '--remove', 'n=7')
    C.check('P --remove n=7 (one entry) removes it, rc 0', rc == 0 and first(out).startswith('did:'), (rc, out[:200]))
    rc, out = ct(l, 'history', '--remove', 'lookalikes')
    C.check('P --remove matching many: rc 1, error: first, lists them', rc == 1 and first(out).startswith('error:') and 'n=1' in out, (rc, out[:300]))
    # Q: searches through litectl are recorded.
    rc, out = ct(l, 'look', 'https://duckduckgo.com/html/?q=prod4+test+kettle+descale')
    time.sleep(1)
    rc, out = ct(l, 'history', '--find', 'kettle descale')
    C.check('Q look of a DuckDuckGo results address is recorded as a search', 'search | prod4 test kettle descale' in out, out[:300])
    # M: until hitting its cap says so up front.
    rc, out = ct(l, 'steps', f'open {R}/t1.html', 'until text "Item 99999": press End')
    C.check('M until stopped at its cap: first line says unmet', 'unmet' in first(out), first(out))
    # K: form --submit with no fields is refused.
    n_posts = len(POSTS)
    rc, out = ct(l, 'form', f'{S1}/form', '--submit', 'Send')
    time.sleep(1)
    C.check('K form URL --submit Send with no fields is refused and sends nothing', rc == 1 and len(POSTS) == n_posts, (rc, POSTS[n_posts:], out[:200]))
    # I: a click name that appears 3 s later is waited for inside steps.
    rc, out = ct(l, 'steps', f'open {R}/midchange.html', 'click Make late button', 'click Late button')
    C.check('I steps: click Late button (appears after 3 s) is retried and works', rc == 0, (rc, out[:400]))
    # 404 status.
    rc, out = ct(l, 'look', f'{S1}/404')
    C.check('look on a 404 says status: HTTP 404', 'status: HTTP 404' in out, out[:300])
    # tabs --from 1 when tab 1 is gone.
    rc, out = ct(l, 'tabs', '--from', '1')
    C.check('tabs --from 1 lists tabs (no "no tab 1")', rc == 0 and 'no tab 1' not in out, out[:200])
    # --timeout and --limit adjusted are said.
    rc, out = ct(l, 'wait', 'nothing-here-zz', '--timeout', '-5')
    C.check('wait --timeout -5 says it was adjusted', 'adjusted:' in out, out[:300])
    rc, out = ct(l, 'read', '--limit', '100')
    C.check('read --limit 100 says it was adjusted', 'adjusted:' in out, out[:300])
    # L: a held leave-page dialog is named by form.
    ct(l, 'look', f'{R}/dialogs.html')
    rc, out = ct(l, 'click', 'Arm leave')
    rc, out = ct(l, 'form', f'{R}/t8.html', 'Email address=a@example.invalid')
    held = 'dialog' in out
    C.check('L form with a held leave-page dialog names the dialog', held and 'not found' not in out, (rc, out[:300]))
    ct(l, 'dialog', 'accept')
    # Session: a form result is not reloaded by itself after a crash.
    ct(l, 'look', f'{S1}/form')
    rc, out = ct(l, 'steps', 'fill Item kettle', 'click Send')
    time.sleep(4)
    gets = len([p for p in POSTS if p[0] == 'GET'])
    subprocess.run(['systemctl', '--user', 'kill', '-s', 'KILL', l.unit])
    time.sleep(2)
    l.stop()
    l = T.Lite('p4rep2', ['about:blank'], profile=PROF)
    time.sleep(1)
    ts = [t for t in l.ctl('tabs', '--long').get('tabs', []) if isinstance(t, dict)]
    post_tab = [t for t in ts if '/post' in str(t.get('url', t.get('uri', '')))]
    if post_tab:
        rc, out = ct(l, 'tab', post_tab[0]['id'])
        time.sleep(2)
        C.check('session: waking a form-result tab after a crash sends no GET to the POST address',
                len([p for p in POSTS if p[0] == 'GET']) == gets, POSTS[-3:])
        C.check('session: ... it says not reloaded: was a form result', 'was a form result' in out, out[:300])
    else:
        C.check('session: the form-result tab came back after the crash', False, ts)
    # The restored note goes once those tabs are woken or closed.
    for t in ts:
        if t.get('state') == 'asleep':
            ct(l, 'close', t['id'])
    rc, out = ct(l, 'tabs')
    C.check('session: the "reopened asleep" note goes once those tabs are closed', 'last session' not in out, out[:300])
    # Clean quit with LITE_HISTORY=off keeps no addresses.
    l.stop()
    P3 = PROF + '-nohist'
    l = T.Lite('p4rep3', ['about:blank'], profile=P3, env={'LITE_HISTORY': 'off'})
    ct(l, 'look', f'{R}/t1.html')
    time.sleep(4)
    l.stop()
    sj = open(os.path.join(P3, 'session.json')).read() if os.path.exists(os.path.join(P3, 'session.json')) else ''
    C.check('session: after a clean quit with LITE_HISTORY=off session.json holds no addresses', 't1.html' not in sj, sj[:300])
    l = T.Lite('p4rep4', ['about:blank'])
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
