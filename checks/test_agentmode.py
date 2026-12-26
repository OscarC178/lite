#!/usr/bin/env python3
"""Checks for agent mode (26 December 2026), in the real browser, on local pages only.

  test_agentmode.py [first] [names] ...     (none named: all)

LITECTL=/path/to/litectl picks the build. Needs a screen (WAYLAND_DISPLAY). Each part
starts its own lite with a throwaway profile under tmp/ and quits it."""
import http.server, json, os, re, shlex, struct, sys, tempfile, threading, time, zlib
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
    # Harmless-sounding names on controls that send, and controls that plainly only open or move.
    "/names": "<title>Names</title><h1>Feed</h1>" + "".join(map(sender, ("Show my support", "View and pay", "Next", "More", "Like and share", "Close")))
              + sender("", "id=nameless style='width:20px;height:20px'") + sender("Expand", "aria-expanded=false")
              + "<button id=late>Load more</button><script>late.addEventListener('click',()=>fetch('/did?late'))</script>"
              "<form action=/did method=post><input type=hidden name=a value=1><button>See more</button> <button type=button aria-expanded=false>Read more</button></form>"
              "<form action=/did><input type=hidden name=a value=1><button>View</button></form>"
              "<a href=/did?viewlink data-method=post>View offer</a> <div role=button tabindex=0 onclick=\"fetch('/did?div')\">Previous</div>"
              "<p><button onclick=\"m.hidden=false\">Show more</button><span id=m hidden>First rest</span>"
              "<p><button aria-expanded=false aria-controls=m2 id=b2>Read the rest</button><span id=m2 hidden>Second rest</span><script>b2.addEventListener('click',()=>{m2.hidden=false})</script>"
              "<details><summary>Details</summary>Third rest</details>"
              "<div role=tablist><button role=tab id=t2>Second tab</button></div><p id=p2 hidden>Fourth rest</p><script>t2.addEventListener('click',()=>{p2.hidden=false})</script>"
              "<p><a href='#foot'>To the foot</a> <a href=/count?headline>Law, and order in Leith</a> " + sender("Like") + "<p id=foot>Foot</p><nav class=pagination><a href='/names?page=2'>2</a> <a href='/names?page=2' rel=next>Next page</a></nav>",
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
    def do_POST(self): SEEN.append((self.headers.get("Host", ""), self.path)); self.send_response(200); self.send_header("Content-Length", "2"); self.end_headers(); self.wfile.write(b"ok")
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
    for sw, want in (("", False), ("off", True)):
        with Lite("am-ads" + sw, LITE_BLOCK_TEST_HOSTS="127.0.0.2", **({"LITE_TRACKERS": sw} if sw else {})) as l:
            l("look", A + "/count")
            for who in ("agent", "person"):
                if who == "person": l.env.pop("LITE_SESSION", None)
                SEEN.clear(); o = l("look", A + "/ads"); check(f"ads: {who}, switch {sw or 'as it comes'}: advert script {'runs' if want else 'blocked'}", ("advert here" in o) == want and bool(asked("ad.js")) == want, o + str(SEEN))


def signed():
    # E: a stand-in site on the list (127.0.0.2); 127.0.0.1 is every other site.
    d = tempfile.mkdtemp(prefix="am-list-", dir=T.ROOT + "/tmp"); F = d + "/sites.json"; lv = lambda x: open(F, "w").write(json.dumps({"127.0.0.2": x})); lv("everyday")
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
        for a in (["click", "Connect"], ["click", "Leave quietly"], ["click", "Remove post"], ["click", "Alerts"], ["click", "Send"], ["press", "l"], ["press", "Enter", "name:Message"], ["open", B + "/logout"], ["fill", "Alerts", "on"]):
            if a[0] == "press" and len(a) == 3: l("click", "Message"); a = ["press", "Enter"]
            o = l(*a); time.sleep(.1); check(f"signed: {' '.join(a)[:40]} is refused without --confirm", l.code == 1 and "signed-in site, level everyday" in o and "--confirm" in o and not asked("/did") and not asked("/logout"), o + str(SEEN))
        o = l("fill", "Message", "Hello"); check("signed: typing a draft is free", l.code == 0, o)
        for x in ([], ["--confirm"]):
            o = l("fill", "Secret", "abc", *x); check(f"signed: a password is never typed {' '.join(x)}", l.code == 1 and "password" in o, o)
        l("look", S); o = l("click", "Like"); time.sleep(.2); check("signed: everyday likes freely", l.code == 0 and asked("/did?like"), o + str(SEEN))
        o = l("click", "Connect"); n = re.search(r"^next: litectl (.*?) # ", o, re.M); o = l(*shlex.split(n[1])) if n else o; time.sleep(.2); check("signed: the command a refusal gives does it", l.code == 0 and asked("/did?connect"), o + str(SEEN)); SEEN.clear()
        lv("read"); o = l("look", S); check("signed: the level is on the page's reply", "level read" in o and "Ada said hello" in o, o)
        for a in (["click", "Like"], ["click", "Connect", "--confirm"], ["click", "Ada's page"], ["fill", "Search", "rope"], ["click", "Remove post", "--confirm"]):
            o = l(*a); time.sleep(.1); check(f"signed: at read, {' '.join(a)} is refused", l.code == 1 and "level read" in o and "only a person" in o and not asked("/did"), o + str(SEEN))
        o = l("click", "Show more"); check("signed: at read, opening more text is free", l.code == 0 and "The rest of it" in o, o)
        lv("trusted"); l("look", S); o = l("click", "Connect"); time.sleep(.2); check("signed: trusted connects freely", l.code == 0 and asked("/did?connect"), o)
        for a in (["click", "Remove post"], ["click", "Star icon"], ["press", "l"], ["open", B + "/logout"]):
            if a[1] == "Star icon": a = ["click", "css:#nameless"]
            o = l(*a); time.sleep(.1); check(f"signed: trusted, {' '.join(a)} still asks", l.code == 1 and "level trusted" in o and "--confirm" in o and not asked("/did?gone") and not asked("/logout"), o)
        o = l("click", "Remove post", "--confirm"); time.sleep(.2); check("signed: and goes ahead with --confirm", l.code == 0 and asked("/did?gone"), o)
        SEEN.clear(); lv("everyday"); l("look", S)
        o = l("steps", "click Connect --confirm"); time.sleep(.2); check("signed: and so in steps", l.code == 0 and asked("/did?connect"), o + str(SEEN))
        o = l("steps", f"open {S}", "fill Search rope", "press Enter", "read"); check("signed: searching is free", "Found: q=rope" in o, o)
        o = l("look", S, "click \"Ada's page\""); check("signed: following a link is free", "Cookie: who=owner" in o, o)
        check("signed: the list is as the person left it", json.load(open(F)) == {"127.0.0.2": "everyday"})
        open(F, "w").write("{}"); o = l("look", B + "/who"); check("signed: taken off the list, the site is read signed out", "Cookie: none" in o, o)


def levels():
    # A control is judged by what it does, not by a harmless name. What was sent is the server's word.
    d = tempfile.mkdtemp(prefix="am-list-", dir=T.ROOT + "/tmp"); F = d + "/sites.json"; lv = lambda x: open(F, "w").write(json.dumps({"127.0.0.2": x}))
    N = B + "/names"
    with Lite("am-levels", LITE_SIGNED_PROFILE=d + "/store", LITE_SIGNED_SITES=F) as l:
        for level in ("read", "everyday"):
            lv(level)
            for n in ("Show my support", "View and pay", "Next", "More", "Like and share", "Close", "css:#nameless", "Expand", "Load more", "See more", "Read more", "View", "View offer", "Previous"):
                l("look", N); SEEN.clear(); o = l("click", n, *(["--confirm"] if level == "read" else [])); time.sleep(.15)
                check(f"levels: at {level}, {n} is refused and nothing is sent", l.code == 1 and f"level {level}" in o and ("--confirm" in o) == (level == "everyday") and not asked("/did"), o + str(SEEN))
            for n, w in (("Show more", "First rest"), ("Read the rest", "Second rest"), ("Details", "Third rest"), ("Second tab", "Fourth rest"), ("To the foot", "Foot"), ("2", "page=2"), ("Next page", "page=2")):
                l("look", N); SEEN.clear(); o = l("click", f"name:{n}"); o2 = l("read"); check(f"levels: at {level}, {n} plainly opens or moves: free", l.code == 0 and "signed-in site, level" not in o and (w in o2 or bool(asked(w))) and not asked("/did"), o + o2 + str(SEEN))
        SEEN.clear(); l("look", N); o = l("click", "Show my support", "--confirm"); time.sleep(.2); check("levels: everyday, and --confirm presses it", l.code == 0 and asked("/did?showmysupport"), o + str(SEEN))
        for n, w in (("Law, and order in Leith", "headline"), ("Like", "/did?like")):
            l("look", N); SEEN.clear(); o = l("click", n); time.sleep(.2); check(f"levels: everyday, {n} is still free", l.code == 0 and asked(w), o + str(SEEN))
        Q = B + "/filters"
        for a, w in ((["fill", "Filter by", "Friends"], "filter=Friends"), (["fill", "Sort by", "Newest"], "sort"), (["click", "Photos"], "tick")):
            l("look", Q); SEEN.clear(); o = l(*a); time.sleep(.2); check(f"levels: everyday, {' '.join(a)} outside a search form is free", l.code == 0 and asked("/did?" + w), o + str(SEEN))
        l("look", Q); SEEN.clear(); o = l("fill", "Who can see me", "Nobody"); time.sleep(.2); check("levels: everyday, a list that is a setting still asks", l.code == 1 and "--confirm" in o and not asked("/did"), o + str(SEEN))
        o = l("fill", "Who can see me", "Nobody", "--confirm"); time.sleep(.2); check("levels: and by name with --confirm it is set", l.code == 0 and asked("/did?setting"), o + str(SEEN))
        lv("read"); l("look", Q); SEEN.clear(); o = l("fill", "Filter by", "Friends"); time.sleep(.2); check("levels: at read, a filter is refused", l.code == 1 and "level read" in o and not asked("/did"), o + str(SEEN))
        # 2: --confirm is never typed, on a listed site or any other.
        lv("everyday")
        for host in (B, A):
            U = host + "/filters"; l("look", U); r = re.search(r'\[(\d+)\][^\n]*"Your post', l("snapshot")); ref = r[1] if r else "0"
            for a in (["fill", "Your post", "Hello", "--confirm"], ["fill", "Your post", "Hello --confirm"], ["fill", "--confirm", "Your post", "Hello"], ["fill", "css:input[name=t]", "Hello", "--confirm"], ["fill", ref, "Hello", "--confirm"], ["fill", ref, "Hello --confirm"],
                      ["steps", 'fill "Your post" Hello --confirm'], ["steps", 'fill "Your post" "Hello --confirm"'], ["steps", "fill css:input[name=t] Hello --confirm"], ["steps", f"fill {ref} Hello --confirm"], ["steps", f"try: fill {ref} Hello --confirm --wait typed"], ["look", 'fill "Your post" Hello --confirm']):
                l("fill", "css:input[name=t]", "x"); o = l(*a); o2 = l("read"); check(f"levels: {'listed' if host == B else 'other'} site, {' '.join(a)[:60]}: types Hello only", "typed: [Hello]" in o2, o + o2)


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
    with Lite("am-crawl2", LITE_SIGNED_SITES=l.dir + "/s.json") as l2:
        open(l.dir + "/s.json", "w").write('{"127.0.0.2": "trusted"}'); SEEN.clear()
        o = l2("crawl", B + "/c/"); check("crawl: a site on the signed-in list is never crawled", l2.code == 1 and "signed-in" in o and not SEEN, o + str(SEEN))


ALL = ["crawl", "fetch", "levels", "quotes", "signed", "first", "names", "reveal", "hints", "short", "lean", "ads"]
if __name__ == "__main__":
    for ip in ("127.0.0.1", "127.0.0.2"):
        s = http.server.ThreadingHTTPServer((ip, PORT), H); s.daemon_threads = True
        threading.Thread(target=s.serve_forever, daemon=True).start()
    for n in sys.argv[1:] or ALL: globals()[n]()
    print(f"{sum(rows)} of {len(rows)} passed"); sys.exit(0 if all(rows) else 1)
