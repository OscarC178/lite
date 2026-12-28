#!/usr/bin/env python3
"""Checks for a tab that runs away with memory (27 December 2026).

  test_runaway.py [person] [agent] [loop] [heal] [two] [calm] [picture] [png] [peak]     (none named: all)
  CAP=2048 test_runaway.py calm fast     the guard at the real cap (it does nothing under a
                                         small one); takes that much memory, so by name only

LITECTL=/path/to/litectl picks the build. Local stand-ins only, each in a lite capped at
900 MB (CAP=MB: another cap), one at a time. Needs a hidden sway screen of 1280x720 (WAYLAND_DISPLAY): the presses
are real mouse events (realinput.py). SHOTS=FOLDER keeps pictures (needs grim).
The runaway guard is on here, though off as lite comes; GUARD=off: without it.
ROUNDS=N: how often `two` and each page of `calm` are tried (2 and 5)."""
import functools, http.server, json, os, random, re, signal, socket, subprocess as sp, sys, threading, time, zlib
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from test_scorecard import check, rows
import test_popup as P
from test_popup import wait
from realinput import Input

PORT = 18911
A, B, C = (f"http://127.0.0.{n}:{PORT}" for n in (1, 2, 3))     # two sites, and between them the "tracker" (B)
SEEN = []     # (when, host, path)
CAP = int(os.environ.get("CAP", 900)); ROUNDS = int(os.environ.get("ROUNDS", 0))
MODE = (1099, 53)     # the Full / Light switch
# About 2 GB a second, with a breath between steps, as a page's own timers have.
RUN = "function run(){const k=[];(function g(){for(let i=0;i<4;i++)k.push(new Uint8Array(4e6).fill(7));setTimeout(g,8)})()}"
PAGES = {
    "/tag": f"<title>Tag</title><p id=o>no tag</p><script src={B}/tag.js></script><img src={B}/dot.png><iframe srcdoc='<script src={B}/in-frame.js></script>'></iframe>",
    # Takes memory without end, whatever is blocked; a line in the console first.
    "/run": f"<title>Run</title><p>Running</p><script>{RUN};setTimeout(()=>{{throw new Error('before the end')}},50);setTimeout(run,600)</script><script src={B}/tag.js></script>",
    # Does so only when the tag is refused.
    "/when": f"<title>When</title><p>The feed is here</p><script>{RUN}</script><script src={B}/tag.js onerror='setTimeout(run,600)'></script>",
    # 150 MB a second, by the clock: a hidden tab's timers are slower.
    "/slow": "<title>Slow</title><p>Slow</p><script>k=[];s=performance.now()+600;setInterval(()=>{while(k.length*15<(performance.now()-s)*.15)k.push(new Uint8Array(15e6).fill(7))},100)</script>",
    # Pages that take a lot and are fine: 500 (220) MB at once, then rest; 300 (130) MB freed and
    # taken again each second. In brackets: the same share of a 900 MB cap as of 2048 MB.
    "/once500": "<title>Once</title><p id=o>filling</p><script>k=[];setTimeout(()=>{for(let i=0;i<50;i++)k.push(new Uint8Array(1e7).fill(7));o.textContent='full and well'},500)</script>",
    "/churn300": "<title>Churn</title><p id=o>churning</p><script>n=0;a=null;setInterval(()=>{a=new Uint8Array(3e8).fill(n&255|1);if(++n>7)o.textContent='full and well'},1000)</script>",
    # 600 MB over 10 s, then rest.
    "/heavy": "<title>Heavy</title><p id=o>filling</p><script>k=[];t=setInterval(()=>{k.push(new Uint8Array(6e6).fill(7));if(k.length>99){clearInterval(t);o.textContent='full and well'}},100)</script>",
}

# A post in a feed with a large animated picture: as it is; arriving slowly; decoded by the page's own script.
WORDS = "<p>" + "Some words of a post, as people write them. " * 12 + "</p>"
for n, src, js in (("/post", "/quick.gif", ""), ("/post-slow", "/slow.gif", ""), ("/post-decode", "/decode.gif", "<script>setInterval(()=>document.images[0].decode(),300)</script>"), ("/post-async", "/async.gif", "")):
    PAGES[n] = f"<title>Post</title><body style='width:600px;margin:auto'>{WORDS}<img src={src} width=550{' decoding=async' if 'async' in n else ''}>{WORDS}{js}"


@functools.cache
def picture(side=1280, frames=300, patch=40):
    """An animated GIF: a still ground with a patch of noise that moves, 20 frames a second."""
    def lzw(px):     # 3-bit pixels
        out, acc, nb, size, d, w = bytearray(), 0, 0, 4, {(i,): i for i in range(8)}, ()
        def put(c):
            nonlocal acc, nb
            acc |= c << nb; nb += size
            while nb >= 8: out.append(acc & 255); acc >>= 8; nb -= 8
        put(8); nxt = 10; cur = None; d = {}
        for p in px:
            if cur is None: cur = p; continue
            k = (cur, p)
            if k in d: cur = d[k]; continue
            put(cur); d[k] = nxt; nxt += 1; cur = p
            if nxt - 1 == 1 << size and size < 12: size += 1
            if nxt == 4096: put(8); d = {}; nxt = 10; size = 4
        put(cur); nxt += 1
        if nxt - 1 == 1 << size and size < 12: size += 1
        put(9)
        if nb: out.append(acc & 255)
        return b"\3" + b"".join(bytes([len(out[i:i + 255])]) + out[i:i + 255] for i in range(0, len(out), 255)) + b"\0"
    u, rnd = (lambda n: n.to_bytes(2, "little")), random.Random(1)
    b = b"GIF89a" + u(side) * 2 + b"\xf2\0\0" + bytes(v for i in range(8) for v in (i * 36, 255 - i * 30, 90 + i * 20)) + b"!\xff\x0bNETSCAPE2.0\3\1\0\0\0"
    for f in range(frames):
        x, y, w = (0, 0, side) if not f else (f * 37 % (side - patch), f * 91 % (side - patch), patch)
        b += b"!\xf9\4\4" + u(5) + b"\0\0" + b"," + u(x) + u(y) + u(w) * 2 + b"\0" + lzw([3] * (w * w) if not f else [rnd.randrange(8) for _ in range(w * w)])
    return b + b";"


@functools.cache
def apng(frames, side=1280, patch=40):
    """The same as an animated PNG."""
    u, rnd = (lambda n: n.to_bytes(4, "big")), random.Random(1)
    def chunk(k, b): return u(len(b)) + k + b + u(zlib.crc32(k + b))
    b = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", u(side) * 2 + b"\x08\2\0\0\0") + chunk(b"acTL", u(frames) + u(0)); q = 0
    for f in range(frames):
        x, y, w = (0, 0, side) if not f else (f * 37 % (side - patch), f * 91 % (side - patch), patch)
        d = zlib.compress(b"".join(b"\0" + (b"\x40\x90\x60" * w if not f else rnd.randbytes(w * 3)) for _ in range(w)))
        b += chunk(b"fcTL", u(q) + u(w) * 2 + u(x) + u(y) + b"\0\1\0\x14\0\0"); q += 1
        b += chunk(b"IDAT", d) if not f else chunk(b"fdAT", u(q) + d); q += f > 0
    return b + chunk(b"IEND", b"")


for n in (300, 600, 64, 20):
    PAGES[f"/png{n}"] = f"<title>Post</title><body style='width:600px;margin:auto'>{WORDS}<a href=/tag><img src=/a{n}.png width=550></a>{WORDS}"
PAGES["/png-back"] = "<title>Post</title><style>div{height:500px;background:url(/a300.png)}</style><div></div>"
PAGES["/png-frame"] = f"<title>Post</title><iframe src={C}/png300 width=700 height=600></iframe>"
PAGES["/png-strict"] = PAGES["/png300"]     # with a policy that allows the site's own pictures only


PAGES["/once220"] = PAGES["/once500"].replace("i<50", "i<22"); PAGES["/churn130"] = PAGES["/churn300"].replace("3e8", "1.3e8")


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        SEEN.append((time.time(), self.headers["Host"].split(":")[0], self.path))
        if self.path.endswith(".gif"):
            b = picture(); self.send_response(200); self.send_header("Content-Type", "image/gif"); self.send_header("Cache-Control", "max-age=3600"); self.send_header("Content-Length", str(len(b))); self.end_headers()
            for i in range(0, len(b), 1 + len(b) // 60): self.wfile.write(b[i:i + 1 + len(b) // 60]); self.wfile.flush(); time.sleep(.05 if "slow" in self.path else 0)
            return
        if m := re.fullmatch(r"/a(\d+)\.png", self.path):
            b = apng(int(m[1])); self.send_response(200); self.send_header("Content-Type", "image/png"); self.send_header("Cache-Control", "max-age=3600"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b); return
        js = self.path.endswith(".js"); b = (("window.o&&(o.textContent='tag ran')" if js else "<!doctype html><meta charset=utf-8>" + PAGES.get(self.path, "")) if self.path != "/dot.png" else "").encode()
        self.send_response(200); self.send_header("Content-Type", "text/javascript" if js else "text/html; charset=utf-8")
        if self.path == "/png-strict": self.send_header("Content-Security-Policy", "img-src 'self'")
        self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)


def loads(path, host=None): return sum(p == path and host in (None, h) for _, h, p in SEEN)


class Lite(P.Lite):
    def __init__(self, name, **env): super().__init__(name, LITE_MEM_MAX_MB=str(CAP), LITE_BLOCK_TEST_HOSTS="127.0.0.2", **env)
    def agent(self, *a):
        self.env["LITE_SESSION"] = "bot"
        try: return self(*a)
        finally: del self.env["LITE_SESSION"]
    def crash(self):
        """The shown tab's crash page, an agent's tab too (`any`, as --any-session)."""
        s = socket.socket(socket.AF_UNIX); s.settimeout(10); s.connect(self.env["LITE_RUNTIME_DIR"] + "/ctl.sock")
        s.sendall((json.dumps({"cmd": "ui-crash", "args": [], "any": True}) + "\n").encode()); return json.loads(s.makefile().readline())
    def kills(self):
        cg = sp.run(["systemctl", "--user", "show", "-P", "ControlGroup", self.unit], capture_output=True, text=True).stdout.strip()
        return int(re.search(r"oom_kill (\d+)", open("/sys/fs/cgroup" + cg + "/memory.events").read())[1])
    def page_mb(self):
        """What the largest page process holds, in memory and swap."""
        cg = sp.run(["systemctl", "--user", "show", "-P", "ControlGroup", self.unit], capture_output=True, text=True).stdout.strip(); top = 0
        for d, _, _ in os.walk("/sys/fs/cgroup" + cg):
            for p in open(d + "/cgroup.procs").read().split():
                try:
                    st = open(f"/proc/{p}/status").read()
                    if "WebKitWebP" in st: top = max(top, sum(int(x) for x in re.findall(r"^Vm(?:RSS|Swap):\s+(\d+)", st, re.M)) >> 10)
                except OSError: pass
        return top
    def lines(self, word): return [x.strip() for x in open(self.log) if word in x]


def shot(name):
    if os.environ.get("SHOTS"): sp.run(["grim", f"{os.environ['SHOTS']}/{name}.png"])


def guard(): return {"LITE_RUNAWAY_GUARD": os.environ.get("GUARD", "on")}     # off as lite comes


def person():
    with Lite("person") as l:
        o = l("look", A + "/tag"); n = l("net"); check("person: as it comes, the tag loads", "tag ran" in o and "blocked tracker" not in n, o + n)
        m = l.crash(); check("person: the menu has Block trackers, not ticked", m["menu"][3:] == ["☐ Block trackers"], m)
        IN.click(*MODE); time.sleep(.4); shot("menu"); IN.key("end"); IN.key("enter"); time.sleep(.4); m = l.crash()
        check("person: chosen with mouse and keys: ticked, and the switch still says Full", m["menu"][3:] == ["☑ Block trackers"] and m["mode"] == 0, m)
        SEEN.clear(); o = l("look", A + "/tag"); n = l("net"); check("person: then the tag is blocked", "no tag" in o and not loads("/tag.js"), o + str(SEEN))
        check("person: net names each refused address, one inside a frame too", all(re.search(r"blocked tracker \w+ GET.*" + p, n) for p in ("/tag.js", "/dot.png", "/in-frame.js")), n)
        l("quit"); time.sleep(.5); l("look", C + "/heavy"); m = l.crash(); check("person: the tick is there after a restart", m["menu"][3:] == ["☑ Block trackers"], m)
        o = l.agent("look", A + "/tag"); l.ui("ui-mode", "trackers"); time.sleep(.3); SEEN.clear(); o = l("look", A + "/tag"); check("person: unticked, it loads again", "tag ran" in o and l.crash()["menu"][3] == "☐ Block trackers", o)


def agent():
    with Lite("agent") as l:
        l.agent("look", C + "/heavy"); SEEN.clear(); o = l.agent("look", A + "/tag"); n = l.agent("net")
        check("agent: blocked as it comes", "no tag" in o and not loads("/tag.js") and "blocked tracker" in n, o + n)


def loop():
    with Lite("loop", LITE_TRACKERS="on", **guard()) as l:
        l("look", C + "/tag"); SEEN.clear(); t = time.time(); l("open", A + "/run")
        up = wait(lambda: loads("/run") == 2, 12); check("loop: loaded again by itself once", up, (loads("/run"), l("tabs")))
        wait(lambda: l.crash().get("open"), 12) if up else time.sleep(5)
        m = l.crash(); check("loop: then the tab stays crashed, with a plain page", m.get("open") and "too much memory" in m["text"] and "twice" in m["text"] and re.search(r"reached \d{3,4} MB", m["text"]), m); shot("crashed")
        check("loop: and both buttons", [b["text"] for b in m.get("buttons", [])] == ["Reload", "Reload without tracker blocking"], m)
        b = l.bar()["text"]; check("loop: the address bar says which page it was", b.endswith("127.0.0.1:18911/run"), b)
        i = l.shown(); o = l("net"); f = o.split("\n")[0]
        check("loop: net answers on the crashed tab, with what was refused", l.code == 0 and f == "tab crashed; records up to the crash" and "blocked tracker script GET" in o and "127.0.0.2" in o, o)
        o = l("net", "--failed"); check("loop: and net --failed", l.code == 0 and "blocked tracker" in o, o)
        o = l("console"); check("loop: and console", l.code == 0 and o.startswith("tab crashed; records up to the crash") and "before the end" in o, o)
        o = l("scripts"); check("loop: and scripts", l.code == 0 and o.startswith("tab crashed; records up to the crash"), o)
        o = l("tabs"); check("loop: tabs says why in the tab's line", re.search(rf"^{i} crashed .*out of memory again, peak \d+ MB.*not loaded again by itself; litectl reload {i}$", o, re.M), o)
        print("     ended by:", "; ".join(x[6:] for x in l.lines("runaway guard:")) or "the kernel", flush=True)
        time.sleep(max(0, 60 - (time.time() - t))) if os.environ.get("MINUTE") != "off" else None
        check(f"loop: no third load ({time.time() - t:.0f} s after the first)", loads("/run") == 2, loads("/run"))
        if len(m.get("buttons", [])) < 2: return
        x, y = m["buttons"][1]["at"]; IN.click(x + 1, y + 26)     # 26: the title bar the screen draws
        up = wait(lambda: loads("/tag.js"), 5); check("loop: the second button loads it with the tag allowed", up and loads("/run") == 3, SEEN)
        wait(lambda: l.crash().get("open"), 12); time.sleep(.5); m = l.crash(); check("loop: which runs away too: crashed at once, no more loads, and only Reload left", m["open"] and loads("/run") == 3 and [b["text"] for b in m["buttons"]] == ["Reload"], (m, loads("/run")))


def heal():
    with Lite("heal", **guard()) as l:
        l.agent("look", C + "/tag"); SEEN.clear(); o = l.agent("look", A + "/when"); ok = wait(lambda: loads("/when") == 2, 10); r = l.agent("read")
        check("heal: an agent's page that runs away when the tag is refused is loaded again by itself", ok, (SEEN, o, r))
        check("heal: with blocking off: the tag loads, the page reads", loads("/tag.js") == 1 and "The feed is here" in r and l.code == 0, (SEEN, r))
        check("heal: the reply says so in one line", len([x for x in (o + r).split("\n") if "loaded it again, this time with tracker blocking off for this site" in x]) == 1, o + r)
        time.sleep(3); r = l.agent("read"); check("heal: and it stays up", "The feed is here" in r and loads("/when") == 2 and "crashed" not in r, r)
        n = json.load(open(l.dir + "/prof/site-notes.json")); check("heal: the site is noted", list(n.get("blocking_off", {})) == ["127.0.0.1"], n)
        l.agent("open", A + "/when"); time.sleep(2.5); r = l.agent("read"); check("heal: a second tab on that site starts with blocking off: one load", loads("/when") == 3 and loads("/tag.js") == 2 and "The feed is here" in r, (SEEN, r))
        SEEN.clear(); o = l.agent("look", C + "/tag"); check("heal: other sites stay blocked", "no tag" in o and not loads("/tag.js"), o)


def held(l, upto):
    """Hold this lite still (its page processes run on) until the kernel has ended `upto` of
    them, so that it hears of both ends at once, every time."""
    pid = int(sp.run(["systemctl", "--user", "show", "-P", "MainPID", l.unit], capture_output=True, text=True).stdout)
    time.sleep(2.5); k = l.kills(); os.kill(pid, signal.SIGSTOP)
    try: return wait(lambda: l.kills() >= k + upto, 20)
    finally: os.kill(pid, signal.SIGCONT)


def two():
    """Two slow runaways at the same moment, killed close together: each tab says why. The
    rounds called "held" make the two kills arrive together; the others leave it to chance."""
    ran = lambda l, new: all(l.all()[i]["state"] == "crashed" for i in new); HOSTS = ("127.0.0.1", "127.0.0.3")
    rounds = ["held"] + [str(r + 1) for r in range(ROUNDS or 2)]
    with Lite("two", **guard()) as l:
        l("look", C + "/tag")
        for r in rounds:
            SEEN.clear(); old = set(l.all()); ps = [sp.Popen([P.T.CTL, "open", u + "/slow"], env=l.env | {"LITE_SESSION": f"two{r}{k}"}, stdout=sp.DEVNULL, stderr=sp.DEVNULL) for k, u in enumerate((A, C))]; [p.wait() for p in ps]
            both = r != "held" or held(l, 2); new = sorted(set(l.all()) - old); wait(lambda: ran(l, new) and len(SEEN) > 3, 25); time.sleep(.5); t = l.all(); why = [t[i].get("why") for i in new]; n = [loads("/slow", h) for h in HOSTS]
            check(f"two: agents' tabs, round {r}: both say out of memory, each loaded again once", both and len(new) == 2 and all(w and "out of memory again" in w for w in why) and n == [2, 2], (both, why, n))
            m = []
            for i in new: l("tab", str(i), "--any-session"); time.sleep(.4); m.append(l.crash()); l("close", str(i), "--any-session")
            check(f"two: agents' tabs, round {r}: both show the plain page", all("too much memory" in x.get("text", "") for x in m), m)
    # A person's: every tab kept awake, or the one behind is put to sleep before it runs out.
    # The one in front is loaded again once; one behind waits for the person ("held": both are
    # behind, as a page in front does not run on while lite is held).
    with Lite("twop", LITE_BUDGET="off", **guard()) as l:
        l("look", C + "/tag"); first = l.shown()
        for r in rounds:
            SEEN.clear(); new = []; want = [1, 1 if r == "held" else 2]
            for u in (A, C): l("open", u + "/slow"); new.append(l.shown())
            if r == "held": l("tab", str(first))
            both = r != "held" or held(l, 2); wait(lambda: ran(l, new) and len(SEEN) >= sum(want), 25); time.sleep(.5); t = l.all(); why = [t[i].get("why") for i in new]; n = [loads("/slow", h) for h in HOSTS]; m = []
            check(f"two: a person's tabs, round {r}: both say out of memory, only one in front loaded again, once", both and all(w and "out of memory" in w for w in why) and n == want, (both, why, n))
            for i in new: l("tab", str(i)); time.sleep(.4); m.append((l.crash().get("text", ""), l.bar()["text"])); l("close", str(i))
            check(f"two: a person's tabs, round {r}: both show the plain page", all("too much memory" in x for x, _ in m), m)
            check(f"two: a person's tabs, round {r}: and the address of the page that crashed", all(b.endswith("/slow") for _, b in m), m)


def calm():
    """Pages that take a lot and are fine: one load, nothing stopped. Under a small cap the
    kernel itself ends some of them (300 MB a second always, the others now and then), guard or
    not: there only the guard is judged, and the line below says what the kernel did."""
    for page in ("/heavy", "/once500", "/churn300", "/once220", "/churn130"):
        if CAP >= 2048 and page in ("/once220", "/churn130"): continue
        kernel = CAP < 2048
        good, said, top, log = 0, [], 0, []
        for r in range(ROUNDS or 5):     # a fresh lite each time: nothing left in memory or swap by the last page
            with Lite("calm", **guard()) as l:
                l("look", C + "/tag"); SEEN.clear(); l("open", A + page); i = l.shown(); full = False; end = time.time() + (12 if page == "/churn300" else 20)
                while not full and time.time() < end: top = max(top, l.mb()); full = l.all()[i].get("state") == "awake" and "full and well" in l("read"); time.sleep(.2)
                top = max(top, l.mb()); time.sleep(3.2)     # longer than the guard looks back
                k, g = l.kills(), len(l.lines("runaway guard:")); ok = not g and (kernel or (full and not k and loads(page) == 1)); good += ok; said.append((loads(page), k, g)); log += l.lines("runaway guard:") + l.lines("out of memory")
        check(f"calm: {page[1:]} under {CAP} MB: {'not stopped by the guard' if kernel else 'left alone'}, {good} of {len(said)}", good == len(said), log); print(f"     lite reached {top} MB; each time (loads, kernel kills, guard stops): {said}", flush=True)


def fast():
    with Lite("fast", **guard()) as l:
        l("look", C + "/tag"); SEEN.clear(); l("open", A + "/run"); wait(lambda: loads("/run") == 2 and l.crash().get("open"), 25); time.sleep(.5); m = l.crash()
        check(f"fast: a fast runaway under {CAP} MB: loaded again once, then the plain page", loads("/run") == 2 and "too much memory" in m.get("text", ""), (m, loads("/run")))
        print(f"     kernel kills {l.kills()};", "; ".join(x[6:] for x in l.lines("runaway guard:")) or "the guard stopped none", *l.lines("out of memory"), sep="\n     ", flush=True)


def picture_part():
    """A large animated picture (300 frames of 6.5 MB) costs a few frames, plays, and is still
    cached on disk. Build 16 kept every frame and was killed within 3 s of it arriving."""
    size = len(picture()) >> 10
    for page, gif in (("/post", "/quick.gif"), ("/post-slow", "/slow.gif"), ("/post-decode", "/decode.gif"), ("/post-async", "/async.gif")):
        with Lite("pic") as l:
            l("look", C + "/tag"); SEEN.clear(); l.ui("ui-type", A + page); l.ui("ui-key", "Return"); top, end = 0, time.time() + (10 if "slow" in page else 7)
            while time.time() < end: top = max(top, l.page_mb()); time.sleep(.1)
            see = lambda: sp.run(["grim", "-g", "360,200 500x400", "-"], capture_output=True).stdout
            a = see(); time.sleep(.4); b = see()
            check(f"picture: {page[1:]}, {size} KB, 300 frames: at most 600 MB, no kill", top < 600 and not l.kills() and loads(page) == 1, (top, l.kills(), loads(page))); print(f"     the page reached {top} MB", flush=True)
            check(f"picture: {page[1:]}: and it plays", a and a != b)
            l.ui("ui-type", A + "/tag"); l.ui("ui-key", "Return"); time.sleep(1); l("open", A + page); time.sleep(1); check(f"picture: {page[1:]}: a second visit takes it from the disk cache", loads(gif) == 1 and loads(page) == 2, SEEN)


def png():
    """A large animated PNG (WebKit keeps all its frames) shows its first frame and a play mark
    until it is clicked; a smaller one plays. Build 17 was killed by the first."""
    see = lambda: sp.run(["grim", "-g", "360,200 500x400", "-"], capture_output=True).stdout
    def go(l, page, s=4):
        l("look", C + "/tag"); SEEN.clear(); l.ui("ui-type", A + page); l.ui("ui-key", "Return"); top, end = 0, time.time() + s
        while time.time() < end: top = max(top, l.page_mb()); time.sleep(.1)
        a = see(); time.sleep(.4); return top, a != see()
    for page in ("/png300", "/png600", "/png-back", "/png-frame", "/png-strict"):
        with Lite("png") as l:
            top, plays = go(l, page); shot(page[1:]); check(f"png: {page[1:]}: at most 600 MB, no kill, still", top < 600 and not l.kills() and not plays, (top, l.kills(), plays)); print(f"     the page reached {top} MB", flush=True)
            if page == "/png-strict": IN.click(640, 450); check("png: where the site's rules refuse the mark, a click is the page's", wait(lambda: loads("/tag") == 1, 3), SEEN)
    with Lite("png") as l:
        top, plays = go(l, "/png20", 2); check("png: 20 frames (130 MB): plays by itself", plays and not l.kills(), top)
        top, plays = go(l, "/png64", 3); a = see(); check("png: 64 frames (420 MB): still", not plays and top < 600, (top, plays))
        IN.click(640, 450); time.sleep(2.5); a = see(); time.sleep(.4); top = l.page_mb(); shot("png64-played"); check("png: one click plays it, and is not the link's", a != see() and not loads("/tag") and not l.kills(), (top, SEEN, l.kills())); print(f"     playing, the page holds {top} MB", flush=True)
        IN.click(640, 450); check("png: the next click is the page's own", wait(lambda: loads("/tag") == 1, 3), SEEN)


def peak():
    """The peak in the message is what the page reached, also for a page loaded again by hand."""
    with Lite("peak") as l:
        l("look", C + "/tag"); SEEN.clear(); l("open", A + "/run"); wait(lambda: loads("/run") == 2 and l.crash().get("open"), 20); time.sleep(.5)
        for r in range(4):
            m = l.crash(); mb = int((re.search(r"reached (\d+) MB", m.get("text", "")) or [0, 0])[1])
            check(f"peak: crash {r + 1}: says at least two thirds of the {CAP} MB cap", mb * 3 >= CAP * 2, m.get("text")); print(f"     it says {mb} MB", flush=True)
            if r == 3 or not m.get("buttons"): break
            n = loads("/run"); x, y = m["buttons"][0]["at"]; IN.click(x + 1, y + 26); wait(lambda: loads("/run") > n, 5); wait(lambda: l.crash().get("open"), 15); time.sleep(.5)


def nav_after_crash():
    """Typing a new address into the bar on a crashed tab clears the crash card and loads the new page."""
    with Lite("navcrash", **guard()) as l:
        l("look", C + "/tag"); SEEN.clear(); l("open", A + "/run")
        wait(lambda: loads("/run") == 2 and l.crash().get("open"), 20); time.sleep(.3)
        check("nav_after_crash: crashed tab shows the crash card first", l.crash().get("open") is True, l.crash())
        l.ui("ui-type", A + "/tag"); l.ui("ui-key", "Return")
        ok = wait(lambda: not l.crash().get("open") and loads("/tag") >= 1 and "crashed" not in (l.all()[l.shown()].get("state", "") if l.all() else ""), 8)
        check("nav_after_crash: typing a new URL hides the crash card and loads it", ok, (l.crash(), l.all(), loads("/tag")))


ALL = ["person", "agent", "loop", "heal", "two", "calm", "picture", "png", "peak", "nav_after_crash"]
if __name__ == "__main__":
    for n in (1, 2, 3):
        s = http.server.ThreadingHTTPServer((f"127.0.0.{n}", PORT), H); s.daemon_threads = True; threading.Thread(target=s.serve_forever, daemon=True).start()
    IN = Input()
    for n in sys.argv[1:] or ALL:
        SEEN.clear()
        try: globals()["picture_part" if n == "picture" else n]()
        except Exception as e: check(f"{n}: ran to its end", False, repr(e))
    print(f"{sum(rows)} of {len(rows)} passed"); sys.exit(0 if all(rows) else 1)
