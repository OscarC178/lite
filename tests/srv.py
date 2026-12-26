#!/usr/bin/env python3
"""Local test server for the round-2 tests (tests/r2.py). Listens on 127.0.0.1 only.

  python3 -I tests/srv.py PORT [OTHER_PORT]

OTHER_PORT is the port of a second copy, used to make cross-origin iframes.
Routes:
  /form            POST form to /order, a GET search form, and a POST form to /order303
  /order (POST)    counts the order, answers "Order N" with a link to /next
  /order303 (POST) counts, then 303 to /done (a plain GET page)
  /search?q=       GET results page
  /next, /done     plain pages
  /count           JSON {"order": n, "order303": n}
  /popups          links and buttons that try to open other addresses in new windows
  /editor          two iframe editors: same-origin (/frame) and cross-origin (OTHER_PORT/frame)
  /frame           a contenteditable editor that types or fakes typing on postMessage
  /slow?ms=N&t=T   a page whose body says T, sent after N ms (page change tests)
  /waitpage        same as tests/fixtures/waits.html but over http (JavaScript-off tests)
Round 3 (tests/r3.py):
  /light?out=ORIGIN&own=ORIGIN  page with three scripts: from ORIGIN out, ORIGIN own and itself,
                   plus an inline one; each writes "ran NAME" into the page; and a text box
  /s.js?n=NAME     the script those load
  /go?to=URL       a plain page with a link to URL
  /autopost        a page that sends a POST form to /bot by itself on load (like a bot check)
  /bot (POST)      counts, answers a plain page; GET /bot answers a plain page too
  /autotype        a page that types into its own text box on load (trusted input, no person)
  /clickpost       a button; 300 ms after a click the page sends a POST form to /bot
A third argument binds to that address instead of 127.0.0.1 (e.g. 127.0.0.2).
Page text is test data only.
"""
import http.server, json, sys, time, urllib.parse, threading, os

PORT = int(sys.argv[1])
OTHER = int(sys.argv[2]) if len(sys.argv) > 2 else PORT
BIND = sys.argv[3] if len(sys.argv) > 3 else '127.0.0.1'
COUNT = {'order': 0, 'order303': 0, 'bot': 0}
LOCK = threading.Lock()
FIX = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'fixtures')


def page(title, body):
    return f'<!doctype html><meta charset="utf-8"><title>{title}</title>{body}'


FORM = page('Form', '''<h1>Shop</h1>
<form method="post" action="/order"><input name="item" aria-label="Item" value="tea"><button>Order</button></form>
<form method="post" action="/order303"><input name="item" aria-label="Item 303" value="cake"><button>Order and redirect</button></form>
<form method="get" action="/search"><input name="q" aria-label="Search" value="lite"><button>Search</button></form>''')

POPUPS = page('Popups', '''<h1>Popups</h1>
<a href="file:///etc/hostname" target="_blank">Blank file link</a>
<a href="FILE:///etc/hostname" target="_blank">Blank FILE link</a>
<a href="data:text/html,<h1>DATA PAGE</h1>" target="_blank">Blank data link</a>
<a href="javascript:document.title=1" target="_blank">Blank javascript link</a>
<a id="bl" href="#" target="_blank">Blank blob link</a>
<a href="https://example.com/" target="_blank">Blank https link</a>
<button onclick="window.open('file:///etc/hostname')">Open file</button>
<button onclick="window.open('FILE:///etc/hostname')">Open FILE</button>
<button onclick="window.open('data:text/html,<h1>DATA PAGE</h1>')">Open data</button>
<button onclick="window.open('javascript:document.title=1')">Open javascript</button>
<button onclick="window.open(URL.createObjectURL(new Blob(['<h1>BLOB PAGE</h1>'],{type:'text/html'})))">Open blob</button>
<button onclick="window.open('https://example.com/')">Open https</button>
<p id="mark">ORIGINAL PAGE</p>
<script>document.getElementById('bl').href = URL.createObjectURL(new Blob(['<h1>BLOB PAGE</h1>'], {type: 'text/html'}));</script>''')

EDITOR = page('Editors', f'''<h1>Two iframe editors</h1>
<iframe id="same" src="/frame" style="width:400px;height:120px"></iframe>
<iframe id="cross" src="http://127.0.0.1:{OTHER}/frame" style="width:400px;height:120px"></iframe>
<p id="echo">none</p>
<script>
addEventListener('message', (e) => {{ if (typeof e.data === 'string' && e.data.startsWith('echo:')) document.getElementById('echo').textContent = e.data; }});
function ask(which, what) {{ document.getElementById(which).contentWindow.postMessage(what, '*'); }}
</script>''')

# The frame types into its own editor with execCommand (a trusted input event, the way
# a real keyboard edit looks to the page), or dispatches a synthetic one (untrusted).
FRAME = page('Frame', '''<div id="ed" contenteditable="true" style="min-height:80px;border:1px solid #888"></div>
<script>
const ed = document.getElementById('ed');
addEventListener('message', (e) => {
  if (e.data === 'type') { ed.focus(); document.execCommand('insertText', false, 'draft text kept'); }
  if (e.data === 'fake') { ed.textContent = 'fake'; ed.dispatchEvent(new InputEvent('input', {bubbles: true})); ed.dispatchEvent(new InputEvent('beforeinput', {bubbles: true})); }
  if (e.data === 'echo') parent.postMessage('echo:' + ed.textContent, '*');
});
</script>''')


def light_page(out, own):
    return page('Light test', f'''<h1>Light test</h1><p id="log">scripts:</p>
<textarea aria-label="Draft" rows="2"></textarea>
<script>document.getElementById('log').textContent += ' ran inline';</script>
<script src="{out}/s.js?n=out"></script>
<script src="{own}/s.js?n=own"></script>
<script src="/s.js?n=self"></script>''')


AUTOPOST = page('Checking', '''<h1>Checking your browser</h1>
<form id="f" method="post" action="/bot"><input type="hidden" name="t" value="1"></form>
<script>setTimeout(() => document.getElementById('f').submit(), 200);</script>''')

AUTOTYPE = page('Self typing', '''<h1>Self typing</h1><textarea id="t" aria-label="Box"></textarea>
<script>setTimeout(() => { const t = document.getElementById('t'); t.focus(); document.execCommand('insertText', false, 'typed by the page'); }, 200);</script>''')

CLICKPOST = page('Click post', '''<h1>Click post</h1>
<form id="f" method="post" action="/bot"><input type="hidden" name="t" value="2"></form>
<button onclick="setTimeout(() => document.getElementById('f').submit(), 300)">Send later</button>''')


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def send(self, body, code=200, ctype='text/html; charset=utf-8', extra=None):
        b = body.encode()
        self.send_response(code)
        self.send_header('Content-Type', ctype)
        self.send_header('Content-Length', str(len(b)))
        self.send_header('Cache-Control', 'no-store')
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(b)

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        q = urllib.parse.parse_qs(u.query)
        p = u.path
        if p == '/form':
            return self.send(FORM)
        if p == '/light':
            return self.send(light_page(q.get('out', [''])[0], q.get('own', [''])[0]))
        if p == '/s.js':
            n = q.get('n', ['x'])[0][:10]
            return self.send(f"document.getElementById('log').textContent += ' ran {n}';", ctype='text/javascript')
        if p == '/go':
            to = q.get('to', [''])[0]
            return self.send(page('Go', f'<h1>Go</h1><a id="go" href="{to}">Go to the light page</a>'))
        if p == '/autopost':
            return self.send(AUTOPOST)
        if p == '/autotype':
            return self.send(AUTOTYPE)
        if p == '/clickpost':
            return self.send(CLICKPOST)
        if p == '/bot':
            return self.send(page('Bot page', '<h1>Bot page by GET</h1>'))
        if p == '/search':
            return self.send(page('Search', f'<h1>Results for {q.get("q", [""])[0][:40]}</h1><a href="/next">Next page</a>'))
        if p == '/next':
            return self.send(page('Next', '<h1>Next page</h1><p>Plain page after the order.</p>'))
        if p == '/done':
            return self.send(page('Done', '<h1>Done page</h1><p>Order received (after redirect).</p>'))
        if p == '/count':
            with LOCK:
                return self.send(json.dumps(COUNT), ctype='application/json')
        if p == '/popups':
            return self.send(POPUPS)
        if p == '/editor':
            return self.send(EDITOR)
        if p == '/frame':
            return self.send(FRAME)
        if p == '/slow':
            time.sleep(int(q.get('ms', ['500'])[0]) / 1000)
            t = q.get('t', ['Slow page'])[0][:60]
            return self.send(page(t, f'<h1>{t}</h1><p>{t} body</p>'))
        if p.startswith('/fx/'):
            # A fixture file served over http (JavaScript-off tests need http pages).
            name = os.path.basename(p)
            try:
                return self.send(open(os.path.join(FIX, name)).read())
            except OSError:
                pass
        self.send('not found', 404, 'text/plain')

    def do_POST(self):
        n = int(self.headers.get('Content-Length') or 0)
        self.rfile.read(n)
        p = urllib.parse.urlparse(self.path).path
        if p == '/order':
            with LOCK:
                COUNT['order'] += 1
                c = COUNT['order']
            return self.send(page(f'Order {c}', f'<h1>Order {c}</h1><p>Thank you.</p><a href="/next">Next page</a>'))
        if p == '/bot':
            with LOCK:
                COUNT['bot'] += 1
                c = COUNT['bot']
            return self.send(page(f'Welcome {c}', f'<h1>Welcome {c}</h1><p>The real page.</p>'))
        if p == '/order303':
            with LOCK:
                COUNT['order303'] += 1
            self.send_response(303)
            self.send_header('Location', '/done')
            self.send_header('Content-Length', '0')
            self.end_headers()
            return
        self.send('not found', 404, 'text/plain')


http.server.ThreadingHTTPServer((BIND, PORT), H).serve_forever()
