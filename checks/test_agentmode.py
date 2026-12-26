#!/usr/bin/env python3
"""Checks for agent mode (26 December 2026), in the real browser, on local pages only.

  test_agentmode.py [first] [names] ...     (none named: all)

LITECTL=/path/to/litectl picks the build. Needs a screen (WAYLAND_DISPLAY). Each part
starts its own lite with a throwaway profile under tmp/ and quits it."""
import http.server, json, os, re, struct, sys, tempfile, threading, time, zlib
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import test_scorecard as T
from test_scorecard import check, rows


class Lite(T.Lite):
    """T.Lite with switches, and its folder at hand."""
    def __init__(self, name, **env):
        super().__init__(name); self.dir = os.path.dirname(self.env["LITE_RUNTIME_DIR"]); self.env.update(env)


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
    # A table under a caption, a long side menu, a name cut short, a product list.
    "/shop": "<title>Shop</title><nav><ul>" + "".join(f"<li><a href=/count>Section {i}</a>" for i in range(20)) + "</ul></nav><main><table><caption>Tides in May</caption>"
             "<tr><td>1 May<td>High 04:10<tr><td>2 May<td>High 05:02</table><p>" + "Words about the harbour. " * 90 + "</p>"
             + "".join(f"<article class=p><h3><a href=/found?{i} title='Rope of many colours number {i}'>Rope of many ...</a></h3><b>£{i}</b></article>" for i in (1, 2)) + "</main>",
    "/hidden": "<title>Hidden</title><header><a href=/count>Home</a> <a href=/count id=s onclick=\"b.hidden=false;return false\">Search</a><div id=b hidden><form action=/found>"
               "<input type=search name=search aria-label='Search Harbourpedia'></form></div></header><p>Words</p>",
}


# A small real picture (PNG), made here.
def png(w=80, h=60):
    c = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + c(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + c(b"IDAT", zlib.compress((b"\0" + b"\x20\x80\xc0" * w) * h)) + c(b"IEND", b"")


WORDS = "<p>" + "Plain words about the harbour and its boats. " * 12 + "</p>"
PAGES |= {
    "/pics": "<title>Pics</title><style>@font-face{font-family:F;src:url(/f.woff2)} p{font-family:F}</style>" + WORDS +
             "<img src=/p.png?red alt='A red boat' width=80 height=60><video src=/v.mp4 width=80 height=60 preload=auto></video>",
    "/chart": "<title>Chart</title><h1>Rain</h1><canvas id=c width=900 height=600></canvas><script>i=new Image;i.onload=()=>{c.getContext('2d').drawImage(i,0,0);h=document.createElement('p');h.textContent='Chart drawn';document.body.append(h)};i.src='/p.png?chart'</script>",
    # Shows nothing until its picture has come.
    "/late": "<title>Late</title><div></div><script>i=new Image;i.onload=()=>{document.querySelector('div').textContent='Here at last'};i.src='/p.png?late'</script>",
    "/check": "<title>Just a moment...</title><p>Checking</p><img src=/p.png?check width=300 height=300>",
    "/ads": f"<title>Ads</title>{WORDS}<b id=b>no advert</b><script src={B}/ad.js></script>",
}


PAGES |= {
    # A stand-in for a social site: things to read, and things that send.
    "/social": f"""<title>Social</title><h1>Feed</h1><div role=search><form action=/found><input type=search name=q aria-label=Search></form></div>
      <article><p>Ada said hello</p><button onclick="fetch('/did?like')">Like</button> <button aria-expanded=false onclick="m.hidden=false">Show more</button><p id=m hidden>The rest of it</p>
      <a href=/who>Ada's page</a> <a href=# onclick="fetch('/did?connect');return false">Connect</a> <a href=/logout>Leave quietly</a> <a href={A}/who>Elsewhere</a></article>
      <button onclick="fetch('/did?icon')">Star</button> <label><input type=checkbox onchange="fetch('/did?box')"> Alerts</label>
      <form action=/did method=post><textarea name=t aria-label=Message onkeydown="if(event.key=='Enter')fetch('/did?enter')"></textarea><input type=password name=p aria-label=Secret><button>Send</button></form>
      <script>addEventListener('keydown',e=>{{if(e.key=='l')fetch('/did?key')}})</script>""",
}


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        path, _, q = self.path.partition("?"); SEEN.append((self.headers.get("Host", ""), self.path))
        if path == "/slow": time.sleep(1.5)
        if path in ("/who", "/setc"):
            b = f"<title>Who</title><p>Cookie: {self.headers.get('Cookie', 'none')}</p>".encode()
            self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(b)))
            if path == "/setc": self.send_header("Set-Cookie", "who=owner; Max-Age=9999; Path=/")
            self.end_headers(); return self.wfile.write(b)
        if path in ("/p.png", "/ad.js"):
            b, t = (png(), "image/png") if path == "/p.png" else (b"b.textContent='advert here'", "text/javascript")
            self.send_response(200); self.send_header("Content-Type", t); self.send_header("Content-Length", str(len(b))); self.end_headers()
            try: return self.wfile.write(b)
            except OSError: return  # a load that was cut short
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


def short():
    # B: what a reply leaves out, and the records command.
    with Lite("am-short") as l:
        U = A + "/shop"
        o = l("look", U, "--for", "2 May"); check("short: --for gives the row under its caption, not the page", "2 May High 05:02" in o and "Tides in May" in o and "Words about" not in o, o)
        o = l("look", U); check("short: a long menu is one line and is counted", "menu of 20 links" in o and "Section 9" not in o and "long menus left out" in o, o)
        check("short: a name the page cut is given whole", "Rope of many colours number 2" in o, o)
        o = l("find", "Section 9"); check("short: find still finds a menu's link", "matches: 1" in o, o)
        o = l("data", "article.p", "name=h3", "price=b", "link=a@href"); got = [json.loads(x) for x in o.splitlines() if x.startswith("{")]
        check("short: data gives one JSON record for each row", got == [{"name": f"Rope of many colours number {i}", "price": f"£{i}", "link": f"{A}/found?{i}"} for i in (1, 2)], o)
        PAGES["/pages"] = "<title>Boats</title><h1>Boats</h1>" + WORDS + "<p>Red boat</p><div>Previous page</div><span>Page 1 of 14</span><button>Next page</button>"
        o = l("look", A + "/pages"); check("short: one page of a longer list says so", "more_pages: " in o and "page 1 of 14" in o, o)
        PAGES["/lastpage"] = PAGES["/pages"].replace("Page 1 of 14", "Page 14 of 14")
        o = l("look", A + "/lastpage"); check("short: the last page of a list does not", "more_pages" not in o and "Page 14 of 14" in o, o)
        o = l("data", "article.p", "name=h3["); check("short: a bad selector is refused", l.code == 1 and "selector" in o, o)


def asked(what): return [p for _, p in SEEN if what in p]


def lean():
    # C: an agent's tab leaves pictures, fonts and films out until they are needed.
    with Lite("am-lean") as l:
        U = A + "/pics"; SEEN.clear()
        o = l("look", U); check("lean: no picture, font or film is fetched, and the reply says lean", "mode: lean" in o and not asked("p.png") and not asked("f.woff2") and not asked("v.mp4"), o + str(SEEN))
        check("lean: the text names the picture and its address", '"A red boat"' in o and "/p.png?red" in o, o)
        m = re.search(r"\[(\d+)\] \"A red boat\"", o); o = l("pictures", m[1] if m else "1"); f = re.search(r"saved_to: (.*)", o)
        check("lean: one picture is fetched to a file", bool(f) and open(f[1], "rb").read() == png(), o)
        SEEN.clear(); o = l("look", U, "--pictures"); check("lean: --pictures loads the page in full", "mode: full, because asked for" in o and asked("p.png?red") and asked("f.woff2"), o + str(SEEN))
        o = l("look", U); check("lean: the next look without it is lean again", "mode: lean" in o, o)
        SEEN.clear(); shot = os.path.join(l.dir, "a.png"); o = l("shot", shot); o2 = l("snapshot"); check("lean: shot loads the page in full first", os.path.exists(shot) and "mode: full, because shot" in o2, o + o2 + str(SEEN))
        SEEN.clear(); o = l("look", A + "/check"); check("lean: a bot check is a stop, and nothing more is loaded for it", "mode: stopped" in o and not asked("p.png"), o)
        o = l("look", A + "/late"); check("lean: an empty page is loaded in full by itself", "Here at last" in o and "mode: full, because the lean page was empty" in o, o)
        N = os.path.join(l.dir, "prof", "site-notes.json"); n = json.load(open(N))["sites"]; check("lean: the site's note says so", n.get("127.0.0.1", {}).get("step") == "full", str(n))
        SEEN.clear(); o = l("look", A + "/late"); check("lean: the next visit starts there: one load", "last time" in o and len(asked("/late")) == 1, o + str(SEEN))
        o = l("look", B + "/chart"); check("lean: a canvas page is loaded in full by itself", "Chart drawn" in o and "canvas or chart" in o, o)
        l.env.pop("LITE_SESSION", None); SEEN.clear(); o = l("look", B + "/pics"); check("lean: a person's tab loads everything", asked("p.png?red") and asked("f.woff2") and "mode:" not in o, o + str(SEEN))


def ads():
    for sw, want in (("", False), ("off", True)):
        with Lite("am-ads" + sw, LITE_BLOCK_TEST_HOSTS="127.0.0.2", **({"LITE_TRACKERS": sw} if sw else {})) as l:
            l("look", A + "/count")
            for who in ("agent", "person"):
                if who == "person": l.env.pop("LITE_SESSION", None)
                SEEN.clear(); o = l("look", A + "/ads"); check(f"ads: {who}, switch {sw or 'as it comes'}: advert script {'runs' if want else 'blocked'}", ("advert here" in o) == want and bool(asked("ad.js")) == want, o + str(SEEN))


def signed():
    # E: a stand-in site on the list (127.0.0.2); 127.0.0.1 is every other site.
    d = tempfile.mkdtemp(prefix="am-list-", dir=T.ROOT + "/tmp"); F = d + "/sites.txt"; open(F, "w").write("# mine\n127.0.0.2\n")
    with Lite("am-signed", LITE_SIGNED_PROFILE=d + "/store", LITE_SIGNED_SITES=F) as l:
        S = B + "/social"; person = dict(l.env); person.pop("LITE_SESSION"); agent = l.env
        l.env = person; o = l("signin", A + "/who"); check("signed: signin refuses a site that is not on the list", l.code == 1 and "not on the list" in o, o)
        o = l("signin", B + "/setc"); time.sleep(1); check("signed: signin opens a window for the person", l.code == 0, o)
        for a in (["snapshot"], ["read"], ["shot", d + "/a.png"], ["fill", "x", "y"], ["press", "a"], ["console"]):
            o = l(*a); check(f"signed: {a[0]} on the sign-in window is refused", l.code == 1 and "sign-in window" in o, o)
        l.env = agent; o = l("look", B + "/who"); check("signed: an agent reads a listed site signed in, and is told the rule", "Cookie: who=owner" in o and "signed_in: yes" in o, o)
        o = l("look", A + "/who"); check("signed: another site is in the ordinary store", "Cookie: none" in o and "signed_in" not in o, o)
        l("look", S); SEEN.clear(); o = l("click", "Elsewhere"); o2 = l("tabs"); check("signed: a link to another site opens in its own tab", "opened: tab" in o, o + o2)
        n = re.search(r"opened: tab (\d+)", o); l("tab", n[1] if n else "0"); o = l("read"); check("signed: and that tab is in the ordinary store", "Cookie: none" in o and len(asked("/who")) == 1, o + str(SEEN))
        SEEN.clear(); o = l("look", S, "click 'Show more'"); check("signed: opening more text is free", l.code == 0 and "The rest of it" in o, o)
        for a in (["click", "Like"], ["click", "Connect"], ["click", "Leave quietly"], ["click", "Star"], ["click", "Alerts"], ["click", "Send"], ["press", "l"], ["press", "Enter", "name:Message"], ["open", B + "/logout"], ["fill", "Alerts", "on"]):
            if a[0] == "press" and len(a) == 3: l("click", "Message"); a = ["press", "Enter"]
            o = l(*a); time.sleep(.1); check(f"signed: {' '.join(a)[:40]} is refused without --confirm", l.code == 1 and "signed-in site" in o and not asked("/did") and not asked("/logout"), o + str(SEEN))
        o = l("fill", "Message", "Hello"); check("signed: typing a draft is free", l.code == 0, o)
        for x in ([], ["--confirm"]):
            o = l("fill", "Secret", "abc", *x); check(f"signed: a password is never typed {' '.join(x)}", l.code == 1 and "password" in o, o)
        o = l("click", "Like", "--confirm"); time.sleep(.2); check("signed: with --confirm it goes ahead", l.code == 0 and asked("/did?like"), o + str(SEEN))
        o = l("steps", "click Connect --confirm"); time.sleep(.2); check("signed: and so in steps", l.code == 0 and asked("/did?connect"), o + str(SEEN))
        o = l("steps", f"open {S}", "fill Search rope", "press Enter", "read"); check("signed: searching is free", "Found: q=rope" in o, o)
        o = l("look", S, "click \"Ada's page\""); check("signed: following a link is free", "Cookie: who=owner" in o, o)
        check("signed: the list is as the person left it", open(F).read() == "# mine\n127.0.0.2\n")
        open(F, "w").write("# none\n"); o = l("look", B + "/who"); check("signed: taken off the list, the site is read signed out", "Cookie: none" in o, o)


def fetch():
    # D: with LITE_FETCH=on a page whose HTML holds its words needs no page process.
    PAGES["/plain"] = "<title>Plain &amp; simple</title><h1>Tides</h1>" + WORDS + "<table><tr><td>2 May<td>High 05:02</table><p hidden>Not shown</p>"
    PAGES["/built"] = "<title>Built</title><div id=r></div><script>r.textContent='Built by a script'</script>"
    with Lite("am-fetch", LITE_FETCH="on") as l:
        o = l("look", A + "/plain"); check("fetch: the words come with no page process", "mode: fetched" in o and "2 May High 05:02" in o and "Plain & simple" in o and "Not shown" not in o and l.pages() == 0, o)
        o = l("look", A + "/plain", "--for", "2 May"); check("fetch: --for gives the row", "mode: fetched" in o and "High 05:02" in o and "Plain words" not in o, o)
        o = l("look", A + "/built"); check("fetch: a page a script builds goes to a lean tab in the same command", "mode: lean" in o and "Built by a script" in o, o)
        o = l("look", A + "/plain", "--for", "absent"); check("fetch: words that are not there are looked for in a tab", "mode: lean" in o and "0" in o, o)
        o = l("look", A + "/count", "click Count"); check("fetch: a page to act on is opened", "mode: lean" in o and "1" in o, o)


ALL = ["fetch", "signed", "first", "names", "short", "lean", "ads"]
if __name__ == "__main__":
    for ip in ("127.0.0.1", "127.0.0.2"):
        s = http.server.ThreadingHTTPServer((ip, PORT), H); s.daemon_threads = True
        threading.Thread(target=s.serve_forever, daemon=True).start()
    for n in sys.argv[1:] or ALL: globals()[n]()
    print(f"{sum(rows)} of {len(rows)} passed"); sys.exit(0 if all(rows) else 1)
