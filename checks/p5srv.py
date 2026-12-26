"""prod5 test server: pages for the prod5 tests, built in, plus slow endpoints.

Serves on http://127.0.0.1:18862 (and 127.0.0.2) in daemon threads:
  /slow?s=N   answers after N seconds (title "Slow N")
  /never      never answers within the test (sleeps 300 s)
  /hit/NAME   records NAME in HITS and answers a small page "Hit NAME"
  /dl.csv     a CSV sent as an attachment (report.csv)
  /post       POST form answer page (busy=1 in the form: the answer page then hangs)
  /p/NAME     one of the pages in PAGES below
"""
import http.server, threading, time, urllib.parse

PORT = 18862
A = f'http://127.0.0.1:{PORT}'
B = f'http://127.0.0.2:{PORT}'
HITS = []

PAGES = {
    # fault 2: a link named Go3 that appears 2.5 s after load (goes to /hit/A) ...
    'late': '<title>Late page</title><h1>Late</h1><p>Wait for it.</p><script>setTimeout(()=>{const a=document.createElement("a");a.href="/hit/A";a.textContent="Go3";document.body.appendChild(a)},2500)</script>',
    # ... and another page whose Go3 is there at once (goes to /hit/B).
    'other': '<title>Other page</title><h1>Other</h1><a href="/hit/B">Go3</a>',
    # fault 2: each look must get its own marker back.
    'mark': '<title>Mark</title><h1 id=h>Marker</h1><p id=r></p><script>const n=new URLSearchParams(location.search).get("n");document.getElementById("h").textContent="Marker "+n;setTimeout(()=>{document.getElementById("r").textContent="Ready "+n},2000)</script>',
    # fault 7a: a link named 7 among others.
    'seven': '<title>Numbers</title><a href="/hit/one">1</a> <a href="/hit/seven">7</a> <a href="/hit/twelve">12</a><p>Pick one.</p>',
    # fault 7b: shows "Buy now", named "Close".
    'buy': '<title>Shop</title><h1>Shop</h1><button aria-label="Close" onclick="fetch(\'/hit/buy\')">Buy now</button> <button onclick="fetch(\'/hit/cancel\')">Cancel</button><p>Items</p>',
    # fault 7b, a real second candidate: two controls show "Buy now".
    'buy2': '<title>Shop 2</title><button aria-label="Close" onclick="fetch(\'/hit/buy\')">Buy now</button> <a href="/hit/buy2">Buy now</a>',
    # fault 7c: "Delete all" at once; an exact "Delete" 2 s later.
    'del': '<title>Delete late</title><button onclick="fetch(\'/hit/delall\')">Delete all</button><script>setTimeout(()=>{const b=document.createElement("button");b.textContent="Delete";b.onclick=()=>fetch("/hit/del");document.body.appendChild(b)},2000)</script>',
    # fault 7c: only "Delete all", ever.
    'delonly': '<title>Delete only all</title><button onclick="fetch(\'/hit/delall\')">Delete all</button>',
    # fault 5: a link that downloads.
    'dl': '<title>Reports</title><a href="/dl.csv">Get report</a>',
    # fault 6: a page that tries to take its tab to a local file.
    'tofile': '<title>To file</title><p>Going</p><script>setTimeout(()=>{location.href="file:///etc/hostname"},300)</script>',
    # fault 6: history counts.
    'count': '<title>Count me</title><p>Counted page</p>',
    # fault 4: a page whose own script keeps the main thread busy for 60 s after load.
    'busy': '<title>Busy page</title><h1>Busy</h1><p>Busy text here</p><script>addEventListener("load",()=>setTimeout(()=>{const t=Date.now()+60000;while(Date.now()<t){}},200))</script>',
    # fault 4a: a form whose answer page can hang.
    'form': '<title>Form</title><form method=post action="/post"><input name=q value=x><input type=hidden name=busy value=1><button>Send</button></form>',
    'plain': '<title>Plain</title><h1>Plain page</h1><p>Nothing here.</p>',
}


class H(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def log_message(self, *a):
        pass

    def send(self, body, ctype='text/html; charset=utf-8', code=200, extra=()):
        b = body.encode() if isinstance(body, str) else body
        try:
            self.send_response(code)
            self.send_header('content-type', ctype)
            self.send_header('content-length', str(len(b)))
            for k, v in extra:
                self.send_header(k, v)
            self.end_headers()
            self.wfile.write(b)
        except OSError:
            pass

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        q = urllib.parse.parse_qs(u.query)
        if u.path == '/slow':
            s = float(q.get('s', ['1'])[0])
            time.sleep(s)
            return self.send(f'<title>Slow {int(s)}</title><h1>Slow page {int(s)}</h1><p>Arrived after {int(s)} s.</p>')
        if u.path == '/never':
            time.sleep(300)
            return self.send('<title>Never</title>late')
        if u.path.startswith('/hit/'):
            HITS.append(u.path[5:])
            return self.send(f'<title>Hit {u.path[5:]}</title><p>Hit {u.path[5:]}</p>')
        if u.path == '/dl.csv':
            return self.send('a,b\n1,2\n', 'text/csv', extra=[('content-disposition', 'attachment; filename="report.csv"')])
        if u.path.startswith('/p/'):
            name = u.path[3:].split('.')[0]
            if name in PAGES:
                return self.send(PAGES[name])
        return self.send('<title>Not found</title>nope', code=404)

    def do_POST(self):
        n = int(self.headers.get('content-length', '0') or 0)
        body = urllib.parse.parse_qs(self.rfile.read(n).decode())
        HITS.append('post')
        busy = body.get('busy', ['0'])[0] == '1'
        # The answer page: with busy=1 it hangs for good 1 s after load (a stuck page).
        js = '<script>setTimeout(()=>{while(true){}},1000)</script>' if busy else ''
        return self.send(f'<title>Answer</title><h1>Form answer</h1><p>You sent {body.get("q", [""])[0]}</p>{js}')


_started = False


def serve():
    global _started
    if _started:
        return
    _started = True
    for ip in ('127.0.0.1', '127.0.0.2'):
        s = http.server.ThreadingHTTPServer((ip, PORT), H)
        s.daemon_threads = True
        threading.Thread(target=s.serve_forever, daemon=True).start()
