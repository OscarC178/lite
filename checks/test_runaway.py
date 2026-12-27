#!/usr/bin/env python3
"""Checks for a tab that runs away with memory (27 December 2026).

  test_runaway.py [person] [agent] [loop] [heal] [heavy]     (none named: all)

LITECTL=/path/to/litectl picks the build. Local stand-ins only, each in a lite capped at
900 MB, one at a time. Needs a hidden sway screen of 1280x720 (WAYLAND_DISPLAY): the presses
are real mouse events (realinput.py). SHOTS=FOLDER keeps pictures (needs grim).
GUARD=off runs `loop` and `heal` with the runaway guard off (the kernel ends the page)."""
import http.server, json, os, re, subprocess as sp, sys, threading, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from test_scorecard import check, rows
import test_popup as P
from test_popup import wait
from realinput import Input

PORT = 18911
A, B, C = (f"http://127.0.0.{n}:{PORT}" for n in (1, 2, 3))     # two sites, and between them the "tracker" (B)
SEEN = []     # (when, host, path)
MODE = (1099, 53)     # the Full / Light switch
# About 2 GB a second, with a breath between steps, as a page's own timers have.
RUN = "function run(){const k=[];(function g(){for(let i=0;i<4;i++)k.push(new Uint8Array(4e6).fill(7));setTimeout(g,8)})()}"
PAGES = {
    "/tag": f"<title>Tag</title><p id=o>no tag</p><script src={B}/tag.js></script><img src={B}/dot.png><iframe srcdoc='<script src={B}/in-frame.js></script>'></iframe>",
    # Takes memory without end, whatever is blocked; a line in the console first.
    "/run": f"<title>Run</title><p>Running</p><script>{RUN};setTimeout(()=>{{throw new Error('before the end')}},50);setTimeout(run,600)</script><script src={B}/tag.js></script>",
    # Does so only when the tag is refused.
    "/when": f"<title>When</title><p>The feed is here</p><script>{RUN}</script><script src={B}/tag.js onerror='setTimeout(run,600)'></script>",
    # 600 MB over 10 s, then rest.
    "/heavy": "<title>Heavy</title><p id=o>filling</p><script>k=[];t=setInterval(()=>{k.push(new Uint8Array(6e6).fill(7));if(k.length>99){clearInterval(t);o.textContent='full and well'}},100)</script>",
}


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        SEEN.append((time.time(), self.headers["Host"].split(":")[0], self.path))
        js = self.path.endswith(".js"); b = (("window.o&&(o.textContent='tag ran')" if js else "<!doctype html><meta charset=utf-8>" + PAGES.get(self.path, "")) if self.path != "/dot.png" else "").encode()
        self.send_response(200); self.send_header("Content-Type", "text/javascript" if js else "text/html; charset=utf-8"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)


def loads(path): return sum(p == path for _, _, p in SEEN)


class Lite(P.Lite):
    def __init__(self, name, **env): super().__init__(name, LITE_MEM_MAX_MB="900", LITE_BLOCK_TEST_HOSTS="127.0.0.2", **env)
    def agent(self, *a):
        self.env["LITE_SESSION"] = "bot"
        try: return self(*a)
        finally: del self.env["LITE_SESSION"]
    def crash(self): return self.ui("ui-crash")
    def lines(self, word): return [x.strip() for x in open(self.log) if word in x]


def shot(name):
    if os.environ.get("SHOTS"): sp.run(["grim", f"{os.environ['SHOTS']}/{name}.png"])


def guard(): return {"LITE_RUNAWAY_GUARD": "off"} if os.environ.get("GUARD") == "off" else {}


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
        m = l.crash(); check("loop: then the tab stays crashed, with a plain page", m.get("open") and "too much memory" in m["text"] and "twice" in m["text"] and re.search(r"reached \d{3} MB", m["text"]), m); shot("crashed")
        check("loop: and both buttons", [b["text"] for b in m.get("buttons", [])] == ["Reload", "Reload without tracker blocking"], m)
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


def heavy():
    with Lite("heavy") as l:
        l("open", A + "/heavy"); time.sleep(9); ok = wait(lambda: "full and well" in l("read"), 20); t = l("read") + l("tabs")
        check("heavy: 600 MB over 10 s is left alone", ok and loads("/heavy") and '"crashed":0' in t and not l.lines("runaway guard:"), t + str(l.lines("guard") + l.lines("out of")))


ALL = ["person", "agent", "loop", "heal", "heavy"]
if __name__ == "__main__":
    for n in (1, 2, 3):
        s = http.server.ThreadingHTTPServer((f"127.0.0.{n}", PORT), H); s.daemon_threads = True; threading.Thread(target=s.serve_forever, daemon=True).start()
    IN = Input()
    for n in sys.argv[1:] or ALL:
        SEEN.clear()
        try: globals()[n]()
        except Exception as e: check(f"{n}: ran to its end", False, repr(e))
    print(f"{sum(rows)} of {len(rows)} passed"); sys.exit(0 if all(rows) else 1)
