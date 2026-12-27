#!/usr/bin/env python3
"""Checks for agent mode (26 December 2026), in the real browser, on local pages only.

  test_agentmode.py [first] [names] ...     (none named: all)

LITECTL=/path/to/litectl picks the build. Needs a screen (WAYLAND_DISPLAY). Each part
starts its own lite with a throwaway profile under tmp/ and quits it."""
import base64, calendar, hashlib, http.server, json, os, re, shlex, struct, sys, tempfile, threading, time, zlib
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import test_scorecard as T
from test_scorecard import check, rows


class Lite(T.Lite):
    """T.Lite with switches, and its folder at hand."""
    def __init__(self, name, **env):
        super().__init__(name); self.dir = os.path.dirname(self.env["LITE_RUNTIME_DIR"]); self.env.update(env)


PORT = 18872
A, B, C = (f"http://127.0.0.{i}:{PORT}" for i in (1, 2, 3))   # C: the block-listed one
SEEN = []      # (host, path) of every request the local server got
COOKIES = []   # (host, path, cookie) of those that carried one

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
    # Two controls that may show the field; one that may send something; one that does nothing.
    "/two": "<title>Two</title><p>clicks: <b id=n>0</b><div><button type=button onclick=\"n.textContent++;b.hidden=false\">Search</button> <button type=button onclick=\"n.textContent++\">Search help</button> <button type=button onclick=\"n.textContent++\">Find</button><p id=b hidden><input name=s aria-label='Search Harbourpedia'></p></div>",
    "/danger": "<title>Danger</title><p>clicks: <b id=n>0</b><div><button type=button onclick=\"n.textContent++;b.hidden=false\">Post comment</button><p id=b hidden><textarea aria-label=Comment></textarea></p></div>",
    "/dud": "<title>Dud</title><div><button type=button>Search</button><p id=b hidden><input name=s aria-label='Search Harbourpedia'></p></div>",
    "/rows": "<title>Rows</title><p id=o>picked: none</p><ul>" + "".join(f"<li><b>{t}</b> <button onclick=\"o.textContent='picked: {t}'\">Pick</button></li>" for t in ("Ash", "Oak", "Elm")) + "</ul>",
    "/list": "<title>List</title><p id=o>Page: 1</p><button disabled>Back</button> <button onclick=\"k=+o.textContent.slice(6)+1;o.textContent='Page: '+k;this.disabled=k>2\">Next page</button>",
    "/opts": "<title>Opts</title><select aria-label=Boat><option>None<option>sail $(touch x)<option>sail `id`</select>",
    "/tides": "<title>Tides</title><table><tr><th>Day<th>High water<tr><td>1 May<td>04:10<tr><td>2 May<td><a href=/count>05:02</a></table>",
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
    "/longpics": "<title>Long</title>" + WORDS * 12 + "<img src=/p.png?long alt='A long boat' width=80 height=60>",
    "/longdata": "<title>Long data</title><ul>" + "".join(f"<li><b>row {i}</b> <i>Some words to make it long</i></li>" for i in range(300)) + "</ul>",
    "/unseen": "<title>Unseen</title><style>.zz{display:none}</style>" + "<p>Shown words</p>" * 60 + "<div id=onetrust-banner-sdk>SECRET cookies</div><p style='visibility:hidden'>SECRET</p><div aria-hidden=true>SECRET</div><template>SECRET</template><noscript>SECRET</noscript><dialog>SECRET</dialog>"
               "<button aria-expanded=false aria-controls=mm>Menu</button><ul id=mm><li>SECRET</ul><p class=zz>SECRET</p><details><summary>Summary</summary>SECRET</details><div class=vector-dropdown-content><ul><li>SECRET</ul></div><div class='gem-c-feedback__form js-feedback-form'><form><h2>SECRET</h2></form></div><script></script>",
    # One line waits for its picture.
    "/part": "<title>Part</title>" + WORDS + "<p id=s>not yet</p><img src=/p.png?tide width=80 height=60 onload=\"s.textContent='High water 04:12'\">",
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
      <button onclick="fetch('/did?gone')">Remove post</button> <button id=nameless onclick="fetch('/did?gone')" style="width:20px;height:20px"></button>
      <button onclick="fetch('/did?icon')">Star</button> <label><input type=checkbox onchange="fetch('/did?box')"> Alerts</label>
      <form action=/did method=post><textarea name=t aria-label=Message onkeydown="if(event.key=='Enter')fetch('/did?enter')"></textarea><input type=password name=p aria-label=Secret><button>Send</button></form>
      <script>addEventListener('keydown',e=>{{if(e.key=='l')fetch('/did?key')}})</script>""",
}


def sender(name, attrs=""): return f"<button {attrs} onclick=\"fetch('/did?{re.sub('[^a-z]', '', name.lower())}')\">{name}</button> "


PAGES |= {
    # Ordinary buttons, which are free, and ones that plainly pay, delete, post or send. What was sent is the server's word.
    "/buttons": "<title>Buttons</title><h1>Feed</h1>" + "".join(map(sender, ("Load more", "Close", "Next", "Like", "Show my support", "Save post", "Post options", "How do I pay?", "Connect", "Delete account", "Pay now", "Post", "Send message", "View and pay", "Yes, delete it")))
              + sender("", "id=nameless style='width:20px;height:20px'") + sender("Send reply", "aria-expanded=false role=tab")
              + "<form action=/did/post-comment method=post><input name=a aria-label=Words><button>Go</button></form>"
              "<form action=/did method=post><input name=b aria-label=Note><button>Done</button></form>"
              "<label>Filter by <select onchange=\"fetch('/did?filter')\"><option>All<option>Friends</select></label>"
              "<label><input type=checkbox onchange=\"fetch('/did?box')\"> Send me updates</label>"
              "<textarea aria-label='Write a message' onkeydown=\"if(event.key=='Enter')fetch('/did?enter')\"></textarea>"
              "<p><a href=/count?headline>Pay rises stall in Leith</a> <a href=/logout>Log out</a> <a href=/a/delete>Tidy up</a>",
    "/frame": f"<title>Frame</title><iframe src={B}/buttons width=600 height=300></iframe>",
    "/frame-listed": f"<title>Frame</title><iframe src={C}/buttons width=600 height=300></iframe>",
    "/hop": f"<title>Hop</title><button onclick=\"history.pushState(0,'','/part/settings');document.title='x';o.textContent='SECRET part'\">Hop</button><p id=o>start</p>",
    # Lists that filter, one that is a setting, and a post box with a name.
    "/filters": "<title>Filters</title><label>Filter by <select onchange=\"fetch('/did?filter='+this.value)\"><option>All<option>Friends</select></label>"
                "<select aria-label='Sort by' onchange=\"fetch('/did?sort')\"><option>Oldest<option>Newest</select>"
                "<fieldset><legend>Filter</legend><label><input type=checkbox onchange=\"fetch('/did?tick')\"> Photos</label></fieldset>"
                "<label>Who can see me <select onchange=\"fetch('/did?setting')\"><option>Everyone<option>Nobody</select></label>"
                "<label>Your post <input name=t oninput=\"o.textContent='typed: ['+this.value+']'\"></label><p id=o>typed: none</p>",
    "/quotes": "<title>Quotes</title><p id=o>picked: none</p><button title='Click me' onclick=\"o.textContent='picked: it'\">Pick</button><input name=q aria-label=Query>"
               "<label>Boat type <select onchange=\"o.textContent='picked: '+this.value\"><option>All<option>Kayak</select></label><div hidden><select aria-label=Rig><option>Sloop rig<option>Ketch rig</select></div>",
}


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def parse_request(self):
        ok = super().parse_request()
        if ok and self.headers.get("Cookie"): COOKIES.append((self.headers.get("Host", ""), self.path, self.headers["Cookie"]))
        return ok
    def do_POST(self):
        path, _, q = self.path.partition("?")
        if path != "/to": return self.posted()
        SEEN.append((self.headers.get("Host", ""), self.path)); self.send_response(307); self.send_header("Location", q); self.send_header("Content-Length", "0"); self.end_headers()  # the form is to be sent on
    def posted(self): SEEN.append((self.headers.get("Host", ""), self.path)); self.send_response(200); self.send_header("Content-Length", "2"); self.end_headers(); self.wfile.write(b"ok")
    def do_GET(self):
        path, _, q = self.path.partition("?"); SEEN.append((self.headers.get("Host", ""), self.path))
        if path == "/slow": time.sleep(1.5)
        if path in ("/ws", "/sse"):  # a line kept open: the new text comes 1 s after it is asked for (build 12)
            try:
                if path == "/ws":
                    k = base64.b64encode(hashlib.sha1((self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
                    self.wfile.write(f"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {k}\r\n\r\n".encode())
                    h = self.rfile.read(2); self.rfile.read((h[1] & 127) + 4); time.sleep(1); self.wfile.write(bytes([0x81, len(TIDE)]) + TIDE.encode())
                else:
                    self.wfile.write(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n: hello\n\n"); time.sleep(1); self.wfile.write(f"data: {TIDE}\n\n".encode())
                time.sleep(6)
            except (OSError, IndexError): pass
            self.close_connection = True; return
        if path in ("/to", "/later"):  # sends the browser on to the address after the ?
            if path == "/later": time.sleep(.3)
            self.send_response(302); self.send_header("Location", q); self.send_header("Content-Length", "0"); return self.end_headers()
        if path in ("/who", "/setc"):
            b = f"<title>Who</title><p>Cookie: {self.headers.get('Cookie', 'none')}</p>".encode()
            self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(b)))
            if path == "/setc": self.send_header("Set-Cookie", "who=owner; Max-Age=9999; Path=/")
            self.end_headers(); return self.wfile.write(b)
        if path.startswith("/mod-"):  # a page script that takes 1.2 s to come (build 10)
            time.sleep(1.2); b = MODS[path[5:]].encode(); self.send_response(200); self.send_header("Content-Type", "text/javascript"); self.send_header("Content-Length", str(len(b))); self.end_headers()
            try: return self.wfile.write(b)
            except OSError: return
        if path in ("/p.png", "/ad.js"):
            b, t = (png(), "image/png") if path == "/p.png" else (b"b.textContent='advert here'", "text/javascript")
            self.send_response(200); self.send_header("Content-Type", t); self.send_header("Content-Length", str(len(b))); self.end_headers()
            try: return self.wfile.write(b)
            except OSError: return  # a load that was cut short
        body = "<title>Slow</title><button onclick=\"this.after(' pressed')\">Press</button>" if path == "/slow" else f"<title>Found</title><p>Found: {q}</p>" if path == "/found" else PAGES.get(path)
        b = (("" if path == "/robots.txt" else "<!doctype html><meta charset=utf-8>") + (body or "Not here")).encode()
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


def reveal():
    # A field hidden until one control is clicked: fill clicks it, fills, and says so.
    with Lite("am-reveal") as l:
        H = A + "/hidden"
        for f in ("Search Harbourpedia", "css:input[name=search]"):
            l("look", H); o = l("fill", f, "rope"); check(f"reveal: fill {f}: clicks, fills, says so", l.code == 0 and re.search(r'did: clicked link "Search" \[\d+\], then filled', o) and '"rope"' in o, o)
            o = l("steps", f"open {H}", f'fill "{f}" "rope"', "press Enter", "read"); check(f"reveal: the same in steps", l.code == 0 and "Found: search=rope" in o, o)
        o = l("look", H, 'fill "Search Harbourpedia" rope'); check("reveal: and in look", l.code == 0 and 'clicked link "Search"' in o, o)
        l("look", A + "/two"); o = l("fill", "Search Harbourpedia", "rope"); o2 = l("read")
        check("reveal: two controls that may show it: refused, nothing clicked", l.code == 0 and o.startswith("error:") and "2 controls may show it" in o and "clicks: 0" in o2, o + o2)
        l("look", A + "/danger"); o = l("fill", "Comment", "hello"); o2 = l("read")
        check("reveal: a control that may send something is not clicked", o.startswith("error:") and "nothing was done" in o and "clicks: 0" in o2, o + o2)
        l("look", A + "/dud"); o = l("fill", "Search Harbourpedia", "rope")
        check("reveal: a click that does not show the field is said to have been made", l.code == 1 and "clicked button" in o.splitlines()[0] and "still not shown" in o.splitlines()[0], o)


def hints():
    # Every `next:` text is a command that works as written, alone and inside `steps`.
    # First the source: a command, then at most ` # ` and words. No stand-ins to replace.
    # The exceptions are for a person to do, or need a person's word first.
    person = ("only if the person asked for it", "ask the person to run", "a person adds it", "if the person asked for it", 'send {"cmd"')
    stand_in = re.compile(r"\b(REF|TEXT|URL|NAME|WORDS|SELECTOR|TARGET|FILE|KEY|ITEM|ADDRESS|SITE|PATH|CSS|MODE)\b")
    find = re.compile(r"""(?:"next"\s*:\s*|\["next"\] = |"next"\.into\(\), |\bnext: |\bnext = |\\nnext: )(?:format!\()?(["'`]?)((?:\\.|(?!\1).)*)\1""")
    bad, n, src = [], 0, os.path.join(T.ROOT, "src")
    for d, _, fs in os.walk(src):
        for f in fs:
            if not f.endswith((".rs", ".js")): continue
            for i, line in enumerate(open(os.path.join(d, f), encoding="utf-8"), 1):
                if line.strip().startswith("//"): continue
                for m in find.finditer(line):
                    if not m[1]: continue
                    t = m[2].replace('\\"', '"'); n += 1; c = re.sub(r"\$?\{.*?\}", "", t.split(" # ")[0])
                    if any(p in t for p in person): continue
                    if not c.startswith("litectl ") or stand_in.search(c) or " or " in c or ", then" in c or " (" in c: bad.append(f"{f}:{i}: {t[:90]}")
    check(f"hints: {n} next: texts in the source are commands as they stand", n > 60 and not bad, "\n".join(bad))
    # Then a few real ones: run as a shell would, and pasted into steps, `litectl` and all.
    import shlex
    nx = lambda o: (re.search(r"^next: (.*)", o, re.M) or ["", ""])[1]
    with Lite("am-hints") as l:
        for page, cmd in ((A + "/two", ["fill", "Search Harbourpedia", "rope"]), (A + "/pairs", ["click", "Do it"]), (A + "/pairs", ["click", "Nothing here"]), (A + "/shop", ["read", "--section", "Tides"]),
                          (A + "/shop", ["query", "li["]), (A + "/shop", ["data"]), (A + "/shop", ["wait", "zzzz", "--timeout", "1"]), (A + "/count", ["press", "Entr"])):
            l("look", page); o = l(*cmd); h = nx(o)
            if not h: check(f"hints: {' '.join(cmd)}: has a next:", l.code == 1 and cmd[0] == "wait", o); continue
            o1 = l(*shlex.split(h, comments=True)[1:]); one = l.code
            l("look", page); l(*cmd); o2 = l("steps", h); check(f"hints: {' '.join(cmd)}: `{h[:60]}` works alone and in steps", h.startswith("litectl ") and one == 0 and l.code == 0, o1 + o2)
        l("look", A + "/two"); h = nx(l("fill", "Search Harbourpedia", "rope")); o = l("steps", f"open {A}/two", h); check("hints: a control named there works after a fresh open", l.code == 0 and "clicked" in o, h + "\n" + o)
        for a in (["find", "number 2"], ["look", "--for", "number 2"]):
            l("look", A + "/count"); l("snapshot"); l("look", A + "/shop"); o = l(*a); m = re.search(r"\[(\d+)\]", o); o2 = l("click", m[1] if m else "x"); check(f"hints: a ref from {a[0]} on a page with no snapshot can be clicked", l.code == 0, o + o2)
        l("look", A + "/count"); l("snapshot"); l("look", A + "/pairs"); o = l("click", "1"); check("hints: an old page's ref is still refused", l.code == 1 and "changed since" in o, o)
        l("look", A + "/opts"); o = l("fill", "Boat", "sail"); h = nx(o); check("hints: an option's text that a shell would run is not on next:", l.code == 1 and h.startswith("litectl ") and "$(" not in h and "`" not in h, o)
        o = l("steps", f"open {A}/two", 'click button "Find"'); check("hints: a control copied as it is listed (button \"Find\")", l.code == 0 and "clicked button" in o, o)
        o = l("steps", f"open {A}/rows", 'click css:li:has-text("Oak") button', "read"); check("hints: li:has-text(...) finds the row", l.code == 0 and "picked: Oak" in o, o)
        o = l("steps", f"open {A}/rows", 'click css:tr:has-text("Oak") button'); check("hints: and says what the row is when it is another kind", l.code == 1 and "those words are in a <li>" in o.splitlines()[0], o)
        o = l("steps", f"open {A}/list", "repeat 9: click 'Next page'", "read"); check("hints: repeat ends well when the button greys out", l.code == 0 and "rounds: 2" in o and "Page: 3" in o, o)
        o = l("steps", f"open {A}/list", "repeat 2: click Back"); check("hints: a button greyed out from the start is still refused", l.code == 1 and "disabled" in o, o)
        o = l("steps", "sleep 1"); check("hints: sleep passes the time", l.code == 0 and "waited 1 s" in o, o)


def short():
    # B: what a reply leaves out, and the records command.
    with Lite("am-short") as l:
        U = A + "/shop"
        o = l("look", U, "--for", "2 May"); check("short: --for gives the row under its caption, not the page", "2 May High 05:02" in o and "Tides in May" in o and "Words about" not in o, o)
        o = l("look", U); check("short: a long menu is one line and is counted", "menu of 20 links" in o and "Section 9" not in o and "long menus left out" in o, o)
        check("short: a name the page cut is given whole", "Rope of many colours number 2" in o, o)
        o = l("data", "article.p"); got = [json.loads(x) for x in o.splitlines() if x.startswith("{")]
        check("short: data with no fields gives every field it finds", l.code == 0 and got == [{"title": f"Rope of many colours number {i}", "title_href": f"{A}/found?{i}", "b": f"£{i}"} for i in (1, 2)], o)
        o = l("steps", f"open {A}/tides", "data tr"); got = [json.loads(x) for x in o.splitlines() if x.startswith("{")]
        check("short: a table's fields are named by its headings", got == [{"day": "1 May", "high_water": "04:10"}, {"day": "2 May", "high_water": "05:02", "high_water_href": f"{A}/count"}], o)
        o = l("data", "tr", "--limit", "500"); check("short: data takes --limit", l.code == 0 and '"day"' in o, o)
        l("look", U); o = l("find", "Section 9"); check("short: find still finds a menu's link", "matches: 1" in o, o)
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
        check("lean: with a picture left out it does not say whole, and says how to get it", "given: all but 1 picture" in o and "--pictures" in o and "whole" not in o, o)
        l("look", A + "/longpics"); o3 = l("read", "--all"); check("lean: nor does read --all", "all but 1 picture" in o3 and "nothing left out" not in o3, o3)
        l("look", U)
        check("lean: the text names the picture and its address", '"A red boat"' in o and "/p.png?red" in o, o)
        m = re.search(r"\[(\d+)\] \"A red boat\"", o); o = l("pictures", m[1] if m else "1"); f = re.search(r"saved_to: (.*)", o)
        check("lean: one picture is fetched to a file", bool(f) and open(f[1], "rb").read() == png(), o)
        SEEN.clear(); o = l("look", U, "--pictures"); check("lean: --pictures loads the page in full", "mode: full, because asked for" in o and asked("p.png?red") and asked("f.woff2"), o + str(SEEN))
        check("lean: and that is the whole page", "given: whole page" in o, o)
        o = l("look", A + "/count"); check("lean: a page with no pictures is still whole", "given: whole page" in o and "mode: lean" in o, o)
        o = l("look", A + "/part"); check("lean: a line that waits for its picture: not whole", "High water" not in o and "given: all but 1 picture" in o, o)
        o = l("look", A + "/part", "--pictures"); check("lean: and --pictures brings that line", "High water 04:12" in o and "given: whole page" in o, o)
        o = l("look", U); check("lean: the next look without it is lean again", "mode: lean" in o, o)
        SEEN.clear(); shot = os.path.join(l.dir, "a.png"); o = l("shot", shot); o2 = l("snapshot"); check("lean: shot loads the page in full first", os.path.exists(shot) and "mode: full, because shot" in o2, o + o2 + str(SEEN))
        SEEN.clear(); o = l("look", A + "/check"); check("lean: a bot check is a stop, and nothing more is loaded for it", "mode: stopped" in o and not asked("p.png"), o)
        o = l("look", A + "/late"); check("lean: an empty page is loaded in full by itself", "Here at last" in o and "mode: full, because the lean page was empty" in o, o)
        N = os.path.join(l.dir, "prof", "site-notes.json"); n = json.load(open(N))["sites"]; check("lean: the site's note says so", n.get("127.0.0.1", {}).get("step") == "full", str(n))
        SEEN.clear(); o = l("look", A + "/late"); check("lean: the next visit starts there: one load", "last time" in o and len(asked("/late")) == 1, o + str(SEEN))
        o = l("look", B + "/chart"); check("lean: a canvas page is loaded in full by itself", "Chart drawn" in o and "canvas or chart" in o, o)
        l.env.pop("LITE_SESSION", None); SEEN.clear(); o = l("look", B + "/pics"); check("lean: a person's tab loads everything", asked("p.png?red") and asked("f.woff2") and "mode:" not in o, o + str(SEEN))


def ads():
    for sw, loads in (("", {"agent": False, "person": True}), ("on", {"agent": False, "person": False}), ("off", {"agent": True, "person": True})):
        with Lite("am-ads" + sw, LITE_BLOCK_TEST_HOSTS="127.0.0.2", **({"LITE_TRACKERS": sw} if sw else {})) as l:
            l("look", A + "/count")
            for who in ("agent", "person"):
                want = loads[who]
                if who == "person": l.env.pop("LITE_SESSION", None)
                SEEN.clear(); o = l("look", A + "/ads"); check(f"ads: {who}, switch {sw or 'as it comes'}: advert script {'runs' if want else 'blocked'}", ("advert here" in o) == want and bool(asked("ad.js")) == want, o + str(SEEN))


FREE = (("Load more", "loadmore"), ("Close", "close"), ("Next", "next"), ("css:#nameless", ""), ("Like", "like"), ("Show my support", "showmysupport"), ("Save post", "savepost"), ("Post options", "postoptions"),
        ("How do I pay?", "howdoipay"), ("Connect", "connect"), ("Send me updates", "box"), ("Done", None))
ASKS = (("Delete account", "deleteaccount"), ("Pay now", "paynow"), ("Post", "post"), ("Send message", "sendmessage"), ("View and pay", "viewandpay"), ("Yes, delete it", "yesdeleteit"), ("Send reply", "sendreply"), ("Go", "/did/post-comment"))


def did(w):  # did the site get it? w: what follows /did?, or a whole address; None: a post to /did
    want = "/did" if w is None else w if w.startswith("/") else "/did?" + w
    for _ in range(20):
        if want in [p for _, p in SEEN]: return True
        time.sleep(.03)
    return False


def sent(): time.sleep(.12); return asked("/did")


def signed():
    # A person signs in to B by hand; agents then use it signed in, freely but for what plainly pays, deletes, posts or sends.
    with Lite("am-signed") as l:
        person = dict(l.env); person.pop("LITE_SESSION"); agent = l.env; U = B + "/buttons"; F = l.dir + "/signed/sites.json"
        o = l("look", B + "/who"); check("signed: before the person signs in, the ordinary store", "Cookie: none" in o and "signed_in" not in o, o)
        o = l("signin", B + "/setc"); check("signed: an agent's session cannot start a sign-in", l.code == 1 and "for a person" in o and not os.path.exists(F), o)
        l.env = person; o = l("signin", B + "/setc"); time.sleep(1); check("signed: signin opens a window for the person", l.code == 0, o)
        for a in (["snapshot"], ["read"], ["fill", "x", "y"], ["press", "a"], ["console"]):
            o = l(*a); check(f"signed: {a[0]} on the sign-in window is refused", l.code == 1 and "sign-in window" in o, o)
        l.env = agent; o = l("look", B + "/who"); check("signed: an agent then reads the site signed in, and is told the rule", "Cookie: who=owner" in o and "signed_in: yes" in o, o)
        o = l("look", A + "/who"); check("signed: another site is in the ordinary store", "Cookie: none" in o and "signed_in" not in o, o)
        l("look", B + "/social"); o = l("click", "Elsewhere"); n = re.search(r"opened: tab (\d+)", o); l("tab", n[1] if n else "0"); o = l("read"); check("signed: a link to another site opens in the ordinary store", bool(n) and "Cookie: none" in o, o)
        l("look", B + "/social")
        for x in ([], ["--confirm"]):
            o = l("fill", "Secret", "abc", *x); check(f"signed: a password is never typed {' '.join(x)}", l.code == 1 and "password" in o, o)
        for site, host in (("signed-in", B), ("ordinary", A)):
            U = host + "/buttons"; l("look", U)
            for n, w in FREE:
                SEEN.clear(); o = l("click", n); check(f"rules: {site} site, {n} needs no flag", l.code == 0 and did(w), o + str(SEEN))
                if w is None: l("look", U)
            SEEN.clear(); o = l("fill", "Filter by", "Friends"); check(f"rules: {site} site, a filter needs no flag", l.code == 0 and did("filter"), o + str(SEEN))
            for n, w in ASKS:
                SEEN.clear(); o = l("click", n); check(f"rules: {site} site, {n} is refused without --confirm", l.code == 1 and "needs --confirm" in o and not sent(), o + str(SEEN))
                o = l("click", n, "--confirm"); check(f"rules: {site} site, {n} works with it", l.code == 0 and did(w), o + str(SEEN))
                if n == "Go": l("look", U)
        U = B + "/buttons"; l("look", U)
        SEEN.clear(); o = l("click", "Post"); n = re.search(r"^next: litectl (.*?) # ", o, re.M); o = l(*shlex.split(n[1])) if n else o; check("rules: the command a refusal gives does it", l.code == 0 and did("post"), o)
        SEEN.clear(); o = l("steps", "click Post"); check("rules: refused in steps", l.code == 1 and "needs --confirm" in o and not sent(), o)
        o = l("steps", "click Post --confirm"); check("rules: and done with it in steps", l.code == 0 and did("post"), o)
        SEEN.clear(); l("click", "Write a message"); o = l("press", "Enter"); check("rules: Enter in a message box is refused", l.code == 1 and "needs --confirm" in o and not sent(), o)
        o = l("press", "Enter", "--confirm"); check("rules: and sends with it", l.code == 0 and did("enter"), o)
        SEEN.clear(); l("fill", "Words", "x"); l("click", "Words"); o = l("press", "Enter"); check("rules: Enter that sends a form to post-comment is refused", l.code == 1 and not sent(), o)
        for a in (["click", "Log out"], ["click", "Tidy up"], ["open", B + "/logout"]):
            SEEN.clear(); o = l(*a); time.sleep(.1); check(f"rules: {' '.join(a)[:20]} is refused", l.code == 1 and "needs --confirm" in o and not SEEN, o + str(SEEN))
        SEEN.clear(); o = l("click", "Pay rises stall in Leith"); check("rules: a headline is a link to follow", l.code == 0 and asked("headline"), o)
        SEEN.clear(); o = l("form", U, "Note=x", "--submit", "Pay now"); check("rules: form stops at a button that pays", l.code == 1 and "needs --confirm" in o and not sent(), o)
        o = l("form", U, "Note=x --confirm", "--submit", "Pay now", "--confirm"); check("rules: and presses it with --confirm, typing only the value", l.code == 0 and did("paynow") and '= "x"' in o, o)
        l("look", A + "/frame"); SEEN.clear(); o = l("click", "Next"); check("rules: a plain button in a frame is free", l.code == 0 and did("next"), o)
        SEEN.clear(); o = l("click", "Pay now"); check("rules: one that pays in a frame asks", l.code == 1 and "needs --confirm" in o and not sent(), o)
        o = l("click", "Pay now", "--confirm"); check("rules: and works with it", l.code == 0 and did("paynow"), o)
        l.env = person; l("open", A + "/buttons"); SEEN.clear(); o = l("click", "Pay now"); check("rules: a person's own command is never asked", l.code == 0 and did("paynow"), o)


def blocked():
    with Lite("am-blocked") as l:
        F = l.dir + "/blocked.json"; put = lambda *x: open(F, "w").write(json.dumps({"tests": {"_note": "a note", "sites": x}}))
        person = dict(l.env); person.pop("LITE_SESSION"); agent = l.env; U = C + "/buttons"
        put(); l.env = person; l("signin", C + "/setc"); time.sleep(1); l.env = agent
        o = l("look", C + "/who"); check("blocked: not listed yet: read signed in", "Cookie: who=owner" in o, o)
        put("127.0.0.3", "127.0.0.1/part"); o = l("read"); check("blocked: listed meanwhile, the open signed-in page is closed to agents", l.code == 1 and "block list" in o and "owner" not in o, o)
        o = l("look", C + "/who"); check("blocked: listed: read signed out, and says so", "Cookie: none" in o and "block_list: yes" in o and "signed_in" not in o, o)
        l("look", U); o = l("read"); check("blocked: reading works", l.code == 0 and "Pay now" in o, o)
        o = l("press", "End"); check("blocked: so does scrolling", l.code == 0, o)
        SEEN.clear()
        for a in (["click", "Load more"], ["click", "Close"], ["click", "Pay now"], ["click", "Pay rises stall in Leith"], ["hover", "Next"], ["click", "css:#nameless"], ["fill", "Words", "x"], ["fill", "Filter by", "Friends"], ["press", "a"], ["press", "Enter"], ["steps", "click Next"], ["upload", "css:input", "/etc/hostname"]):
            for x in ([], ["--confirm"]):
                b = a[:-1] + [a[-1] + " --confirm"] if x and a[0] == "steps" else a + x
                o = l(*b); check(f"blocked: {' '.join(b)} is refused", l.code == 1 and "on the block list" in o and "blocked.json" in o, o)
        check("blocked: and nothing was sent", not sent() and not SEEN, str(SEEN))
        l.env = person; o = l("signin", C + "/setc"); check("blocked: signin is refused for it", l.code == 1 and "block list" in o, o)
        l("open", U); SEEN.clear(); o = l("click", "Pay now"); check("blocked: a person's own window is not held back", l.code == 0 and did("paynow"), o)
        l.env = agent; l("look", A + "/frame-listed"); SEEN.clear(); o = l("click", "Next", "--confirm"); check("blocked: nor may an agent press in a frame of it", l.code == 1 and "block list" in o and not sent(), o)
        put("127.0.0.2/part"); l.env = person; l("signin", B + "/setc"); time.sleep(1); l.env = agent; l("look", B + "/hop")
        o = l("click", "Hop"); check("blocked: a signed-in page that moves to a listed part shows an agent nothing", l.code == 1 and "SECRET" not in o and "block list" in o, o)
        open(F, "w").write("monzo.com"); o = l("look", A + "/count"); check("blocked: a list that is not JSON is said on every page", "block_list:" in o and "not valid JSON" in o, o)


def confirm():
    with Lite("am-confirm") as l:
        O = l.dir + "/confirm-off.json"; person = dict(l.env); person.pop("LITE_SESSION"); agent = l.env
        def p(*a): l.env = person; o = l("confirm", *a); l.env = agent; return o
        def post(host): l("look", host + "/buttons"); SEEN.clear(); o = l("click", "Post"); return o, l.code == 0 and did("post")
        for a in ([], ["off", "127.0.0.2"], ["on", "127.0.0.2"], ["off", "all", "--for", "2h"]):
            o = l("confirm", *a); check(f"confirm: an agent's session is refused: confirm {' '.join(a)}", l.code == 1 and "only a person" in o and not os.path.exists(O), o)
        check("confirm: on everywhere as it comes", "confirm: on for every site" in p())
        o = p("off", "127.0.0.2"); check("confirm: off for a site", "off for 127.0.0.2 for good" in o and json.load(open(O)) == {"127.0.0.2": "always"}, o)
        o, ok = post(B); check("confirm: its Post is free, and the reply says why", ok and "confirm: off for 127.0.0.2 for good" in o, o)
        o = l("click", "Load more"); check("confirm: a button that never asked says nothing of it", "confirm:" not in o, o)
        o = l("look", B + "/buttons", "click Post"); check("confirm: said in look too", "confirm: off for" in o, o)
        o = l("steps", "click Post"); check("confirm: and in steps", "confirm: off for" in o, o)
        l("look", A + "/frame"); o = l("click", "css:body"); o, ok = post(A); check("confirm: another site still asks", not ok and "needs --confirm" in o, o)
        o = p("on", "127.0.0.2"); o, ok = post(B); check("confirm: on again", not ok and "needs --confirm" in o and json.load(open(O)) == {}, o)
        o = p("off", "127.0.0.2", "--for", "2h"); t = json.load(open(O))["127.0.0.2"]; left = calendar.timegm(time.strptime(t, "%Y-%m-%dT%H:%M:%SZ")) - time.time(); check("confirm: off for 2h is written as a time 2 hours on", 7100 < left <= 7201, t + o)
        o, ok = post(B); check("confirm: free till then, and says when", ok and re.search(r"confirm: off for 127\.0\.0\.2 until .*\d\d:\d\d", o), o)
        soon = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() + 3)); open(O, "w").write(json.dumps({"127.0.0.2": soon, "x.org": "always"}))
        o, ok = post(B); check("confirm: an entry about to end still counts", ok, o)
        time.sleep(3.2); o, ok = post(B); check("confirm: past its time it asks again by itself, and the entry is tidied away", not ok and "needs --confirm" in o and json.load(open(O)) == {"x.org": "always"}, o + open(O).read())
        o = p("off", "all"); check("confirm: all needs a time", l.code == 1 and "only be off for a time" in o, o)
        p("off", "all", "--for", "30m"); (o, ok), (o2, ok2) = post(A), post(B); check("confirm: all for 30m frees every site", ok and ok2 and "off for every site until" in o, o + o2)
        l("look", A + "/frame"); SEEN.clear(); o = l("click", "Pay now"); check("confirm: in a frame too, and says so", l.code == 0 and did("paynow") and "confirm: off for" in o, o)
        open(l.dir + "/blocked.json", "w").write('{"t":["127.0.0.3"]}'); o, ok = post(C); check("confirm: a block-listed site is not freed", not ok and "on the block list" in o, o)
        o = p("off", "127.0.0.3"); check("confirm: nor can it be named", l.code == 1 and "block list" in o, o)
        for t in ("2", "soon", "-1h"): o = p("off", "127.0.0.2", "--for", t); check(f"confirm: --for {t} is refused", l.code == 1 and "is not a time" in o, o)
        p("on", "all"); o, ok = post(A); check("confirm: on all: every site asks again", not ok and json.load(open(O)) == {}, o)
        open(O, "w").write("off"); o, ok = post(A); check("confirm: a file that is not JSON frees nothing", not ok and "needs --confirm" in o, o)


def typed():
    # --confirm is never typed into a page, wherever it stands.
    with Lite("am-typed") as l:
        U = A + "/filters"; l("look", U); r = re.search(r'\[(\d+)\][^\n]*"Your post', l("snapshot")); ref = r[1] if r else "0"
        for a in (["fill", "Your post", "Hello", "--confirm"], ["fill", "Your post", "Hello --confirm"], ["fill", "--confirm", "Your post", "Hello"], ["fill", "Your post", "--confirm Hello"], ["fill", "css:input[name=t]", "Hello", "--confirm"], ["fill", ref, "Hello", "--confirm"], ["fill", ref, "Hello --confirm"],
                  ["steps", 'fill "Your post" Hello --confirm'], ["steps", 'fill "Your post" "Hello --confirm"'], ["steps", 'fill "Your post" --confirm "Hello"'], ["steps", 'fill "Your post" --confirm Hello'], ["steps", "fill css:input[name=t] --confirm Hello"], ["steps", f"fill {ref} --confirm Hello"], ["steps", f"try: fill {ref} Hello --confirm --wait typed"],
                  ["look", 'fill "Your post" Hello --confirm'], ["look", 'fill "Your post" --confirm "Hello"'], ["form", U, "Your post=Hello --confirm"], ["form", U, "Your post=--confirm Hello"]):
            l("fill", "css:input[name=t]", "x"); o = l(*a); o2 = l("read"); check(f"typed: {' '.join(a)[:60]}: Hello only", "typed: [Hello]" in o2, o + o2)
            if a[0] == "form": check("typed: and the form's reply says what it typed", '= "Hello"' in o, o)
        o = l("fill", "Your post", "one --confirm two"); o = l("read"); check("typed: nor from the middle of a text", "typed: [one two]" in o, o)


def quotes():
    # What five AI runs got wrong through no fault of theirs.
    with Lite("am-quotes") as l:
        U = A + "/quotes"; op = f"open {U}"
        for st in ('query "[title=\\"Click me\\"]"', 'query [title=\\"Click me\\"]', "query '[title=\"Click me\"]'"):
            o = l("steps", op, st); check(f"quotes: {st}", l.code == 0 and "not a valid" not in o and "Pick" in o, o)
        for st in ('click css:button[title=\\"Click me\\"]', 'click "css:button[title=\\"Click me\\"]"', 'if exists "button[title=\\"Click me\\"]": click Pick'):
            o = l("steps", op, st, "read"); check(f"quotes: {st}", l.code == 0 and "picked: it" in o, o)
        o = l("steps", op, 'fill "css:input[name=\\"q\\"]" "two words"'); check("quotes: in a fill", l.code == 0 and '"two words"' in o, o)
        o = l("look", U, 'click css:button[title=\\"Click me\\"]'); check("quotes: and in look", l.code == 0 and "picked: it" in o, o)
        o = l("look", U); check("list: a closed drop-down's note is not about a menu", "click its menu" not in o and "fill NAME OPTION" in o, o)
        o = l("click", "Kayak"); h = (re.search(r"^next: (.*)", o, re.M) or ["", ""])[1]; check("list: clicking an option says how to choose it", l.code == 1 and "fill NAME OPTION" in o and h == "litectl fill \"Boat type\" 'Kayak'", o)
        o = l(*shlex.split(h)[1:]) if h else ""; o2 = l("read"); check("list: and that command does", l.code == 0 and "picked: Kayak" in o2, o + o2)
        for t in ("try click Absent", "try: click Absent"):
            o = l("look", U, t, "click Pick"); check(f"try: {t} in look: reported, and the rest runs", l.code == 0 and "failed (try" in o and "picked: it" in o, o)
            o = l("steps", op, t, "click Pick", "read"); check(f"try: {t} in steps", l.code == 0 and "failed (try" in o and "picked: it" in o, o)
        o = l("look", U, "try: click Pick"); check("try: one that works is done", l.code == 0 and "picked: it" in o and "failed" not in o, o)
        o = l("steps", op, "repeat 2: try: click Absent; click Pick", "read"); check("try: with a colon inside repeat", l.code == 0 and "picked: it" in o, o)


def fetch():
    # D: with LITE_FETCH=on a page whose HTML holds its words needs no page process.
    PAGES["/plain"] = "<title>Plain &amp; simple</title><h1>Tides</h1>" + WORDS + "<table><tr><td>2 May<td>High 05:02</table><p hidden>Not shown</p>"
    PAGES["/built"] = "<title>Built</title><div id=r></div><script>r.textContent='Built by a script'</script>"
    with Lite("am-fetch", LITE_FETCH="on") as l:
        o = l("look", A + "/plain"); check("fetch: the words come with no page process", "mode: fetch" in o and "2 May High 05:02" in o and "Plain & simple" in o and "Not shown" not in o and l.pages() == 0, o)
        o = l("look", A + "/plain", "--for", "2 May"); check("fetch: --for gives the row", "mode: fetch" in o and "High 05:02" in o and "Plain words" not in o, o)
        o = l("look", A + "/built"); check("fetch: a page a script builds goes to a lean tab in the same command", "mode: lean, because " in o and "Built by a script" in o, o)
        o = l("look", A + "/plain", "--for", "absent"); check("fetch: words that are not there are looked for in a tab", "mode: lean" in o and "0" in o, o)
        o = l("look", A + "/unseen"); check("fetch: what a reader would not see is left out", "mode: fetch" in o and "Shown words" in o and "Summary" in o and not re.search("SECRET", o), o)
        o = l("look", A + "/count", "click Count"); check("fetch: a page to act on is opened", "mode: lean" in o and "1" in o, o)


def crawl():
    # G: many pages in one command; robots.txt; a page a script builds goes to a tab.
    link = lambda *n: "".join(f"<p><a href=/c/{i}>Page {i}</a>" for i in n)
    PAGES["/robots.txt"] = "User-agent: *\nDisallow: /c/3\n"
    PAGES["/c/"] = "<title>Start</title>" + WORDS + link(1, 2, 3, 4) + f"<a href=/count>Off the path</a> <a href={B}/c/9>Another site</a>"
    PAGES["/c/1"] = "<title>One</title><h1>One</h1>" + WORDS + link(2, 5); PAGES["/c/2"] = "<title>Two</title>" + WORDS + "<ul><li><b>Ash</b><li><b>Oak</b></ul>"
    PAGES["/c/3"] = "<title>Kept out</title>" + WORDS
    for i in (4, 5): PAGES[f"/c/{i}"] = f"<title>Built</title><div id=root></div><script>root.textContent='Built page {i}'</script>"
    with Lite("am-crawl") as l:
        F = l.dir + "/a.jsonl"; SEEN.clear(); t = time.time(); o = l("crawl", A + "/c/", "--follow", "/c/", "--out", F, "--rate", "10"); r = {x["url"].split("/c/")[1]: x for x in map(json.loads, open(F))}
        check("crawl: every page on the path, once, and no other", sorted(r) == ["", "1", "2", "3", "4", "5"] and "6 page(s)" in o and not asked("/count") and not asked("/c/9"), o + str(sorted(r)))
        check("crawl: plain pages need no tab", all(r[k].get("mode") == "fetch" and "Plain words" in r[k]["text"] for k in ("", "1", "2")) and r["1"]["title"] == "One", str(r.get("1")))
        check("crawl: pages a script builds are read in a tab, and it says why", all(r[k].get("mode") == "lean" and f"Built page {k}" in r[k]["text"] and r[k]["because"] for k in ("4", "5")), str(r.get("4")))
        check("crawl: robots.txt is obeyed", "robots.txt" in r["3"].get("error", "") and not asked("/c/3") and len(asked("/robots.txt")) == 1, str(r.get("3")))
        check("crawl: its tabs are closed after", l.pages() == 0 or "crawl" not in l("tabs", "--all"), l("tabs", "--all"))
        o = l("crawl", A + "/c/", "--out", F); check("crawl: a file that is there is not written over", l.code == 1 and "there already" in o and len(r) == 6 == len(open(F).readlines()), o)
        t = time.time(); o = l("crawl", *[A + f"/c/{i}" for i in ("", 1, 2)], A + "/count", "--max", "3"); d = time.time() - t; check("crawl: two pages a second for one site; --max stops it", 1 <= d < 6 and "3 page(s)" in o and "left: 1" in o, f"{d:.1f} s " + o)
        o = l("crawl", A + "/c/2", "--data", "li", "--field", "tree=b"); check("crawl: --data gives records", '{"tree":"Ash"}' in o and '{"tree":"Oak"}' in o, o)
        l("look", A + "/longdata"); o = l("data", "li", "--limit", "40000"); check("data: a long reply is whole", "row 299" in o and "cut:" not in o, o[:200] + o[-300:])
    with Lite("am-crawl2") as l2:
        os.makedirs(l2.dir + "/signed"); open(l2.dir + "/signed/sites.json", "w").write('["127.0.0.2"]'); SEEN.clear()
        o = l2("crawl", B + "/c/"); check("crawl: a site the person signed in to is never crawled", l2.code == 1 and "signed-in" in o and not SEEN, o + str(SEEN))


def arrived(host, part=""): return [(h, p) for h, p in SEEN if h == host.split("//")[1] and p.startswith(part)]


def stops():
    # 1: a tab of the signed-in store sends nothing to a listed address, on another site or the same one.
    with Lite("am-stops") as l:
        F = l.dir + "/blocked.json"; put = lambda *x: open(F, "w").write(json.dumps({"t": x}))
        person = dict(l.env); person.pop("LITE_SESSION"); agent = l.env; put(); l.env = person
        for h in (B, C): l("signin", h + "/setc"); time.sleep(.7)
        l.env = agent; o = l("look", C + "/who"); check("stops: before it is listed the other site is signed in", "who=owner" in o, o)
        l("look", B + "/part/first"); l("look", B + "/count")
        put("127.0.0.3", "127.0.0.2/part")
        for name, host, part, T in (("another site", C, "", C + "/who?x"), ("a part of the same site", B, "/part", B + "/part/x")):
            PAGES.update({"/moves": f"<title>Moves</title><p>moving</p><script>setTimeout(()=>{{location.href='{T}'}},50)</script>",
                      "/meta": f"<title>Meta</title><meta http-equiv=refresh content='0;url={T}'><p>meta</p>",
                      "/framed": f"<title>Framed</title><p>Words round it</p><iframe src='{T}'></iframe>",
                      "/ways": f"<title>Ways</title><form action='{T}' method=post><input name=a value=1><button>Done</button></form><form action='{T}'><input name=b value=1><button>Look up</button></form>"
                               f"<form action='{T}' method=post target=_blank><button>New tab</button></form><form action='/to?{T}' method=post><input name=c value=1><button>Round</button></form><button onclick=\"location.assign('{T}')\">Move</button>"
                               f"<button onclick=\"fetch('{T}',{{method:'POST',credentials:'include',mode:'no-cors'}}).then(()=>o.textContent='went',()=>o.textContent='was refused')\">Fetch</button>"
                               f"<button onclick=\"navigator.sendBeacon('{T}','x')\">Beacon</button><button onclick=\"fetch('/to?{T}',{{credentials:'include',mode:'no-cors'}}).then(()=>o.textContent='went',()=>o.textContent='was refused')\">Fetch round</button><p id=o></p>",
                      "/parts": f"<title>Parts</title><script src='{T}'></script><link rel=stylesheet href='{T}'><img src='{T}'><p>Parts</p>"})
            def quiet(what, o, said=True):
                time.sleep(.25); got = arrived(host, part); check(f"stops: {name}: {what}: nothing arrives" + (", and it says so" if said else ""), not got and (not said or "block list" in o), str(got) + o)
            for way, u in (("a redirect", "/to?" + T), ("a script move", "/moves"), ("a refresh", "/meta"), ("a frame", "/framed")):
                SEEN.clear(); o = l("look", B + u); time.sleep(.3); quiet(way, o + l("read"))
            for _ in range(2):
                SEEN.clear(); l("open", B + "/later?" + T); o = l("click", "css:body"); quiet("a redirect, then a click at once", o + l("read"))
            for b in ("Done", "Look up", "New tab", "Round", "Move"):
                l("look", B + "/ways"); SEEN.clear(); o = l("click", b, "--confirm"); quiet(f"button {b}", o)
            for b in ("Fetch", "Fetch round", "Beacon"):
                l("look", B + "/ways"); SEEN.clear(); o = l("click", b); o2 = l("read"); quiet(f"button {b}", o, False)
                if b != "Beacon": check(f"stops: {name}: {b}: the page is told it failed", "was refused" in o2, o2)
            SEEN.clear(); COOKIES.clear(); l("look", B + "/parts", "--pictures"); time.sleep(.3); c = [x for x in COOKIES if x[0] == host[7:] and x[1].startswith(part + "/" if part else "/who")]
            check(f"stops: {name}: a script, style or picture goes without the sign-in", not c, str(c) + str(SEEN))
        l("look", B + "/parts", "--pictures"); o = l("query", "img"); r = re.search(r"\[(\d+)\]", o); SEEN.clear(); o = l("pictures", r[1] if r else "1"); check("stops: a picture there is not fetched by itself either", l.code == 1 and "block list" in o and not arrived(B, "/part/"), o + str(SEEN))
        put(); l("look", B + "/part/first"); put("127.0.0.2/part"); SEEN.clear(); o = l("reload"); quiet("reload of a page listed meanwhile", o)
        put(); l("look", B + "/part/first"); l("click", "css:body"); l("open", B + "/count"); l("look", B + "/hop"); put("127.0.0.2/part"); SEEN.clear(); l("back"); l("back"); time.sleep(.3); check("stops: back to one: nothing arrives", not arrived(B, "/part"), str(SEEN))
        put("127.0.0.3"); o = l("look", B + "/who"); check("stops: the signed-in site itself still works", "who=owner" in o, o)
        l("look", B + "/buttons"); SEEN.clear(); o = l("click", "Done"); check("stops: and its own forms are sent", did(None), o)


def moment():
    # 2: the page acted on is checked as the action is done, not as the command comes in.
    with Lite("am-moment") as l:
        open(l.dir + "/blocked.json", "w").write('["127.0.0.3"]'); l("look", A + "/count"); SEEN.clear()
        for i, a in enumerate((["click", "Next"], ["click", "Next", "--confirm"], ["click", "css:#nameless"], ["fill", "Filter by", "Friends"], ["press", "Enter", "css:#nameless"], ["click", "Load more"], ["click", "Close"], ["hover", "Next"])):
            l("open", A + ("/later?" if i % 2 else "/to?") + C + "/buttons"); o = l(*a); check(f"moment: open a page that leads there, then {' '.join(a)} at once", l.code == 1 and not sent(), o + str(SEEN))
        check("moment: the page itself was opened to read", len(arrived(C, "/buttons")) >= 6, str(SEEN)); o = l("read"); check("moment: and can be read", "Pay now" in o, o)
        for _ in range(3):
            SEEN.clear(); l("open", A + "/later?" + B + "/buttons"); o = l("click", "Next"); check("moment: the same on an ordinary site is free", l.code == 0 and did("next"), o)


def inside():
    # 3: a blank frame is part of the page it sits in.
    W = "<button onclick=\"parent.fetch('/did?blank')\">Blank press</button><input aria-label=Blank>"
    PAGES["/blank"] = f"<title>Blank</title><p>Holder</p><iframe id=f width=300 height=80></iframe><iframe srcdoc=\"<button onclick=&quot;parent.fetch('/did?srcdoc')&quot;>Srcdoc press</button>\" width=300 height=80></iframe><script>f.contentDocument.body.innerHTML={json.dumps(W)}</script>"
    PAGES["/holds"] = f"<title>Holds</title><iframe src={C}/blank width=600 height=400></iframe>"; PAGES["/holds-free"] = f"<title>Holds</title><iframe src={B}/blank width=600 height=400></iframe>"
    with Lite("am-inside") as l:
        open(l.dir + "/blocked.json", "w").write('["127.0.0.3"]')
        for n, w in (("Blank press", "blank"), ("Srcdoc press", "srcdoc")):
            for page in ("/holds", ""):
                l("look", (A + page) if page else C + "/blank"); SEEN.clear(); o = l("click", n, "--confirm"); check(f"inside: {n}, {'in a listed frame' if page else 'on a listed page'}: refused", l.code == 1 and "block list" in o and not sent(), o + str(SEEN))
            l("look", A + "/holds-free"); SEEN.clear(); o = l("click", n); check(f"inside: {n}, in an ordinary site's frame: free", l.code == 0 and did(w), o)
            l("look", A + "/blank"); SEEN.clear(); o = l("click", n); check(f"inside: {n}, on an ordinary page: free", l.code == 0 and did(w), o)
        # 6: a point on a listed frame.
        l("look", A + "/holds"); o = l("click", "css:iframe"); check("inside: a point on a listed frame is not said to be clicked", l.code == 1 and "clicked" not in o and "block list" in o, o)
        o = l("click", "css:body", "--at", "60,60"); check("inside: nor with --at", l.code == 1 and "did: clicked" not in o and "block list" in o, o)
        l("look", A + "/holds-free"); o = l("click", "css:iframe"); check("inside: an ordinary frame is as before", "block list" not in o, o)


def sendsto():
    # 4: an ordinary page may not send to a listed site.
    def page(T): return (f"<title>Sends</title><form action={T}/did method=post><input name=a value=1><button>Done</button></form><form action={T}/found><input name=q value=1><button>Look up</button></form>"
        f"<form action={T}/did method=post target=_blank><button>New tab</button></form><button onclick=\"fetch('{T}/did?f',{{method:'POST',mode:'no-cors'}}).then(()=>o.textContent='went',()=>o.textContent='was refused')\">Fetch</button>"
        f"<button onclick=\"navigator.sendBeacon('{T}/did?b','x')\">Beacon</button><button onclick=\"x=new XMLHttpRequest;x.open('POST','{T}/did?x');x.send('1')\">Xhr</button>"
        f"<button onclick=\"d=document.createElement('form');d.method='post';d.action='{T}/did';document.body.append(d);d.submit()\">Script form</button><a href={T}/count>A link there</a><p id=o></p>")
    PAGES["/sends"], PAGES["/sends-free"] = page(C), page(B); names = ("Done", "Look up", "New tab", "Script form", "Fetch", "Beacon", "Xhr")
    PAGES["/own"] = "<title>Own</title><p id=o>empty</p><script>fetch('/found?own').then(r=>r.text()).then(t=>o.textContent='filled in')</script>"
    with Lite("am-sendsto") as l:
        F = l.dir + "/blocked.json"; open(F, "w").write('["127.0.0.3"]')
        for n in names:
            l("look", A + "/sends"); SEEN.clear(); o = l("click", n, "--confirm"); time.sleep(.3); got = arrived(C); check(f"sendsto: {n} to a listed site: nothing arrives", not got, str(got) + o)
            if n in names[:4]: check(f"sendsto: {n}: and it says so", "block list" in o, o)
            l("look", A + "/sends-free"); SEEN.clear(); o = l("click", n, "--confirm"); time.sleep(.2); check(f"sendsto: {n} to an ordinary site: sent", arrived(B), str(SEEN) + o)
        o = l("look", A + "/sends"); SEEN.clear(); o = l("steps", "click Done", "read"); check("sendsto: said in steps too", "block list" in o and not arrived(C), o)
        l("look", A + "/sends"); o = l("click", "A link there"); check("sendsto: a link there still opens it to read", l.code == 0 and arrived(C, "/count"), o)
        o = l("look", C + "/own"); o += l("read"); check("sendsto: a listed page may fetch its own words", "filled in" in o, o)
        open(F, "w").write("[]"); l("look", A + "/sends"); SEEN.clear(); o = l("click", "Done"); check("sendsto: not listed: sent, as soon as the list says so", did(None), o)
        open(F, "w").write('["127.0.0.3"]'); SEEN.clear(); o = l("reload", "--confirm"); time.sleep(.4); check("sendsto: reload --confirm never sends it again to a site listed by then", l.code == 1 and "block list" in o and not arrived(C), str(SEEN) + o)
        l("look", A + "/sends-free"); l("click", "Done"); SEEN.clear(); o = l("reload", "--confirm"); time.sleep(.4); check("sendsto: and does to an ordinary one", did(None), str(SEEN) + o)


def spellings():
    # Build 7: a listed part of the signed-in site, however it is spelt: nothing with the sign-in arrives.
    odd = ["/%73ettings", "/settin%67s", "/settings;a/", "/%73%65%74%74%69%6E%67%73", "/%53ettings/keys", "/settings%3Ba", "/settings%2Fkeys", "//settings", "/;x/settings", "/%2fsettings", "/a/..;/settings", "/a/..%2fsettings",
           "/SETTINGS", "/a/%2e%2e/settings", "/settings"]
    free = ["/settings-app", "/a/settings", "/%61bout", "/a%20b/settings"]
    js = lambda t: json.dumps(t)
    def page(t):
        T = B + t
        return (f"<title>Odd</title><p id=o>start</p><button onclick='fetch({js(T)},{{method:\"POST\",credentials:\"include\"}}).then(()=>o.textContent=\"went\",()=>o.textContent=\"was refused\")'>Fetch</button>"
                f"<button onclick='navigator.sendBeacon({js(T)},\"x\");o.textContent=\"beacon\"'>Beacon</button><button onclick='i=new Image;i.onload=i.onerror=()=>o.textContent=\"pic\";i.src={js(T)}'>Picture</button>"
                f"<form action='{T}' method=post><input name=a value=1><button>Done</button></form><button onclick='location.assign({js(T)})'>Move</button>")
    with Lite("am-spell", LITE_LEAN="off") as l:
        F = l.dir + "/blocked.json"; open(F, "w").write('["127.0.0.2/settings"]')
        person = dict(l.env); person.pop("LITE_SESSION"); agent = l.env; l.env = person; l("signin", B + "/setc"); time.sleep(.7); l.env = agent
        o = l("look", B + "/who"); check("spellings: the site is signed in", "who=owner" in o, o)
        for i, t in enumerate(odd + free):
            PAGES[f"/odd{i}"] = page(t); l("look", B + f"/odd{i}"); COOKIES.clear(); SEEN.clear()
            for b in ("Fetch", "Beacon", "Picture"): l("click", b)
            time.sleep(.2); own = lambda s: [x for x in s if x[0] == B[7:] and not x[1].startswith("/odd") and "favicon" not in x[1]]
            if t in free: check(f"spellings: {t} is another page: all three arrive signed in", len(own(COOKIES)) == 3, str(SEEN)); continue
            check(f"spellings: {t}: fetch, beacon and picture: no sign-in arrives", not own(COOKIES) and len(own(SEEN)) <= 1, str(COOKIES) + str(SEEN))
            for b in ("Done", "Move"):
                l("look", B + f"/odd{i}"); COOKIES.clear(); SEEN.clear(); o = l("click", b, "--confirm"); time.sleep(.2); check(f"spellings: {t}: {b}: nothing arrives", not own(COOKIES) and not own(SEEN), str(SEEN) + o)
            SEEN.clear(); COOKIES.clear(); o = l("look", B + t); check(f"spellings: {t}: opened by address: signed out", not own(COOKIES), str(COOKIES) + o)


def words():
    # Build 7: a job application asks; Share is free; --confirm as a step of its own.
    PAGES["/apply"] = "<title>Apply</title>" + "".join(f"<button onclick=\"fetch('/did?a{i}')\" {x}>{n}</button> " for i, (n, x) in enumerate([("Easy Apply", "aria-label='Easy Apply to Deckhand at Harbour Ltd'"), ("Submit application", ""), ("Apply now", ""), ("Share", ""), ("Apply filters", ""), ("Easy Apply filter", "")])) + "<a href=/did?link>Apply now</a>"
    with Lite("am-apply") as l:
        l("look", A + "/apply")
        for i, n in enumerate(("Easy Apply", "Submit application", "css:button:nth-of-type(3)", "Share", "Apply filters", "Easy Apply filter")):
            SEEN.clear(); o = l("click", n)
            if i > 2: check(f"words: {n} is free", l.code == 0 and did(f"a{i}"), o); continue
            check(f"words: {n} asks", l.code == 1 and "needs --confirm" in o and not sent(), o); o = l("click", n, "--confirm"); check(f"words: {n} works with --confirm", l.code == 0 and did(f"a{i}"), o)
        SEEN.clear(); o = l("click", "css:a"); check("words: an Apply now link asks", l.code == 1 and "needs --confirm" in o and not sent(), o)
        SEEN.clear(); o = l("steps", "click Share", "click Submit application", "--confirm", "read"); check("words: --confirm as a step: refused before anything, with the step rewritten", l.code == 1 and not sent() and "'click Submit application --confirm'" in o, o)
        nx = re.search(r"next: litectl (.*?) # ", o); SEEN.clear(); o = l(*shlex.split(nx[1])) if nx else o; check("words: and its next: line works as it is", l.code == 0 and did("a1") and did("a3"), o)
    # 5: press KEY css:... keeps --confirm. 6: more words that ask.
    asks = ("Proceed to pay", "Checkout", "Proceed to checkout", "Transfer £50", "Transfer money", "Transfer 50 GBP"); free = ("Check out our boats", "Transfer files", "Transfer 3 photos", "Proceed", "Pay rises explained")
    PAGES["/words"] = "<title>Words</title>" + "".join(f"<button id=b{i} onclick=\"fetch('/did?w{i}')\">{n}</button> " for i, n in enumerate(asks + free)) + "<div class=box><button id=p onclick=\"fetch('/did?p')\">Post</button></div>"
    with Lite("am-words") as l:
        l("look", A + "/words")
        for t in ("css:#p", "css:.box button"):
            SEEN.clear(); o = l("press", "Enter", t); check(f"words: press Enter {t} asks", l.code == 1 and "needs --confirm" in o and not sent(), o)
            o = l("press", "Enter", t, "--confirm"); check(f"words: and is done with --confirm", l.code == 0 and did("p"), o)
            SEEN.clear(); o = l("steps", f"press Enter {t} --confirm"); check(f"words: in steps too", l.code == 0 and did("p"), o)
        for i, n in enumerate(asks + free[:-1]):
            SEEN.clear(); o = l("click", n)
            if n in free: check(f"words: {n} is free", l.code == 0 and did(f"w{i}"), o); continue
            check(f"words: {n} asks", l.code == 1 and "needs --confirm" in o and not sent(), o); o = l("click", n, "--confirm"); check(f"words: {n} works with --confirm", l.code == 0 and did(f"w{i}"), o)
        shipped = json.load(open(T.ROOT + "/src/blocked.json")); have = [x for g in shipped.values() for x in g["sites"]]
        for x in ("myaccount.google.com", "tsb.co.uk", "firstdirect.com", "chase.co.uk", "mail.yahoo.com", "outlook.office365.com"): check(f"words: {x} is on the list as it comes", x in have)


def apply2():
    # Build 8, 6.
    PAGES["/apply2"] = "<title>Apply</title>" + "".join(f"<button onclick=\"fetch('/did?b{i}')\">{n}</button> " for i, n in enumerate(APPLY2)) + "<a href=/did?link>Apply for this role</a>"
    with Lite("am-apply2") as l:
        l("look", A + "/apply2")
        for i, n in enumerate(APPLY2):
            SEEN.clear(); o = l("click", n)
            if i > 2: check(f"apply2: {n} is free", l.code == 0 and did(f"b{i}"), o); continue
            check(f"apply2: {n} asks", l.code == 1 and "needs --confirm" in o and not sent(), o); o = l("click", n, "--confirm"); check(f"apply2: {n} works with --confirm", l.code == 0 and did(f"b{i}"), o)
        SEEN.clear(); o = l("click", "Apply for this role"); check("apply2: a link of that name asks", l.code == 1 and "needs --confirm" in o and not sent(), o)


APPLY2 = ("Apply to job", "Apply for this job", "Apply to this position", "Apply", "Apply filters", "Apply to all")


def agentonly():
    # 8: LITE_AGENT_ONLY=1: every command is an agent's, and only the person's own files count.
    with Lite("am-only", LITE_AGENT_ONLY="1") as l:
        open(l.dir + "/blocked.json", "w").write('["127.0.0.3"]'); open(l.dir + "/confirm-off.json", "w").write('{"127.0.0.1":"always"}')
        l("look", A + "/buttons"); named = dict(l.env); hidden = dict(l.env); hidden.pop("LITE_SESSION"); hidden.pop("LITE_AGENT_ONLY")
        for who, env in (("a named session", named), ("no session name", hidden), ("a blank name", dict(hidden, LITE_SESSION=" ")), ("a name that is not one", dict(hidden, LITE_SESSION="a b!"))):
            l.env = env; l("look", A + "/buttons"); SEEN.clear(); o = l("click", "Post"); check(f"agentonly: {who}: Post asks, whatever a setting says of the confirm", l.code == 1 and "needs --confirm" in o and not sent(), o)
            for a in (["confirm"], ["confirm", "off", "127.0.0.1"], ["signin", B + "/setc"]):
                o = l(*a); check(f"agentonly: {who}: {' '.join(a)[:20]} is refused", l.code == 1 and "person" in o, o)
        o = l("look", C + "/buttons"); check("agentonly: a list named by a setting does not count", "block_list" not in o and "Pay now" in o, o)
        # Build 7: the switch is the browser's: what the agent's own commands have in their environment changes nothing.
        l.env = named
        for who, env in (("unset", hidden), ("0", dict(hidden, LITE_AGENT_ONLY="0")), ("off, with a name", dict(named, LITE_AGENT_ONLY="off"))):
            l.env = named; l("look", A + "/buttons"); l.env = env; l("open", A + "/buttons"); SEEN.clear(); o = l("click", "Pay now"); check(f"agentonly: started with it, the agent's own {who}: Pay now asks", l.code == 1 and "needs --confirm" in o and not sent(), o)
            o = l("confirm", "off", "all", "--for", "1h"); check(f"agentonly: started with it, the agent's own {who}: confirm off is refused", l.code == 1 and "only a person" in o, o)
        # Build 8: nobody quits it over the socket (and so starts it again without the switch).
        for who, env in (("a named session", named), ("no session name", hidden), ("the agent's own 0", dict(hidden, LITE_AGENT_ONLY="0"))):
            l.env = env; o = l("quit"); check(f"agentonly: {who}: quit is refused, and says why", l.code == 1 and "LITE_AGENT_ONLY" in o and "did: quit" not in o, o)
        l.env = named; o = l("look", A + "/count"); check("agentonly: and lite is still there", l.code == 0 and "Count" in o, o)
    with Lite("am-only2") as l:  # a lite started without it, and an agent whose launcher set it
        l("look", A + "/count"); l.env.pop("LITE_SESSION"); l.env["LITE_AGENT_ONLY"] = "1"; o = l("confirm"); check("agentonly: set for the agent alone, a nameless command is still an agent's", l.code == 1 and "only a person" in o, o)


def ends():
    # Build 8, 1: a loop stops when the list does, and gives back what every round read.
    row = lambda k: f"<p>Row of page {k}</p>"
    pager = lambda js: "<title>Pager</title><div id=o>" + row(1) + "</div><button id=n onclick=\"" + js + "\">Next page</button><script>k=1;go=()=>{k++;o.innerHTML='<p>Row of page '+k+'</p>'}</script>"
    PAGES["/p-grey"] = pager("go();this.disabled=k>2")
    PAGES["/p-gone"] = pager("go();if(k>2)this.remove()")
    PAGES["/p-last"] = pager("if(k<3)go();g.textContent='Page '+k+' of 3'") + "<span id=g>Page 1 of 3</span>"
    PAGES["/p-late"] = pager("this.disabled=true;setTimeout(()=>{go();n.disabled=k>3},700)")
    PAGES["/p-one"] = "<title>One</title><p>Row of page 1</p><button disabled>Next page</button>"
    PAGES["/quiet"] = "<title>Quiet</title><button onclick=\"fetch('/did?q')\">Tap</button><button onclick=\"fetch('/did?later');setTimeout(()=>{n.textContent=+n.textContent+1},50)\">Add</button><b id=n>0</b>"
    with Lite("am-ends") as l:
        rows3 = lambda o: all(f"Row of page {k}" in o for k in (1, 2, 3))
        for p, why, most in (("grey", "greyed out", 2500), ("gone", "gone", 3000), ("last", "changed nothing", 2500)):
            for body in ('try click "Next page"; read', 'click "Next page"; read', "try click Next page; find Row"):
                o = l("steps", f"open {A}/p-{p}", f"repeat 14: {body}"); check(f"ends: {p}: {body}: stops at once, with pages 2 and 3 ({l.ms:.0f} ms)", l.code == 0 and l.ms < most and "no more pages after 2 presses" in o and why in o and "Row of page 2" in o and "Row of page 3" in o, o)
            o = l("steps", f"open {A}/p-{p}", 'repeat 14: read; click "Next page"'); check(f"ends: {p}: read first: all three pages ({l.ms:.0f} ms)", l.code == 0 and l.ms < most and "no more pages after 2 presses" in o and rows3(o), o)
        o = l("steps", f"open {A}/p-late", 'repeat 9: click "Next page"; read'); check("ends: a button greyed out while its page comes is not the end", l.code == 0 and "after 3 presses" in o and "Row of page 4" in o, o)
        o = l("steps", f"open {A}/p-one", 'repeat 9: try click "Next page"; read'); check(f"ends: only one page: read once ({l.ms:.0f} ms)", l.code == 0 and l.ms < 3500 and "after 0 presses" in o and o.count("Row of page 1") == 1 and "Row of page 1" in o, o)
        o = l("steps", f"open {A}/list", 'until text "Page: 9": try click "Next page"'); check(f"ends: until, with the end first ({l.ms:.0f} ms)", l.code == 0 and l.ms < 2500 and "stopped unmet" in o and "greyed out" in o, o)
        PAGES["/lock"] = "<title>Lock</title><button onclick=\"n.textContent=+n.textContent+1;this.disabled=n.textContent>2\">Add</button><b id=n>0</b>"
        o = l("steps", f"open {A}/lock", "repeat 9: click Add"); check("ends: another button that greys out ends it too, not called a page", l.code == 0 and "nothing more to press after 3 presses" in o, o)
        SEEN.clear(); o = l("steps", f"open {A}/quiet", "repeat 4: click Tap"); n = len([x for x in SEEN if x[1] == "/did?q"]); check(f"ends: a button that shows nothing is still pressed 4 times ({n}, {l.ms:.0f} ms)", l.code == 0 and n == 4 and "ran all 4 rounds" in o, o)
        o = l("steps", f"open {A}/quiet", "repeat 5: click Add", "read"); check("ends: and one that counts, 5 times", l.code == 0 and "ran all 5 rounds" in o and re.search(r"\b5\b", o.split("last_round")[-1]), o)
        o = l("steps", f"open {A}/list", "repeat 20: press End"); check(f"ends: End at the bottom ({l.ms:.0f} ms)", l.code == 0 and l.ms < 3500 and "changed nothing" in o, o)


def fails():
    # Build 8, 3: an item that prints `error:` makes the reply an error, first line, last line and exit code.
    with Lite("am-fails") as l:
        l("look", A + "/count")  # (a first command's reply starts with the note that lite was started)
        for it in ("data ':::'", "query ':::'", "read --section Nowhere"):
            o = l("look", A + "/rows", it, "outline"); e = o.strip().splitlines()
            check(f"fails: look with {it}: said first and last, exit 1, the rest still run", l.code == 1 and e[0].startswith("error: item 2") and e[-1].startswith("failed: item 2") and e[1].startswith("next: ") and "item: outline" in o, o)
            o = l("steps", f"open {A}/rows", it, "read"); e = o.strip().splitlines(); check(f"fails: steps with {it}", l.code == 1 and e[0].startswith("error: step 2") and "error:" not in "\n".join(e[1:]) and (len(e) < 3 or e[-1].startswith("failed: step 2")), o)
        o = l("look", A + "/rows", "try data ':::'", "outline"); check("fails: with try it is no failure", l.code == 0 and "failed: item" not in o, o)
        o = l("look", A + "/rows", "data li t=b"); check("fails: a good item is still a success", l.code == 0 and "Ash" in o and "failed:" not in o, o)
        o = l("look", A + "/rows", "find Nowhere"); check("fails: and finding nothing is an answer", l.code == 0 and "matches: 0" in o, o)
        o = l("--json", "look", A + "/rows", "data ':::'"); check("fails: in JSON too", l.code == 1 and json.loads(o)["ok"] is False, o)


def formlist():
    # Build 8, 4: form with nothing to fill says what there is.
    PAGES["/ask"] = "<title>Ask</title><a href=/count>Away</a><form action=/found><label>Full name <input name=n value=Ada></label><label>Country <select name=c><option>Norway<option>Spain</select></label><label><input type=checkbox name=t> Terms</label><button>Send it</button></form>"
    with Lite("am-form") as l:
        l("look", A + "/count")
        for a in (["form", A + "/ask"], ["form"]):
            SEEN.clear(); o = l(*a); check(f"formlist: {' '.join(a)[:5]}{' URL' if a[1:] else ''}: fields and buttons, nothing sent", l.code == 0 and o.startswith("did: nothing filled or pressed") and all(x in o for x in ("Full name", "Country", "Terms", "Send it", "3 field(s) and 1 button(s)")) and "Away" not in o and not any(x[1].startswith("/found") for x in SEEN), o)
        o = l("form", A + "/count"); check("formlist: a page with no form", l.code == 0 and "0 field(s)" in o and "Count" in o, o)
        o = l("form", A + "/ask", "--submit", "Send it"); check("formlist: --submit alone is still refused", l.code == 1 and "nothing was filled or sent" in o, o)


# Build 9, 1: the tester's stand-ins (scorecard claims9b.py and claims9c.py). A list of three
# pages whose next page comes after D seconds, by a page timer or from the server.
BEFORE = {"on": ("the button stays on", "", ""), "grey": ("greyed out", "N.disabled=true;", ""), "number": ("greyed out, the page number changes at once", "N.disabled=true;G.textContent=num(n+1);", ""),
          "gone": ("the button is taken away", "N.remove();", "F.append(N);"), "loading": ("the rows go and it says Loading", "N.disabled=true;U.innerHTML='<li>Loading...</li>';", "")}


def slow_page(kind, d, uneven, count, how="timer", stuck=9):
    _, before, after = BEFORE[kind]
    row = "[1,2,3,4].map(i=>'<li>Slow row '+p+'-'+i+(" + ("' berth'.repeat(p)" if uneven else "''") + ")+'</li>').join('')"
    get = f"await new Promise(r=>setTimeout(r,{d * 1000:.0f}))" if how == "timer" else "await fetch('/slow')"
    num = {"plain": "'Page '+p", "of": "'Page '+p+' of 3'", "range": "(p*4-3)+' to '+(p*4)+' of 12 boats'"}[count]
    return (f"<title>Slow</title><h1>Slow list</h1><ul id=u></ul><p id=g></p><p id=f><button id=n>Next page</button></p><script>const N=document.querySelector('#n'),U=document.querySelector('#u'),G=document.querySelector('#g'),F=document.querySelector('#f');"
            f"const rows=p=>{row},num=p=>{num};let n=1,busy=0;U.innerHTML=rows(1);G.textContent=num(1);"
            f"N.onclick=async()=>{{if(busy)return;busy=1;{before}if(n>={stuck})return;{get};n++;U.innerHTML=rows(n);G.textContent=num(n);{after}N.disabled=n>=3;busy=0}}</script>")


def slowlist(d, uneven):
    with Lite(f"am-slow{d}{uneven}".replace(".", "").lower()) as l:
        l("look", A + "/count")
        for kind in ("on", "grey", "number", "gone", "loading"):
            for count in ("plain",) if kind != "number" else ("plain", "of"):
                PAGES["/slowlist"] = slow_page(kind, d, uneven, count)
                o = l("steps", f"open {A}/slowlist", "read", 'repeat 14: click "Next page"; read'); got = sorted(set(re.findall(r"Slow row (\d)-\d", o)))
                check(f"slowlist: {d} s page timer, {'uneven' if uneven else 'equal'} rows, {BEFORE[kind][0]} ({count}): every page ({l.ms:.0f} ms)", l.code == 0 and got == ["1", "2", "3"] and "no more pages after 2 presses" in o, f"exit {l.code} pages {got} " + o)


def slow15(): slowlist(1.5, False)
def slow15u(): slowlist(1.5, True)
def slow30(): slowlist(3, False)
def slow30u(): slowlist(3, True)


def notend():
    # Build 9, 1: an end that is not certain is said, and is an error; one the page confirms is quick.
    three = lambda o: all(f"Row of page {k}" in o for k in (1, 2, 3))
    PAGES["/p-same"] = "<title>Pager</title><div id=o><p>Row of page 1</p></div><button onclick=\"if(k<3){k++;o.innerHTML='<p>Row of page '+k+'</p>'}\">Next page</button><script>k=1</script>"
    with Lite("am-notend") as l:
        l("look", A + "/count")
        o = l("steps", f"open {A}/p-same", 'repeat 9: read; click "Next page"'); check(f"notend: a button that stays on and does nothing: not certain ({l.ms:.0f} ms)", l.code == 1 and o.startswith("error:") and "stopped: may not be the end" in o and three(o), o)
        for kind, count in (("on", "of"), ("grey", "of"), ("grey", "range"), ("gone", "plain")):
            PAGES["/stuck"] = slow_page(kind, .1, False, count, stuck=2)  # page 3 never comes
            o = l("steps", f"open {A}/stuck", 'repeat 9: read; click "Next page"'); check(f"notend: {BEFORE[kind][0]}, page 3 never comes ({count}, {l.ms:.0f} ms)", l.code == 1 and "stopped: may not be the end" in o and "Slow row 2-1" in o and l.ms < 8000 and (count == "plain" or {"of": "Page 2 of 3", "range": "5 to 8 of 12"}[count] in o), o)
        o = l("steps", f"open {A}/stuck", 'until text "Page 9": click "Next page"'); check("notend: in an until loop too", l.code == 1 and "may not be the end" in o, o)
        PAGES["/fine"] = slow_page("grey", 0, True, "of")
        o = l("steps", f"open {A}/fine", 'repeat 9: read; click "Next page"'); check(f"notend: the last page by its own count is the end, at once ({l.ms:.0f} ms)", l.code == 0 and l.ms < 1000 and "no more pages after 2 presses" in o and "Slow row 3-1" in o, o)
        PAGES["/listed"] = "<title>Listed</title><div id=o><p>Row of page 1</p></div><nav><ul id=l></ul></nav><button id=n onclick=\"go()\">Next page</button><script>k=0;draw=()=>{l.innerHTML=[1,2,3].map(i=>'<li><a href=\"#'+i+'\"'+(i==k?' aria-current=page':'')+'>'+i+'</a></li>').join('')};go=()=>{if(k<3){k++;o.innerHTML='<p>Row of page '+k+'</p>';draw()}};go()</script>"
        o = l("steps", f"open {A}/listed", 'repeat 9: read; click "Next page"'); check(f"notend: a numbered page list says where the end is ({l.ms:.0f} ms)", l.code == 0 and l.ms < 2000 and three(o) and "page 3 of the 3 listed" in o, o)
        PAGES["/more"] = "<title>More</title><ul id=o><li>Item 1</ul><button id=n onclick=\"k++;o.insertAdjacentHTML('beforeend','<li>Item '+k);if(k>3)this.remove()\">Load more</button><script>k=1</script>"
        o = l("steps", f"open {A}/more", 'repeat 9: click "Load more"', "read"); check(f"notend: Load more, till it goes ({l.ms:.0f} ms)", l.code == 0 and "Item 4" in o and "after 3 presses" in o and l.ms < 3000, o)
        PAGES["/slowlist"] = slow_page("grey", 1.5, False, "plain", "fetch")
        o = l("steps", f"open {A}/slowlist", "read", 'repeat 14: click "Next page"; read'); check(f"notend: rows from the server, 1.5 s ({l.ms:.0f} ms)", l.code == 0 and all(f"Slow row {k}-1" in o for k in (1, 2, 3)), o)

        PAGES["/slowlist"] = slow_page("on", .6, False, "of")
        o = l("steps", f"open {A}/slowlist", 'repeat 1: click "Next page"; read'); check("notend: as many rounds as asked is a success, and says more is left", l.code == 0 and "more pages are left" in o and "Page 2 of 3" in o, o)
        l.env["LITE_LOOP_SECS"] = "1"; o = l("steps", f"open {A}/slowlist", 'repeat 9: read; click "Next page"'); check("notend: the time cap is not the end", l.code == 1 and "may not be the end" in o and "time cap" in o, o)


def elsewhere():
    # Build 9, 3: a second try with --confirm, from another page, fails at once and says where it is.
    PAGES["/del"] = "<title>Tasks</title><button onclick=\"o.textContent='deleted'\">Delete Paint hull</button><p id=o>kept</p>"
    PAGES["/del-late"] = "<title>Tasks</title><p id=o>kept</p><script>setTimeout(()=>{o.insertAdjacentHTML('afterend','<button onclick=\"o.textContent=\\'deleted\\'\">Delete Paint hull</button>')},1200)</script>"
    with Lite("am-elsewhere") as l:
        for cmd in ("steps", "look"):
            l("look", A + "/count"); o = l(cmd, 'click "Delete Paint hull" --confirm'); check(f"elsewhere: {cmd}: refused at once, with the page it is on ({l.ms:.0f} ms)", l.code == 1 and l.ms < 1000 and "not on this page" in o and A + "/count" in o, o)
            l("look", A + "/del"); o = l(cmd, 'click "Delete Paint hull" --confirm', "read"); check(f"elsewhere: {cmd}: on the right page it is pressed", l.code == 0 and "deleted" in o, o)
            o = l(cmd, *(["open " + A + "/del-late"] if cmd == "steps" else [A + "/del-late"]), 'click "Delete Paint hull" --confirm', "read"); check(f"elsewhere: {cmd}: just opened, one that comes late is still waited for", l.code == 0 and "deleted" in o, o)


def early():
    # Build 9, 4: a step that names its control acts as soon as that can be used, and not before.
    busy = "<script>setTimeout(()=>{},650)</script>"  # one timer of the page's own
    PAGES["/e-btn"] = "<title>Early</title><button onclick=\"o.textContent='pressed'\">Go on</button><p id=o>not yet</p>" + busy
    PAGES["/e-late"] = "<title>Early</title><p id=o>not yet</p><script>setTimeout(()=>{o.insertAdjacentHTML('beforebegin','<button onclick=\"o.textContent=\\'pressed\\'\">Go on</button>')},900)</script>"
    PAGES["/e-link"] = "<title>Early</title><a id=a href=/count>Go on</a><p id=o>not yet</p><script>setTimeout(()=>{a.onclick=()=>{o.textContent='pressed';return false}},500)</script>"
    PAGES["/e-form"] = "<title>Early</title><form action=/e-res><input name=q aria-label=Words></form>"
    PAGES["/e-res"] = "<title>Results</title><h1>Search</h1><ul id=u></ul><script>setTimeout(()=>{u.innerHTML='<li><a href=/count>Answer</a>'},300);setTimeout(()=>{},1400)</script>"
    with Lite("am-early") as l:
        l("look", A + "/count")
        for p, most in (("btn", 600), ("late", 2500), ("link", 2000)):
            for cmd in ("steps", "look"):
                o = l(cmd, ("open " if cmd == "steps" else "") + f"{A}/e-{p}", 'click "Go on"', "read"); check(f"early: {cmd}: {p} ({l.ms:.0f} ms)", l.code == 0 and "pressed" in o and l.ms < most, o)
        o = l("steps", f"open {A}/e-form", "fill css:input[name=q] boats", "press Enter", 'wait "Answer"', "click Answer", "read"); check(f"early: a search, its answer waited for and pressed ({l.ms:.0f} ms)", l.code == 0 and "Count" in o and l.ms < 1300, o)


MODS = {"issues": "m.innerHTML='<h1>Issues</h1><p>Leaking tap in the boathouse</p>'", "found": "m.innerHTML='<h1>Results</h1><p>serde, a serialization framework</p>'",
        "box": "setTimeout(()=>document.body.insertAdjacentHTML('beforeend','<div role=dialog><input class=box aria-label=\"Search docs\"> Type to search the docs</div>'),500)"}


def ready():
    # Build 10, 1 and 2: never the old page's text under a new address, nor a loading notice as the page. The page's
    # next part comes with a script (import), as on GitHub, crates.io and react.dev, 1.2 s after it is asked for.
    old = "".join(f"<p>Old words of the code page, line {i}</p>" for i in range(8))
    spa = lambda js: f"<title>Repo</title><nav><a href=/r-issues onclick=\"{js};return false\">Issues</a> <b id=nv>Code</b></nav><main id=m>{old}</main>"
    PAGES["/r-spa"] = spa("history.pushState(0,'','/r-issues');document.title='Issues';nv.textContent='Issues tab';import('/mod-issues')")
    PAGES["/r-late"] = spa("setTimeout(()=>{history.pushState(0,'','/r-issues');setTimeout(()=>{m.innerHTML='<p>Leaking tap in the boathouse</p>'},1800)},20)")
    PAGES["/r-never"] = spa("history.pushState(0,'','/r-issues')")
    PAGES["/r-anchor"] = spa("location.hash='part2'")
    PAGES["/r-less"] = "<title>Boats</title><button onclick=\"history.pushState(0,'','?type=kayak');document.querySelectorAll('.s').forEach(e=>e.remove())\">Kayaks</button><ul>" + "".join(f"<li class={'s' if i % 2 else 'k'}>{'Sloop' if i % 2 else 'Kayak'} number {i} at the long pontoon</li>" for i in range(8)) + "</ul>"
    PAGES["/r-load"] = "<title>Search</title><header><a href=/count>Home</a></header><main id=m>Loading search results...</main><script>import('/mod-found')</script>"
    PAGES["/r-bare"] = "<title>Search</title><header><a href=/count>Home</a></header><main id=m><h1>Try it</h1></main><script>import('/mod-found')</script>"
    PAGES["/r-stuck"] = "<title>Search</title><header><a href=/count>Home</a></header><main id=m>Loading search results...</main><p></p><script>/* never */</script>"
    PAGES["/r-box"] = f"<title>Docs</title><button onclick=\"import('/mod-box')\">Search</button><main>{old}</main>"
    PAGES["/r-short"] = "<title>Short</title><p id=o>Tide: low</p><button onclick=\"o.textContent='Tide: high'\">Turn</button><script>1</script>"
    with Lite("am-ready") as l:
        l("look", A + "/count")
        for p in ("spa", "late"):
            for cmd, a in (("look", ["click Issues"]), ("steps", ["click Issues", "read"]), ("steps", ["click Issues", 'find "Leaking tap"'])):
                o = l(cmd, ("open " if cmd == "steps" else "") + f"{A}/r-{p}", *a); check(f"ready: {p}: {cmd} {a[-1]}: the new page's text, none of the old ({l.ms:.0f} ms)", l.code == 0 and "Leaking tap" in o and "Old words" not in o and "stale" not in o and l.ms < 3500, o)
        l("look", A + "/r-spa"); o = l("click", "Issues"); check(f"ready: a click alone: its reply has the new text ({l.ms:.0f} ms)", l.code == 0 and "Leaking tap" in o and "stale" not in o and l.ms < 3000, o)
        for cmd, a in (("look", ["click Issues"]), ("steps", ["click Issues", "read"]), ("steps", ["click Issues", "read --all"]), ("steps", ["click Issues", "query p"])):
            o = l(cmd, ("open " if cmd == "steps" else "") + f"{A}/r-never", *a); check(f"ready: the text never comes: {cmd} {a[-1]}: stale on the first line, the text beneath ({l.ms:.0f} ms)", l.code == 0 and o.startswith(STALE) and "Old words" in o and 2800 < l.ms < 5000, o)
        l("look", A + "/r-never"); o = l("click", "Issues"); check(f"ready: a click alone: stale is its first line ({l.ms:.0f} ms)", l.code == 0 and o.startswith(STALE) and l.ms < 4000, o)
        for a in (["read"], ["look", "--for", "Old words"], ["--json", "read"]):
            o = l(*a); check(f"ready: {' '.join(a)} straight after: the text at once ({l.ms:.0f} ms)", l.code == 0 and "Old words" in o and "error" not in o and l.ms < 1000, o)
        check("ready: it is not called the old page's text", "before" not in l("read").split("--- page")[0], o)
        o = l("look", A + "/r-anchor", "click Issues"); check(f"ready: a #part of the page is no new page ({l.ms:.0f} ms)", l.code == 0 and "Old words" in o and "stale" not in o and l.ms < 1500, o)
        o = l("look", A + "/r-less", "click Kayaks"); check(f"ready: a filter that only takes rows away is an answer ({l.ms:.0f} ms)", l.code == 0 and "Kayak number 2" in o and "Sloop" not in o and l.ms < 1500, o)
        for p in ("load", "bare"):
            for a in (["look", f"{A}/r-{p}"], ["steps", f"open {A}/r-{p}", "read"]):
                o = l(*a); check(f"ready: {p}: {a[0]}: the results, not the notice ({l.ms:.0f} ms)", l.code == 0 and "serialization" in o and "Loading" not in o and "not ready" not in o and l.ms < 3000, o)
        o = l("look", A + "/r-stuck"); check(f"ready: a notice that stays: said first ({l.ms:.0f} ms)", o.startswith("not ready: the page shows only a loading notice") and "wait TEXT" in o.splitlines()[0] and 2500 < l.ms < 4500, o)
        o = l("read"); check(f"ready: ...and not waited for again ({l.ms:.0f} ms)", o.startswith("not ready:") and l.ms < 1000, o)
        o = l("steps", f"open {A}/r-box", "click Search", "read"); check(f"ready: a box whose script is still coming: steps ({l.ms:.0f} ms)", l.code == 0 and "Type to search" in o, o)
        l("look", A + "/r-box"); o = l("click", "Search"); check(f"ready: ...and a click alone ({l.ms:.0f} ms)", l.code == 0 and "Type to search" in o and "no visible change" not in o, o)
        PAGES["/r-pics"] = "<title>Pics</title>" + "".join(f"<img src='/p.png?{i}{'x' * 180}' alt='Boat {i} {'of many colours ' * 8}' width=60 height=40>" for i in range(12)) + "".join(f"<p>Line {i} of the harbour book</p>" for i in range(200))
        o = l("look", A + "/r-pics", "--limit", "8000"); check("ready: a full part and many pictures: text, not raw data cut short", l.code == 0 and "Line 199 of" in o and "cut:" not in o and '{"' not in o, o)
        o = l("look", A + "/r-short"); check(f"ready: a short page that is whole is not waited for ({l.ms:.0f} ms)", l.code == 0 and "Tide: low" in o and "not ready" not in o and l.ms < 900, o)
        o = l("click", "Turn"); check(f"ready: ...nor after a click on it ({l.ms:.0f} ms)", l.code == 0 and "Tide: high" in o and "not ready" not in o and l.ms < 700, o)


STALE = "stale: the address changed but the text did not; if you expect new text: wait TEXT\n"


def stale11():
    # Build 11: a sort, a filter or a tab under a new address is no old page; a page that changed while it was
    # read is read again; a title that comes after its text is not given.
    rows = "R=[...Array(12)].map((_,i)=>['Boat '+String.fromCharCode(65+i),20+(i*7)%31]);draw=r=>{u.innerHTML=r.map(x=>'<li>'+x[0]+' costs '+x[1]+' a day</li>').join('')};draw(R);by=()=>[...R].sort((a,b)=>a[1]-b[1])"
    page = lambda js: f"<title>Boat yard</title><header><a href=/count>Home</a> <span id=lang>English</span></header><main><h1>Boats</h1><button id=b>Go on</button><ul id=u></ul></main><script>{rows};b.onclick=()=>{{{js}}}</script>"
    push = lambda u: f"history.pushState(0,'','{u}');"
    # (the first two rows by price are A (20) and J (21))
    sort = {"s-path": push("/yard?sort=price") + "draw(by())", "s-query": push("?sort=price") + "draw(by())", "s-fetch": push("?sort=price") + "fetch('/slow').then(()=>draw(by()))"}
    same = {"s-same": push("?sort=name") + "draw(R)", "s-filter": push("?max=60") + "draw(R.filter(x=>x[1]<60))", "s-view": push("?view=grid") + "u.style.display='grid'", "s-tab": "location.hash='#/prices'", "s-lang": push("?hl=cy") + "lang.textContent='Cymraeg'"}
    for k, js in {**sort, **same}.items(): PAGES["/" + k] = page(js)
    long = "\n".join(f"<p>WORD line {i} of the harbour book, in full</p>" for i in range(120))
    PAGES["/s-mixed"] = f"<title>Mixed</title><main id=m></main><template id=t>{long}</template><script>k=0;x=t.innerHTML;setInterval(()=>{{k++;m.innerHTML='<p>'+'x'.repeat(k%9+1)+'</p>'+x.replaceAll('WORD','Copy '+k)}},30)</script>"
    PAGES["/s-title"] = f"<title>Code page</title><main id=m><p>Old words</p></main><button onclick=\"history.pushState(0,'','/s-new');m.innerHTML='<p>Leaking tap in the boathouse</p>';setTimeout(()=>{{document.title='Issues page'}},2000)\">Issues</button>"
    PAGES["/r-never2"] = "<title>Repo</title><button onclick=\"history.pushState(0,'','/r-issues')\">Issues</button><main><p>Old words of the code page</p><button onclick=\"this.after(' pressed')\">Other</button></main>"
    with Lite("am-stale11") as l:
        l("look", A + "/count")
        for k in sort:
            l("look", f"{A}/{k}"); o = l("click", "Go on"); ms = l.ms; r = l("read")
            check(f"stale11: {k}: a new order is new text (click {ms:.0f}, read {l.ms:.0f} ms)", "stale" not in o + r and l.code == 0 and re.search(r"Boat A costs[^\n]*\n+Boat J costs", r) and ms < (3000 if k == "s-fetch" else 1000) and l.ms < 1000, o + r)
        for k in same:
            l("look", f"{A}/{k}"); o = l("click", "Go on"); ms = l.ms; r = l("read")
            # (build 12: said in one line; and '#/prices' is a page of its own, so it is waited for)
            if k == "s-tab": check(f"stale11: {k}: '#/...' is another page: waited for, then stale (click {ms:.0f}, read {l.ms:.0f} ms)", o.startswith(STALE) and r.startswith(STALE) and l.code == 0 and "Boat A" in r and 2800 < ms < 4500 and l.ms < 1000, o + r)
            else: check(f"stale11: {k}: only the query is new, nothing on its way: no wait, and said (click {ms:.0f}, read {l.ms:.0f} ms)", o.startswith(NOTE) and r.startswith(NOTE) and l.code == 0 and "Boat A" in r and ms < 1000 and l.ms < 1000, o + r)
        l("look", A + "/r-never2"); l("click", "Issues"); o = l("click", "Other"); check(f"stale11: a wait that ran out does not hang over the next press ({l.ms:.0f} ms)", l.code == 0 and "stale" not in o and "pressed" in o and l.ms < 1000, o)
        o = l("look", A + "/s-mixed"); n = len(set(re.findall(r"Copy (\d+) line", o)))
        check(f"stale11: a page that changed between two parts is one page, or said ({n} copies, {l.ms:.0f} ms)", l.code == 0 and "line 90" in o and (n == 1 or "kept changing while it was read" in o.split("--- page")[0]), o)
        o = l("look", A + "/s-title", "click Issues"); check(f"stale11: the old title is left out, and said ({l.ms:.0f} ms)", l.code == 0 and "Leaking tap" in o and "Code page" not in o and "title_left_out:" in o and l.ms < 1500, o)
        l("wait", "Nothing such", "--timeout", "2"); o = l("look", "--for", "tap"); check("stale11: ...and the new one is given when it comes", "title: Issues page" in o and "title_left_out" not in o, o)


NOTE = "note: address changed, text did not; wait TEXT if you expected new text\n"
TIDE = "Tide tables for the coming spring"


def quiet12():
    # Build 12: never the old text in silence when only the ? or # part changed.
    old = "".join(f"<p>Winter boat number {i}</p>" for i in range(8))
    page = lambda to, get, pre="": f"<title>Harbour</title><main id=m><h1>Notes</h1><button id=b>Tides</button>{old}</main><script>{pre};const put=x=>{{m.innerHTML='<h1>Tides</h1><p>'+x+'</p>'}};b.onclick=()=>{{history.pushState(0,'','{to}');{get}}}</script>"
    late = lambda ms: f"setTimeout(()=>put('{TIDE}'),{ms})"
    ws, sse = "W=new WebSocket('ws://'+location.host+'/ws');W.onmessage=e=>put(e.data)", "0"
    came, warned, noted = {}, {}, {}
    for u, to in (("?", "?view=tides"), ("#/", "#/tides")):
        came[f"{u} timer 3 s (2.6)"] = page(to, late(2600))
        came[f"{u} WebSocket 1 s"] = page(to, "W.send(1)", ws)
        came[f"{u} EventSource 1 s"] = page(to, "E=new EventSource('/sse');E.onmessage=e=>put(e.data)")
        warned[f"{u} timer 3 s"] = page(to, late(3400))
        warned[f"{u} timer 5 s"] = page(to, late(5000))
    came["? a timer the page set before the press"] = page("?view=tides", "go=1", f"go=0;setTimeout(()=>go&&put('{TIDE}'),2500)")
    warned["#/ never"] = page("#/tides", ""); warned["#!/ never"] = page("#!/tides", "")
    noted["? timer 7 s"] = page("?view=tides", late(7000)); noted["? never"] = page("?view=tides", ""); noted["# never"] = page("#tides", "")
    noted["? a timer that was stopped, a socket that was closed"] = page("?view=tides", "", "clearTimeout(setTimeout(()=>{},4900));clearInterval(setTimeout(()=>{},4900));W=new WebSocket('ws://'+location.host+'/ws');W.close()")
    with Lite("am-quiet12") as l:
        l("look", A + "/count")
        for want, group in (("came", came), ("stale", warned), ("note", noted)):
            for k, html in group.items():
                PAGES["/q12"] = html
                o = l("look", A + "/q12", "click Tides"); t = l.ms
                good = (TIDE in o and "Winter" not in o and "stale:" not in o and NOTE not in o) if want == "came" else "Winter boat" in o and TIDE not in o and o.startswith(STALE if want == "stale" else NOTE)
                check(f"quiet12: {k}: look: {want} ({t:.0f} ms)", l.code == 0 and good and (t < 1300 if want == "note" else t < 4800), o)
                l("open", A + "/q12"); l("click", "Tides"); o = l("read")
                good = TIDE in o if want == "came" else "Winter boat" in o and o.startswith(STALE if want == "stale" else NOTE)
                check(f"quiet12: {k}: click, then read: {want} (read {l.ms:.0f} ms)", l.code == 0 and good and l.ms < 1000, o)
        o = l("--json", "read"); check("quiet12: --json says it too", json.loads(o).get("same_text", "").startswith("address changed"), o)
        l("click", "Tides"); o = l("read"); check("quiet12: a press that leaves the address alone clears the line", NOTE not in o and l.code == 0, o)
        # A page that changes once between two parts is read again; one that never stops is said.
        long = "".join(f"<p>WORD line {i} of the harbour book, in full, for the long winter evenings</p>" for i in range(160))
        for how, js in (("never stops", "setInterval(turn,1)"), ("still", "turn()")):
            PAGES["/q12mix"] = f"<title>Mixed</title><article id=m></article><template id=t>{long}</template><script>k=0;x=t.innerHTML;turn=()=>{{k++;m.innerHTML='<p>'+'x'.repeat(k%9+1)+' and some words</p>'+x.replaceAll('WORD','Copy '+k)}};{js}</script>"
            for flags in (["--all"], ["--article", "--all"]):
                l("look", A + "/q12mix", "--limit", "500"); o = l("read", *flags); n = len(set(re.findall(r"Copy (\d+) line", o))); said = "kept changing while it was read" in o.split("--- page")[0]
                check(f"quiet12: read {' '.join(flags)}: {how}: one page, or said ({n} copies, {l.ms:.0f} ms)", l.code == 0 and "line 159" in o and "mark:" not in o and (not said and n == 1 if how == "still" else n == 1 or said), o[:600])


def small10():
    # Build 10, 3 to 6: page 1 kept, fill css: waits, pictures as rows, a stray backslash.
    with Lite("am-small10") as l:
        l("look", A + "/count")
        PAGES["/stuck"] = slow_page("on", .1, False, "plain", stuck=1)
        o = l("steps", f"open {A}/stuck", 'repeat 9: read; click "Next page"'); check("small10: the first press brings nothing: page 1 is in the reply", l.code == 1 and "may not be the end" in o and "Slow row 1-1" in o, o)
        PAGES["/f-late"] = "<title>Late field</title><p>Words</p><script>setTimeout(()=>{document.body.insertAdjacentHTML('beforeend','<input class=box aria-label=Box oninput=\"this.after(this.value)\">')},2500)</script>"
        o = l("steps", f"open {A}/f-late", "fill css:.box rope", "read"); check(f"small10: fill css: waits for its field ({l.ms:.0f} ms)", l.code == 0 and "rope" in o and l.ms < 4500, o)
        o = l("steps", f"open {A}/count", "fill css:.nobox rope"); check(f"small10: ...5 s at most ({l.ms:.0f} ms)", l.code == 1 and "no shown element matches" in o and 4500 < l.ms < 7000, o)
        o = l("steps", f"open {A}/count", "fill css:[[ rope"); check(f"small10: ...and not for what is no selector ({l.ms:.0f} ms)", l.code == 1 and l.ms < 1500, o)
        for how, alt, d in (("list", 1, 1.5), ("list", 0, 1.5), ("grid", 0, .3)):
            w = ("<li>", "</li>") if how == "list" else ("", "")
            PAGES["/pics10"] = (f"<title>Pics</title><h1>Gallery</h1><div id=u></div><p id=g></p><button id=n>Next page</button><script>let k=0;const u=document.querySelector('#u'),g=document.querySelector('#g'),n=document.querySelector('#n');"
                                f"const go=()=>{{k++;u.innerHTML=[1,2,3].map(i=>'{w[0]}<img width=60 height=40 src=/p.png?'+k+'-'+i+'{' alt=\"Slow row \'+k+\'-\'+i+\'\"' if alt else ''}>{w[1]}').join('');g.textContent='Page '+k;n.disabled=k>2}};go();n.onclick=()=>setTimeout(go,{d * 1000:.0f})</script>").replace("\\'", "'")
            o = l("steps", f"open {A}/pics10", 'repeat 9: click "Next page"; query img --attrs'); check(f"small10: rows of pictures ({how}, {'described' if alt else 'bare'}, {d} s): every page ({l.ms:.0f} ms)", l.code == 0 and "no more pages after 2 presses" in o and "2-1" in o and "3-1" in o, o)
        for a in (["data", "article.p", "title=h3\\ a@title"], ["steps", "data article.p title=h3\\ a@title price=b"], ["steps", "data 'article.p' 'title=h3\\ a@title'"]):
            l("look", A + "/shop"); o = l(*a); check(f"small10: a stray backslash: {a[-1]}", l.code == 0 and "Rope of many colours number 2" in o and "read_as: h3 a " in o, o)


ALL = ["ready", "stale11", "quiet12", "small10", "slow15", "slow15u", "slow30", "slow30u", "notend", "elsewhere", "early", "ends", "fails", "formlist", "spellings", "stops", "moment", "inside", "sendsto", "words", "apply2", "agentonly", "crawl", "fetch", "quotes", "signed", "blocked", "confirm", "typed", "first", "names", "reveal", "hints", "short", "lean", "ads"]
if __name__ == "__main__":
    for ip in ("127.0.0.1", "127.0.0.2", "127.0.0.3"):
        s = http.server.ThreadingHTTPServer((ip, PORT), H); s.daemon_threads = True
        threading.Thread(target=s.serve_forever, daemon=True).start()
    for n in sys.argv[1:] or ALL: globals()[n]()
    print(f"{sum(rows)} of {len(rows)} passed"); sys.exit(0 if all(rows) else 1)
