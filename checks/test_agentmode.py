#!/usr/bin/env python3
"""Checks for agent mode (26 December 2026), in the real browser, on local pages only.

  test_agentmode.py [first] [names] ...     (none named: all)

LITECTL=/path/to/litectl picks the build. Needs a screen (WAYLAND_DISPLAY). Each part
starts its own lite with a throwaway profile under tmp/ and quits it."""
import http.server, os, re, sys, threading, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import test_scorecard as T
from test_scorecard import Lite, check, rows

PORT = 18872
A, B = f"http://127.0.0.1:{PORT}", f"http://127.0.0.2:{PORT}"
SEEN = []      # (host, path) of every request the local server got

PAGES = {
    "/count": "<title>Count</title><button onclick=\"n.textContent=+n.textContent+1\">Count</button> <b id=n>0</b>",
    # Two copies of a search form, as on docs.python.org; two links to one place; and pairs that differ.
    "/pairs": "<title>Pairs</title>" + "<form action=/found><input aria-label='Quick search' name=q><button>Go</button></form>" * 2
              + "<p><a href=/count>Same place</a> <a href=/count>Same place</a> <a href=/count>Other place</a> <a href=/pairs>Other place</a>"
              + "<p><button onclick=\"o.textContent='one'\">Do it</button> <button onclick=\"o.textContent='two'\">Do it</button> <b id=o></b>"
              + "<form action=/found><input name=x value=1 type=hidden><button>Send</button></form><form action=/found><input name=x value=2 type=hidden><button>Send</button></form>",
    # A search box behind a Search link, as on Wikipedia's front page.
    "/hidden": "<title>Hidden</title><header><a href=/count>Home</a> <a href=/count id=s onclick=\"b.hidden=false;return false\">Search</a><div id=b hidden><form action=/found>"
               "<input type=search name=search aria-label='Search Harbourpedia'></form></div></header><p>Words</p>",
}


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        path, _, q = self.path.partition("?"); SEEN.append((self.headers.get("Host", ""), self.path))
        if path == "/slow": time.sleep(1.5)
        body = "<title>Slow</title><button onclick=\"this.after(' pressed')\">Press</button>" if path == "/slow" else f"<title>Found</title><p>Found: {q}</p>" if path == "/found" else PAGES.get(path)
        b = ("<!doctype html><meta charset=utf-8>" + (body or "Not here")).encode()
        self.send_response(200 if body else 404); self.send_header("Content-Type", "text/html; charset=utf-8"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)


def first():
    # A command straight after the first `open` of a cold start, on a page that takes 1.5 s to come.
    with Lite("am-first") as l:
        l("open", A + "/slow"); o = l("click", "Press")
        check("first: a click straight after a cold start's open waits for the page", l.code == 0 and "pressed" in o, o)


def names():
    with Lite("am-names") as l:
        P = A + "/pairs"
        o = l("steps", f"open {P}", 'fill "Quick search" rope', "click Go", "read"); check("names: two copies of one form: the first Go, said so", "Found: q=rope" in o and "do the same thing" in o, o)
        l("steps", f"open {P}", "query 'form:nth-of-type(2) input'"); o = l("steps", "fill css:form:nth-of-type(2)>input second", "click Go", "read"); check("names: the copy that was filled in is the one sent", "Found: q=second" in o, o)
        o = l("look", P, "click Same place"); check("names: two links to one address: clicked", l.code == 0 and "do the same thing" in o, o)
        for n in ("Other place", "Do it", "Send"):
            l("look", P); o = l("click", n); check(f"names: two '{n}' that do different things are refused", l.code == 1 and "2 controls have that name" in o, o)
        for a in (["fill", "Search Harbourpedia", "rope"], ["fill", "css:input[name=search]", "rope"]):
            l("look", A + "/hidden"); o = l(*a); m = re.search(r"next: litectl click (\d+)", o)
            check(f"names: fill {a[1]}: next: names the control that shows it", l.code == 1 and m and 'link "Search"' in o, o)
            if m: l("click", m[1]); o = l(*a); check("names: and after that click the fill works", l.code == 0, o)


ALL = ["first", "names"]
if __name__ == "__main__":
    for ip in ("127.0.0.1", "127.0.0.2"):
        s = http.server.ThreadingHTTPServer((ip, PORT), H); s.daemon_threads = True
        threading.Thread(target=s.serve_forever, daemon=True).start()
    for n in sys.argv[1:] or ALL: globals()[n]()
    print(f"{sum(rows)} of {len(rows)} passed"); sys.exit(0 if all(rows) else 1)
