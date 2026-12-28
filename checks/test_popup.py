#!/usr/bin/env python3
"""Checks for a person's window (27 December 2026): real pop-ups, keys, the address bar.

  test_popup.py [opener] [signin] [links] [closed] [rounds] [agent] [listed] [off] [keys] [bar]   (none named: all)

LITECTL=/path/to/litectl picks the build. Local pages only. Needs a hidden sway screen
(WAYLAND_DISPLAY): the presses are real key and mouse events (realinput.py)."""
import http.server, json, os, re, socket, subprocess as sp, sys, threading, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import test_scorecard as T
from test_scorecard import check, rows
from realinput import Input

A, B = "http://127.0.0.1:18881", "http://127.0.0.2:18882"     # the site, and the sign-in site: another host and port
SEEN = []
WIDE = "style='position:fixed;left:0;top:0;width:100vw;height:40vh'"
SAY = "<p id=o>waiting</p><script>onmessage=e=>{o.textContent='got '+e.data+' from '+e.origin;if(e.source)e.source.postMessage('thanks','*')}</script>"
TELL = "<script>document.title=opener?'has opener':'no opener'</script><p>Window page</p>"
PAGES = {
    # Tries again by itself when window.open() gives nothing back, as sign-in buttons do.
    "/site": f"<title>Site</title><button {WIDE} onclick=\"w=null;for(let i=0;i<3&&!w;i++)w=window.open('{B}/login','_blank','popup,width=500,height=600');r.textContent=w?'window':'null'\">Sign in with Gadget</button><div style='margin-top:45vh'><p id=r>none</p>{SAY}</div>",
    "/login": "<title>Login</title><p id=s>sign in here</p><script>onmessage=e=>{s.textContent=e.data;setTimeout(()=>window.close(),300)};setTimeout(()=>opener&&opener.postMessage('token-42','*'),1200)</script>",
    "/stay": f"<title>Stay</title><button {WIDE} onclick=\"w=window.open('/tell');r.textContent=w?'window':'null'\">Open</button><p id=r style='margin-top:45vh'>none</p>",
    "/tell": TELL,
    "/plain": f"<title>Plain</title><a {WIDE} href=/tell target=_blank>Go</a>",
    "/rel": f"<title>Rel</title><a {WIDE} href=/tell target=_blank rel=opener>Go</a>",
    "/named": f"<title>Named</title><a {WIDE} href=/tell target=helper>Go</a>",
    "/noop": f"<title>Noop</title><a {WIDE} href=/tell target=_blank rel=noopener>Go</a>",
    "/post": f"<title>Post</title><form action=/posted method=post target=pay><input type=hidden name=sum value=12><button {WIDE}>Pay page</button></form>",
    "/tolisted": f"<title>To listed</title><button {WIDE} onclick=\"window.open('http://127.0.0.3:18881/login')\">Go</button>",
    "/later": f"<title>Later</title><button {WIDE} onclick=\"w=window.open('');setTimeout(()=>w.location='http://127.0.0.3:18881/login',300)\">Go</button>",
    "/toother": f"<title>To other</title><button {WIDE} onclick=\"window.open('http://127.0.0.4:18881/login')\">Go</button>",
    "/prov-site": f"<title>ProvSite</title><button {WIDE} onclick=\"window.open('http://127.0.0.3:18881/prov-login','_blank','popup,width=500,height=600')\">Sign in with Provider</button><div style='margin-top:45vh'><p id=o>waiting</p><script>onmessage=e=>{{document.cookie='site=ok; Path=/';document.title='got '+e.data;o.textContent='got '+e.data;if(e.source)e.source.postMessage('thanks','*')}}</script></div>",
    "/prov-login": "<title>ProvLogin</title><p>provider</p><script>localStorage.setItem('pk','pv');onmessage=e=>setTimeout(()=>window.close(),250);setTimeout(()=>opener&&opener.postMessage('token-42','*'),400)</script>",
    "/prov-who": "<title>ProvWho</title><p id=c>Cookie: __COOKIE__</p><p id=k>Kept: checking</p><script>k.textContent='Kept: '+(localStorage.getItem('pk')||'nothing')</script>",
    "/site-who": "<title>SiteWho</title><p id=c>Cookie: __COOKIE__</p>",
    # A page that keeps every key for itself, with a field that has the focus.
    "/greedy": "<title>Greedy</title><input id=f autofocus style='position:fixed;left:0;top:0;width:100vw;height:40vh'><p id=k style='margin-top:45vh'>keys:</p><script>for(const t of ['keydown','keypress','keyup'])addEventListener(t,e=>{e.preventDefault();e.stopImmediatePropagation()},true)</script>",
    "/one": "<title>One</title><p>Page one</p>", "/two": "<title>Two</title><p>Page two</p>",
}


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def out(self, p, headers=()):
        b = ("<!doctype html><meta charset=utf-8>" + p).encode(); self.send_response(200 if p else 404)
        self.send_header("Content-Type", "text/html; charset=utf-8"); self.send_header("Content-Length", str(len(b)))
        for k, v in headers: self.send_header(k, v)
        self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        path = self.path.split("?")[0]
        SEEN.append((self.headers["Host"], self.path))
        p = PAGES.get(path, "").replace("__COOKIE__", self.headers.get("Cookie") or "none")
        hdrs = [("Set-Cookie", "prov=secret; Path=/")] if path == "/prov-login" else []
        self.out(p, hdrs)
    def do_POST(self):
        b = self.rfile.read(int(self.headers["Content-Length"] or 0)).decode(); SEEN.append((self.headers["Host"], self.path + " " + b)); self.out(TELL + f"<p>posted {b}</p>")


class Lite(T.Lite):
    """A person's lite: commands carry no session. `ui`: lite's own report, by its socket."""
    def __init__(self, name, **env):
        super().__init__("pop" + name); del self.env["LITE_SESSION"]; self.env.pop("LITE_AGENT_ONLY", None); self.env.update(env); self.dir = os.path.dirname(self.env["LITE_RUNTIME_DIR"])
    def ui(self, cmd, *args):
        s = socket.socket(socket.AF_UNIX); s.settimeout(10); s.connect(self.env["LITE_RUNTIME_DIR"] + "/ctl.sock")
        s.sendall((json.dumps({"cmd": cmd, "args": list(args)}) + "\n").encode()); return json.loads(s.makefile().readline())
    def bar(self): return self.ui("ui-addr")
    def all(self):
        """Every tab's full record (the reply comes in pages)."""
        out = {}
        while True:
            v = self.ui("tabs", "--long", *(["--from", str(len(out) + 1)] if out else [])); n = len(out); out |= {t["id"]: t for t in v["tabs"]}
            if len(out) >= v["total"] or len(out) == n: return out
    def tabs(self): return sorted((i, t.get("title", "")) for i, t in self.all().items())
    def shown(self): return next((i for i, t in self.all().items() if t["vis"]), None)
    def state(self, i): return self.all()[i]["state"]
    def text(self): return self("read")
    def start(self, url):
        """`url` in the shown tab, at rest."""
        self("open", url); time.sleep(.7); return self.shown()
    def mb(self):
        cg = sp.run(["systemctl", "--user", "show", "-P", "ControlGroup", self.unit], capture_output=True, text=True).stdout.strip()
        return int(open("/sys/fs/cgroup" + cg + "/memory.current").read()) >> 20
    def up(self): return self.ui("tabs").get("ok") is True and "panic" not in open(self.log).read()


def wait(f, s=6):
    t = time.time()
    while time.time() - t < s:
        v = f()
        if v: return v
        time.sleep(.1)
    return f()


PAGE = (640, 200)     # over the big button or link every page has at its top


def opener():
    with Lite("opener") as l:
        first = l.start(A + "/stay"); n = len(l.tabs()); IN.click(*PAGE); time.sleep(1)
        t = l.tabs(); check("opener: one press, one new tab", len(t) == n + 1, t)
        check("opener: the pop-up sees window.opener", t[-1][1] == "has opener", t)
        check("opener: the pop-up is the tab shown", l.shown() == t[-1][0], l.shown())
        l("tab", str(first)); o = l.text(); check("opener: window.open() gave a window", re.search(r"^window$", o, re.M), o)
        l("tab", str(t[-1][0])); time.sleep(6); st = [(i, l.state(i)) for i in (first, t[-1][0])]
        check("opener: both stay awake over several passes of the memory rule", all(s == "awake" for _, s in st), st)
        IN.key("ctrl+w"); time.sleep(.5); check("opener: closing the pop-up by hand shows its opener again", l.shown() == first, l.tabs())
        for i, _ in l.tabs()[1:]: l("close", str(i))
        first = l.start(A + "/stay"); IN.click(*PAGE); time.sleep(.8); IN.key("ctrl+w")     # no read: that keeps a tab awake
        l("open", A + "/one"); ok = wait(lambda: l.state(first) != "awake", 12)
        check("opener: with the pop-up gone, the hidden opener sleeps or freezes again", ok, l("tabs"))


def signin():
    with Lite("signin") as l:
        first = l.start(A + "/site"); n = len(l.tabs()); IN.click(*PAGE); time.sleep(.7)
        t = l.tabs(); check("signin: exactly one pop-up for one press", len(t) == n + 1, t)
        wait(lambda: len(l.tabs()) == n); check("signin: the pop-up closed itself", len(l.tabs()) == n, l.tabs())
        check("signin: the opener's tab is shown", l.shown() == first, l.shown())
        o = l.text(); check("signin: the token came from the other site", f"got token-42 from {B}" in o, o)


def links():
    with Lite("links") as l:
        for p, want in (("/rel", "has opener"), ("/named", "has opener"), ("/plain", "no opener"), ("/noop", "no opener")):
            l.start(A + p); n = len(l.tabs()); IN.click(*PAGE); time.sleep(1.2); t = l.tabs()
            check(f"links: {p}: one tab, {want}", len(t) == n + 1 and t[-1][1] == want, t)
            for i, _ in t[1:]: l("close", str(i))
        l.start(A + "/post"); n = len(l.tabs()); IN.click(*PAGE); time.sleep(1.2); t = l.tabs()
        check("links: a form for a named window: sent whole, opener known", len(t) == n + 1 and t[-1][1] == "has opener" and any("sum=12" in p for _, p in SEEN), t)
        l.start(A + "/rel"); n = len(l.tabs()); IN.click(*PAGE, button=0x112); time.sleep(1.2); t = l.tabs()
        check("links: a middle click still gives a plain tab", len(t) == n + 1 and t[-1][1] == "no opener", t)


def closed():
    with Lite("closed") as l:
        first = l.start(A + "/stay"); IN.click(*PAGE); time.sleep(1); pop = l.tabs()[-1][0]
        l("close", str(first)); time.sleep(5)
        o = l.text(); check("closed: the opener went first; the pop-up lives on and answers", l.up() and l.shown() == pop and "Window page" in o, o)
        first = l.start(A + "/stay"); IN.click(*PAGE); time.sleep(.8); pop = l.tabs()[-1][0]; l("close", str(first))
        l("open", A + "/one"); s = lambda: l.state(pop)
        wait(lambda: s() == "asleep", 12); check("closed: left alone, it sleeps like any hidden tab", s() == "asleep", s())
        l("tab", str(pop)); o = l.text(); check("closed: and wakes", "Window page" in o, o)
        # The shared process dies: both say so, both load again, lite lives.
        first = l.start(A + "/stay"); IN.click(*PAGE); time.sleep(1); pop = l.tabs()[-1][0]
        cg = sp.run(["systemctl", "--user", "show", "-P", "ControlGroup", l.unit], capture_output=True, text=True).stdout.strip()
        for p in open(f"/sys/fs/cgroup{cg}/t{first}/cgroup.procs").read().split():
            if open(f"/proc/{p}/comm").read().startswith("WebKitWebP"): os.kill(int(p), 9)
        time.sleep(1); st = {i: t["state"] for i, t in l.all().items()}
        check("closed: the shared process killed: both tabs say so, lite lives", l.up() and st[first] == st[pop] == "crashed", st)
        l("reload", str(pop)); l("reload", str(first)); time.sleep(2); l("close", str(pop)); l("tab", str(first)); o = l.text()
        check("closed: both load again, each on its own", l.up() and "Open" in o, o)


def rounds():
    with Lite("rounds") as l:
        l.start(A + "/site"); n = len(l.tabs())
        def go(): IN.click(*PAGE); time.sleep(.3); return wait(lambda: len(l.tabs()) == n)
        go(); go(); time.sleep(5); p0, m0 = l.pages(), l.mb(); ok = sum(bool(go()) for _ in range(20)); time.sleep(12); p1, m1 = l.pages(), l.mb()
        print(f"     rounds: page processes {p0} -> {p1}, memory {m0} -> {m1} MB")
        check("rounds: 20 of 20 opened, answered and closed", ok == 20 and l.up() and sum(p == "/login" for _, p in SEEN) >= 22, ok)
        check("rounds: page processes back to the start", p1 <= p0, (p0, p1)); check("rounds: memory back to the start (within 40 MB)", m1 <= m0 + 40, (m0, m1))


def agent():
    with Lite("agent", LITE_SESSION="t") as l:
        l("look", A + "/stay"); o = l("click", "Open"); time.sleep(1); m = re.search(r"opened: tab (\d+)", o)
        check("agent: the new tab is named in the reply", m, o)
        check("agent: window.open() still gives null, the shown tab is the first", re.search(r"^null$", l.text(), re.M), l.text())
        l("tab", m[1] if m else "0"); o = l("tabs"); check("agent: no opener link", "no opener" in o, o)


def listed():
    with Lite("listed") as l:
        open(l.dir + "/blocked.json", "w").write('["127.0.0.3"]')
        for p in ("/tolisted", "/later"):
            l("signin", A + p); time.sleep(1.5); n = len(l.tabs()); me = l.shown(); SEEN.clear(); old = l("log").count("refused a pop-up"); IN.click(*PAGE); time.sleep(1.2)
            log = l("log"); hit = [x for x in SEEN if x[0].startswith("127.0.0.3")]
            check(f"listed: {p}: no tab stays, the sign-in window is shown", len(l.tabs()) == n and l.shown() == me, l.tabs())
            check(f"listed: {p}: the site got nothing", not hit, hit); check(f"listed: {p}: lite says why", log.count("refused a pop-up to 127.0.0.3") > old, log[-300:])
            if os.environ.get("SHOTS"): sp.run(["grim", os.environ["SHOTS"] + p + ".png"])
        l("signin", A + "/site"); time.sleep(1.5); n = len(l.tabs()); IN.click(*PAGE); time.sleep(.6)
        check("listed: a pop-up to a site that is not listed opens in the sign-in window", len(l.tabs()) == n + 1, l.tabs())
        check("listed: and closes itself when done", wait(lambda: len(l.tabs()) == n), l.tabs())


def off():
    with Lite("off", LITE_POPUP_OPENER="off") as l:
        l.start(A + "/stay"); IN.click(*PAGE); time.sleep(1); check("off: as before, a tab with no opener", l.tabs()[-1][1] == "no opener", l.tabs())


def keys():
    places = {"a page": (A + "/one", PAGE), "a field in a page that keeps every key": (A + "/greedy", PAGE), "the address bar": (A + "/one", BAR), "an empty new tab": (None, None)}
    with Lite("keys", LITE_HOME="off") as l:
        l.start(A + "/two")
        for name, (url, at) in places.items():
            def put():
                if url: l.start(url)
                else: IN.key("ctrl+t"); time.sleep(.6)
                if at: IN.click(*at)
            put(); n = len(l.tabs()); IN.key("ctrl+t"); time.sleep(.5); b = l.bar()
            check(f"keys: Ctrl+T from {name}: one more tab, the bar empty and focused", len(l.tabs()) == n + 1 and b["focused"] and b["text"] == "", (n, l.tabs(), b))
            IN.type("abc"); check(f"keys: ... and what is typed next goes in the bar ({name})", l.bar()["text"] == "abc", l.bar())
            put(); n, me = len(l.tabs()), l.shown(); IN.key("ctrl+w"); check(f"keys: Ctrl+W from {name}: that tab closes", len(l.tabs()) == n - 1 and me not in [i for i, _ in l.tabs()], l.tabs())
            put(); IN.key("ctrl+l"); b = l.bar(); check(f"keys: Ctrl+L from {name}: the bar, all selected", b["focused"] and (b["len"] == 0 or b["selected"] == [0, b["len"]]), b)
            put(); ids = [i for i, _ in l.tabs()]; me = l.shown(); IN.key("ctrl+tab"); a = l.shown(); IN.key("ctrl+shift+tab"); b = l.shown(); IN.key("ctrl+shift+tab"); c = l.shown(); i = ids.index(me)
            check(f"keys: Ctrl+Tab and Ctrl+Shift+Tab from {name}", (a, b, c) == (ids[(i + 1) % len(ids)], me, ids[i - 1]), (ids, me, a, b, c))
            if not url: continue
            for k in ("ctrl+r", "f5"):
                put(); SEEN.clear(); IN.key(k); time.sleep(.5); check(f"keys: {k} from {name}: loaded again", any(u in url for _, u in SEEN), SEEN)
            put(); l("go", A + "/two"); time.sleep(1)
            if at: IN.click(*at)
            IN.key("alt+left"); time.sleep(.8); x = l.bar()["text"]; IN.key("alt+right"); time.sleep(.8); y = l.bar()["text"]
            check(f"keys: Alt+Left and Alt+Right from {name}", x == url and y == A + "/two", (x, y))
            for i, _ in l.tabs()[1:]: l("close", str(i))
        l.start(A + "/one"); IN.click(*PAGE); n = len(l.tabs()); sp.run(["wtype", "-M", "ctrl", "-k", "t", "-m", "ctrl"]); time.sleep(.8); check("keys: Ctrl+T by wtype too", len(l.tabs()) == n + 1, l.tabs())
        for k in ("ctrl+t", "ctrl+w"):
            l.start(A + "/one"); IN.click(*PAGE); n = len(l.tabs()); IN.key(k, caps=True); time.sleep(.2); check(f"keys: {k} with Caps Lock on", len(l.tabs()) == n + (1 if k == "ctrl+t" else -1), l.tabs())
        n = len(l.tabs()); IN.key("ctrl+h"); time.sleep(.6); IN.key("ctrl+t"); time.sleep(.3); check("keys: Ctrl+T while the History window has the focus", len(l.tabs()) == n + 1, l.tabs())
    # With Lite Home enabled (default), Ctrl+T focuses the main Home search box (#q), not the address bar.
    with Lite("keys-home", LITE_HOME="on") as l:
        l.start(A + "/one"); IN.click(*PAGE); n = len(l.tabs()); IN.key("ctrl+t"); time.sleep(1.0); b = l.bar()
        check("keys: Ctrl+T with Home enabled does not steal focus to address bar", len(l.tabs()) == n + 1 and not b["focused"], (n, l.tabs(), b))
        q_res = l.ui("query", "#q", "--attrs")
        check("keys: Ctrl+T with Home enabled renders #q search box", q_res.get("ok") is True and q_res.get("count") == 1 and "input#q" in json.dumps(q_res), q_res)


def bar():
    with Lite("bar") as l:
        for name, url in (("a page with the focus", A + "/one"), ("a field with the focus", A + "/greedy")):
            l.start(url); IN.click(*PAGE); whole = [0, len(url)]
            IN.click(*BAR); b = l.bar(); check(f"bar: first click, from {name}: all selected", b["focused"] and b["selected"] == whole, b)
            time.sleep(.6); IN.click(*BAR); b = l.bar(); check("bar: second click: the cursor, nothing selected", b["focused"] and not b["selected"], b)
            time.sleep(.6); IN.click(*WORD, times=2); b = l.bar(); s = b["selected"]; check("bar: double click: a word", s and s != whole, b)
            IN.click(*PAGE); IN.key("ctrl+l"); b = l.bar(); check("bar: Ctrl+L: all selected", b["selected"] == whole, b)
            IN.click(*PAGE); IN.click(*BAR); IN.type("abc"); b = l.bar(); check("bar: click, then typing replaces the address", b["text"] == "abc", b)
        # On a tab just loaded: `open` leaves the focus wherever it was.
        l("open", A + "/two"); IN.click(*BAR); b = l.bar(); check("bar: first click on a tab just loaded: all selected", b["selected"] == [0, len(A + "/two")], b)
        IN.click(*PAGE); IN.click(*BAR); sp.run(["wtype", A + "/two"]); IN.key("enter"); time.sleep(.6); IN.click(*BAR); b = l.bar()
        check("bar: an address typed and sent with Enter, then one click: all selected", b["selected"] == [0, b["len"]] and b["len"] > 5, b)
        IN.key("ctrl+w"); l.start(A + "/one"); IN.click(*PAGE); IN.click(*BAR); l("go", A + "/one"); time.sleep(.6); b = l.bar()
        check("bar: selected while a page loads: the new address, all selected", b["selected"] == [0, len(A + "/one")], b)
        IN.type("abc"); l("go", A + "/two"); time.sleep(.6); b = l.bar(); check("bar: a page that loads does not write over what is being typed", b["text"] == "abc", b)


BAR, WORD = (520, 53), (330, 53)
def provider():
    """OAuth sign-in provider on the block list keeps a 30-day lease across tab close until deleted."""
    with Lite("provider", LITE_SIGNIN_PROVIDERS="127.0.0.3") as l:
        open(l.dir + "/blocked.json", "w").write('["127.0.0.3", "127.0.0.4"]')
        # 1. Non-provider block-listed site is still refused.
        l("signin", A + "/toother"); time.sleep(1.2); n = len(l.tabs()); old = l("log").count("refused a pop-up"); IN.click(*PAGE); time.sleep(1.0)
        check("provider: non-provider block-listed site is still refused", len(l.tabs()) == n and l("log").count("refused a pop-up to 127.0.0.4") > old, l("log")[-300:])
        l("close", str(l.shown())); time.sleep(0.4)
        # 2. Provider opens in sign-in tab, delivers token, closes pop-up, records 30d lease.
        l("signin", A + "/prov-site"); time.sleep(1.2); site_tab = l.shown(); n = len(l.tabs()); IN.click(*PAGE)
        wait(lambda: len(l.tabs()) == n + 1, 5)
        wait(lambda: len(l.tabs()) == n, 6)
        time.sleep(0.4)
        check("provider: sign-in pop-up delivered token and closed itself", any(t == "got token-42" for _, t in l.tabs()), l.tabs())
        check("provider: lease file written with provider entry", os.path.exists(l.dir + "/signed/leases.json"))
        # 3. Closing the sign-in tab keeps the provider lease (does NOT wipe on close).
        l("close", str(site_tab))
        time.sleep(0.8)
        leases_txt = l("signin", "--leases")
        check("provider: kept across tab close on a 30d lease", "127.0.0.3" in leases_txt and "30d left" in leases_txt, leases_txt)
        ext_txt = l("signin", "--extend", "127.0.0.3")
        check("provider: --extend adds 3 days", "33d left" in ext_txt, ext_txt)
        auto_txt = l("signin", "--auto", "127.0.0.3", "off")
        check("provider: --auto off disables auto-renew", "auto-renew off" in auto_txt, auto_txt)
        # 4. Inspect signed-in store via agent tabs: provider cookie kept until deleted.
        open(l.dir + "/blocked.json", "w").write('["127.0.0.4"]')
        l("signin", "http://127.0.0.3:18881/prov-who"); time.sleep(0.5); l("close", str(l.shown())); time.sleep(0.3)
        prov_kept = sp.run([T.CTL, "look", "http://127.0.0.3:18881/prov-who"], env=l.env | {"LITE_SESSION": "chk"}, capture_output=True, text=True).stdout
        check("provider: provider cookie retained before delete", "prov=secret" in prov_kept and "Kept: pv" in prov_kept, prov_kept)
        # 5. Deleting the provider lease wipes its cookies & localStorage while keeping target site cookie.
        rm_txt = l("signin", "--remove", "127.0.0.3")
        check("provider: signin --remove deletes provider lease", "signed out" in rm_txt, rm_txt)
        time.sleep(0.5)
        prov_gone = sp.run([T.CTL, "look", "http://127.0.0.3:18881/prov-who"], env=l.env | {"LITE_SESSION": "chk"}, capture_output=True, text=True).stdout
        check("provider: provider cookie and localStorage wiped on delete", "Cookie: none" in prov_gone and "Kept: nothing" in prov_gone, prov_gone)
        site_who = sp.run([T.CTL, "look", A + "/site-who"], env=l.env | {"LITE_SESSION": "chk"}, capture_output=True, text=True).stdout
        check("provider: target site's own cookie is kept", "site=ok" in site_who, site_who)


ALL = ["opener", "signin", "links", "closed", "rounds", "agent", "listed", "provider", "off", "keys", "bar"]
if __name__ == "__main__":
    for h, p in (("127.0.0.1", 18881), ("127.0.0.3", 18881), ("127.0.0.4", 18881), ("127.0.0.2", 18882)):
        s = http.server.ThreadingHTTPServer((h, p), H); s.daemon_threads = True; threading.Thread(target=s.serve_forever, daemon=True).start()
    IN = Input()
    for n in sys.argv[1:] or ALL:
        try: globals()[n]()
        except Exception as e: check(f"{n}: ran to its end", False, repr(e))
    print(f"{sum(rows)} of {len(rows)} passed"); sys.exit(0 if all(rows) else 1)
