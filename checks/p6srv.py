"""prod6 test server (local only). Serves on http://127.0.0.N:18863 for N = 1..9 (each
address is a site of its own for lite, so tabs on different addresses get their own web
process), in daemon threads, and logs every request in HITS (time, path).

  /agent?a=NAME&n=K[&g=1]  the tester's agent page (g=1: the button is just "Press") (runs/r84/breaker/tmp/server.py): a unique
                      marker MARKER-NAME-K-XYZ, a "Press NAME" button, a Note field and a
                      Save button; each press fetches /hit?page=agent-NAME-K&act=...
  /hit?...            records the hit (204)
  /plain?n=K          a small page (title "Plain K")
  /heavy?n=K          a page with some script work and 300 rows (slower to load)
  /slow?s=S           answers after S seconds
  /go?to=URL          a link to URL (for "navigated by someone else" checks)
"""
import html, http.server, threading, time, urllib.parse

PORT = 18863
HITS = []  # (time, path with query)
LOCK = threading.Lock()


def url(n, path):
    return f'http://127.0.0.{n}:{PORT}{path}'


AGENT_PAGE = """<!doctype html><html><head><title>Agent {a} job {n}</title></head><body>
<h1>Workbench {a}-{n}</h1>
<p id="marker">MARKER-{a}-{n}-XYZ</p>
<p id="state">clicks=0</p>
<label>Note <input id="note" name="note"></label>
<button id="go" onclick="hit('click')">{press}</button>
<button id="save" onclick="hit('save:'+document.getElementById('note').value)">Save</button>
<p id="saved"></p>
<script>
let c=0;
function hit(act){{ c++; document.getElementById('state').textContent='clicks='+c+' last='+act;
 if(act.startsWith('save:')) document.getElementById('saved').textContent='Saved '+act.slice(5);
 fetch('/hit?page=agent-{a}-{n}&act='+encodeURIComponent(act)); }}
</script></body></html>"""


class H(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def log_message(self, *a):
        pass

    def send(self, body, ctype='text/html; charset=utf-8', code=200):
        b = body.encode()
        try:
            self.send_response(code)
            self.send_header('content-type', ctype)
            self.send_header('content-length', str(len(b)))
            self.send_header('cache-control', 'no-store')
            self.end_headers()
            self.wfile.write(b)
        except OSError:
            pass

    def do_GET(self):
        with LOCK:
            HITS.append((time.time(), self.path))
        u = urllib.parse.urlparse(self.path)
        q = dict(urllib.parse.parse_qsl(u.query))
        if u.path == '/hit':
            return self.send('', code=204)
        if u.path == '/agent':
            # prod8: d=S answers after S seconds (a slow agent page, test_prod8_small 8).
            if q.get('d'):
                time.sleep(float(q['d']))
            # g=1: every agent's button is just "Press" (a click can land on any of them).
            a = html.escape(q.get('a', 'X'))
            press = 'Press' if q.get('g') == '1' else f'Press {a}'
            return self.send(AGENT_PAGE.format(a=a, n=html.escape(q.get('n', '0')), press=press))
        if u.path == '/plain':
            n = html.escape(q.get('n', '0'))
            return self.send(f'<title>Plain {n}</title><h1>Plain page {n}</h1><p>PLAIN-{n}</p>')
        if u.path == '/heavy':
            n = html.escape(q.get('n', '0'))
            rows = ''.join(f'<p>Row {i} of heavy {n}</p>' for i in range(300))
            js = '<script>let x=0;for(let i=0;i<3e6;i++)x+=i;window.big=new Array(2e5).fill(n=1);</script>'
            return self.send(f'<title>Heavy {n}</title><h1>Heavy {n}</h1>{rows}{js}')
        if u.path == '/slow':
            time.sleep(float(q.get('s', '2')))
            return self.send('<title>Slow</title><p>SLOW-DONE</p>')
        if u.path == '/go':
            to = html.escape(q.get('to', '/plain'))
            return self.send(f'<title>Go</title><a id=l href="{to}">Go there</a>')
        # prod6 smaller items (test_prod6_small.py).
        if u.path == '/dlpage':
            return self.send('<title>download</title><a href="/dl">Get file</a>')
        if u.path == '/dl':
            b = b'prod6 download test\n'
            self.send_response(200)
            self.send_header('content-type', 'application/octet-stream')
            self.send_header('content-disposition', 'attachment; filename="p6-test.bin"')
            self.send_header('content-length', str(len(b)))
            self.end_headers()
            self.wfile.write(b)
            return
        if u.path == '/popup':
            return self.send('<title>popup</title><button onclick="window.open(\'/plain?n=pop\')">Open popup</button>')
        if u.path == '/select':
            return self.send('<title>select</title><form><label>Country <select name=c id=c>'
                             '<option value="">Choose</option><option>United Kingdom</option><option>United States</option>'
                             '<option>France</option></select></label></form>')
        if u.path == '/ship':
            return self.send('<title>ship</title><h3>Billing</h3><label>Email <input id=be name=be></label>'
                             '<h3>Shipping</h3><label>Email <input id=se name=se></label>')
        if u.path == '/slowload':
            # A page that keeps loading: its body is sent after s seconds.
            time.sleep(float(q.get('s', '6')))
            return self.send('<title>late</title><p>LATE</p>')
        # prod8 (test_prod8_urls.py): a small GET form; sending it hits /hit with page=form-N.
        if u.path == '/formpage' or u.path.startswith('/formpage/'):
            # /formpage/N (no '=' in the address) or /formpage?n=N.
            n = html.escape(u.path[10:] if u.path.startswith('/formpage/') else q.get('n', '0'))
            return self.send(f'<title>Form {n}</title><h1>FORM-{n}</h1><form action="/hit" method="get">'
                             f'<input type=hidden name=page value="form-{n}"><label>Thing <input name=thing></label>'
                             '<button>Send it</button></form>')
        # prod8: the same form, but its body comes after s seconds (a page still loading
        # that has a Thing field of its own: a form run on it is a wrong landing).
        if u.path == '/slowform':
            time.sleep(float(q.get('s', '5')))
            return self.send('<title>Slow form</title><h1>SLOWFORM</h1><form action="/hit" method="get">'
                             '<input type=hidden name=page value="slow"><label>Thing <input name=thing></label>'
                             '<button>Send it</button></form>')
        # prod8 (mem10.py): a page that keeps about mb MB of script memory alive and has
        # a big DOM, to stand in for a heavy site without loading outside servers.
        if u.path == '/fat':
            n = html.escape(q.get('n', '0'))
            mb = int(q.get('mb', '40'))
            rows = ''.join(f'<div class=r>Row {i} of fat {n} <span>cell</span></div>' for i in range(2000))
            js = ('<script>window.keep=[];for(let i=0;i<%d;i++){window.keep.push(new Float64Array(131072).fill(i));}'
                  'setInterval(()=>{document.title="Fat %s "+(Date.now()%%1000)},2000);</script>' % (mb, n))
            return self.send(f'<title>Fat {n}</title><h1>FAT-{n}</h1>{rows}{js}')
        # prod8: a page that reloads itself 1.5 s after Save is pressed (tester 5 item 7).
        if u.path == '/reloader':
            return self.send('<title>reloader</title><p id=m>RELOADER</p><label>Note <input id=note></label>'
                             '<button onclick="fetch(\'/hit?page=reloader&act=save\');setTimeout(()=>location.reload(),1500)">Save</button>')
        # prod9 (test_prod9_human H3): a long page that reports where it is scrolled to.
        if u.path == '/long':
            rows = ''.join(f'<p style="margin:0;height:20px">Line {i}</p>' for i in range(600))
            return self.send('<title>Long</title><h1>LONG</h1>' + rows +
                             '<script>let t;addEventListener("scroll",()=>{clearTimeout(t);t=setTimeout(()=>fetch("/hit?page=long&y="+Math.round(scrollY)),150)})</script>')
        # prod9 (test_prod9_small 6): a page that empties its Note field ms after it is
        # typed in (a page resetting or reloading between a fill and the next step).
        if u.path == '/resetter':
            ms = int(q.get('ms', '0'))
            return self.send('<title>resetter</title><p>RESETTER</p><label>Note <input id=note></label>'
                             '<script>let done=0;document.getElementById("note").addEventListener("input",e=>{if(!done){done=1;'
                             'setTimeout(()=>{e.target.value=""},%d)}})</script>'
                             '<button onclick="fetch(\'/hit?page=resetter&note=\'+encodeURIComponent(document.getElementById(\'note\').value))">Save</button>' % ms)
        # prod9 (test_prod9_small 5): a two-step form whose body comes after s seconds.
        if u.path == '/wiz':
            time.sleep(float(q.get('s', '5')))
            n = html.escape(q.get('n', '0'))
            return self.send(f'<title>Wiz {n}</title><h1>WIZ-{n}</h1><form action="/hit" method="get">'
                             f'<input type=hidden name=page value="wiz-{n}">'
                             '<div id=s1><label>Thing <input name=thing></label>'
                             '<button type=button onclick="s1.hidden=true;s2.hidden=false">Next</button></div>'
                             '<div id=s2 hidden><label>Colour <input name=colour></label><button>Send it</button></div></form>')
        return self.send('<title>Not found</title>nope', code=404)


_started = False


def serve():
    global _started
    if _started:
        return
    _started = True
    for n in range(1, 10):
        s = http.server.ThreadingHTTPServer((f'127.0.0.{n}', PORT), H)
        s.daemon_threads = True
        threading.Thread(target=s.serve_forever, daemon=True).start()


def hits(prefix):
    with LOCK:
        return [p for _, p in HITS if p.startswith(prefix)]
