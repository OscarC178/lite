#!/usr/bin/env python3
"""Checks for the scorecard fixes (26 December 2026), in the real browser.

  test_scorecard.py [colon] [memory] [opener] [quick] [replies]     (none named: all)

LITECTL=/path/to/litectl picks the build (its own run.sh is used), so the same file can be
run on an older build to show what failed there. Needs a screen (WAYLAND_DISPLAY). Each
part starts its own lite with a throwaway profile under tmp/ and quits it."""
import functools, http.server, os, re, subprocess as sp, sys, tempfile, threading, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CTL = os.environ.get("LITECTL", ROOT + "/target/release/litectl")
PORT = 18871
rows = []


def check(what, ok, got=""):
    rows.append(bool(ok))
    print(("PASS " if ok else "FAIL ") + what + ("" if ok else "\n     got: " + str(got)[:500].replace("\n", " | ")), flush=True)


def big(n):  # a page with many controls inside hidden menus (Wikipedia's front page has 2,800 elements)
    return "<title>Big</title><h1>Big</h1>" + "".join(f"<div hidden><ul><li><a href='#{i}'><span>Hidden {i}</span></a></li></ul></div>" for i in range(n)) + "<button onclick=\"this.after(' pressed')\">Press</button>"


PAGES = {
    "/first": "<title>First</title><button onclick=\"n.textContent=+n.textContent+1\">Count</button> <b id=n>0</b> <a href=/second target=_blank>Open second</a>",
    "/second": "<title>Second</title><p>Second page</p>",
    "/table": "<title>Table</title><h1>Table</h1><select aria-label=Kind><option>All<option selected>Kayak<option>Yacht</select><table><tr><th>Name<th>Price</tr>"
              + "".join(f"<tr><td>Boat {i}<td>£{i}</tr>" for i in range(5)) + "</table><button disabled>Next page</button><button onclick=\"document.querySelector('h1').textContent='Changed'\">Change</button>",
    "/toast": "<title>Toast</title><main><p>Main words</p><button onclick=\"t.textContent='Saved in the corner'\">Save</button></main><div id=t></div>",
    "/twice": "<title>Twice</title>" + "<form action=/first><label>Quick search <input type=text name=q></label></form>" * 2,
    "/big": big(1500),
    # 300 timers of 1.4 s, and a line that changes all the time: adverts and tracking.
    "/adverts": "<title>Adverts</title><p>Story text</p><i id=c></i><script>for(let i=0;i<300;i++)setTimeout(()=>{},1400);setInterval(()=>{c.textContent=Date.now()},40)</script>",
}


class H(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        p = PAGES.get(self.path.split("?")[0])
        if p is None: return super().do_GET()
        b = ("<!doctype html><meta charset=utf-8>" + p).encode()
        self.send_response(200); self.send_header("Content-Type", "text/html; charset=utf-8"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)


class Lite:
    """One lite, started by litectl itself as an agent would."""
    def __init__(self, name, unit=None):
        os.makedirs(ROOT + "/tmp", exist_ok=True)
        d = tempfile.mkdtemp(prefix=name + "-", dir=ROOT + "/tmp"); self.unit = unit or "lite-sc-" + name
        for x in ("rt", "prof", "dl"): os.mkdir(d + "/" + x)
        self.log = d + "/rt/lite.log"
        self.env = dict(os.environ, LITE_UNIT=self.unit, LITE_RUNTIME_DIR=d + "/rt", LITE_PROFILE=d + "/prof", LITE_DOWNLOAD_DIR=d + "/dl", LITE_SESSION="t",
                        LITE_BLOCKED_SITES=d + "/blocked.json", LITE_CONFIRM_OFF=d + "/confirm-off.json", LITE_SIGNED_PROFILE=d + "/signed")  # never the person's own
    def __call__(self, *a):
        t = time.time(); r = sp.run([CTL, *a], env=self.env, capture_output=True, text=True, timeout=60); self.ms = (time.time() - t) * 1000; self.code = r.returncode
        return r.stdout
    def pages(self):
        """Web page processes alive in the unit."""
        cg = sp.run(["systemctl", "--user", "show", "-P", "ControlGroup", self.unit], capture_output=True, text=True).stdout.strip(); n = 0
        for root, _, _ in os.walk("/sys/fs/cgroup" + cg):
            for p in open(root + "/cgroup.procs").read().split():
                try: n += open(f"/proc/{p}/comm").read().startswith("WebKitWebP")
                except OSError: pass
        return n
    def __enter__(self): return self
    def __exit__(self, *a):
        self("quit"); time.sleep(.7); sp.run(["systemctl", "--user", "stop", self.unit + ".service"], stderr=sp.DEVNULL)


A, B, C = f"http://127.0.0.1:{PORT}", f"http://127.0.0.2:{PORT}", f"http://127.0.0.3:{PORT}"


def colon():
    with Lite("colon") as l:
        U = A + "/colon.html"; l("look", U)
        for a, want in ((["click", "Done: Buy rope"], "done true"), (["click", "Slot: 10"], "clicked 10"), (["hover", "Menu: tools"], "hovered"), (["fill", "Region:", "North"], "filled")):
            o = l(*a); check("colon: " + " ".join(a), l.code == 0 and want in o, o)
        o = l("steps", f"open {U}", 'click "Done: Buy rope"', "click Slot: 10", "hover Menu: tools", "fill Region: North", "read")
        check("colon: the same inside steps", l.code == 0 and "done true" in o and "clicked 10" in o, o)


def memory():
    # A unit name that does not start with "lite", as the scorecard used.
    with Lite("memory", "scorecard-lite-check") as l:
        l("look", A + "/first"); time.sleep(1)
        check("memory: one page process for an agent's first page", l.pages() <= 2, l.pages())
        for i in range(3):
            for s in (B, C, A): l("look", s + "/big"); time.sleep(1.2)
        time.sleep(5); n = l.pages()
        check("memory: at most 3 page processes after nine moves between sites (page, spare, one on its way out)", n <= 3, n)


def opener():
    # Web test 9: look at a tab the page opened, come back, and find the work still there.
    with Lite("opener") as l:
        l("look", A + "/first"); l("click", "Count"); l("click", "Count"); o = l("click", "Open second"); time.sleep(1)
        m = re.search(r"opened: tab (\d+)", o); first = re.search(r"^(\d+) ", l("tabs"), re.M)
        check("opener: the click names the tab it opened", m, o)
        if not m: return
        l("tab", m[1]); check("opener: the second tab reads", "Second page" in l("read"))
        time.sleep(9)  # several passes of the memory rule
        o = l("tab", first[1]) + l("read"); check("opener: the first tab kept its count of 2", re.search(r"Count\s*2", o), o)


def quick():
    with Lite("quick") as l:
        l("look", A + "/first")
        l("look", A + "/adverts"); t = min((l("look", A + "/adverts"), l.ms)[1] for _ in range(3))
        check(f"quick: a page with 300 advert timers is read in under 1.1 s ({t:.0f} ms)", t < 1100, t)
        l("look", A + "/big"); o = l("click", "Press")
        check(f"quick: a click on a page with 1,500 hidden links ({l.ms:.0f} ms)", "pressed" in o and l.ms < 250, o + str(l.ms))


def replies():
    with Lite("replies") as l:
        o = l("look", A + "/table"); check("replies: a table row is one line in look", "Boat 3 £3" in o, o)
        o = l("steps", "click Change", "read"); check("replies: a step followed by read does not list the change twice", o.count("Changed") == 1, o)
        o = l("read"); check("replies: a select reads as its chosen option only", "Kayak" in o and "Yacht" not in o, o)
        o = l("steps", "read", 'click "Next page"', "read"); f = o.split("\n")
        check("replies: a failed step's first line gives the reason", f[0].startswith("error:") and "disabled" in f[0] and f[1].startswith("next:"), "\n".join(f[:3]))
        l("steps", "reload", "read"); check("replies: reload is a step", l.code == 0)
        o = l("steps", f"open {A}/toast", "click Save", "read"); check("replies: a message outside the main part is still given before a read", "Saved in the corner" in o, o)
        o = l("steps", f"open {A}/twice", "fill Quick search shlex.join", "read"); check("replies: one search box drawn twice takes the first", l.code == 0, o)
        o = l("read", "--section", "shlex.join"); check("replies: a heading not found says how to find the words", 'next: litectl find "shlex.join"' in o, o)
        l("quit"); l("quit"); check("replies: quit twice is not a failure", l.code == 0)


if __name__ == "__main__":
    for ip in ("127.0.0.1", "127.0.0.2", "127.0.0.3"):
        s = http.server.ThreadingHTTPServer((ip, PORT), functools.partial(H, directory=ROOT + "/tests/fixtures")); s.daemon_threads = True
        threading.Thread(target=s.serve_forever, daemon=True).start()
    for n in sys.argv[1:] or ["colon", "memory", "opener", "quick", "replies"]: globals()[n]()
    print(f"{sum(rows)} of {len(rows)} passed"); sys.exit(0 if all(rows) else 1)
