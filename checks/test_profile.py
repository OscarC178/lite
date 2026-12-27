#!/usr/bin/env python3
"""Checks for the profile button and `signin --list` / `--remove` (27 December 2026).

  test_profile.py [menu] [elsewhere] [agents] [only]     (none named: all)

LITECTL=/path/to/litectl picks the build. Local stand-ins only. Needs a hidden sway screen of
1280x720 (WAYLAND_DISPLAY): the presses are real key and mouse events (realinput.py).
SHOTS=FOLDER keeps pictures of the menu and of the sign-in window (needs grim)."""
import http.server, json, os, subprocess as sp, sys, threading, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from test_scorecard import check, rows
import test_popup as P
from test_popup import wait
from realinput import Input

PORT = 18891
B, C = (f"http://127.0.0.{n}:{PORT}" for n in (2, 3))     # and 127.0.0.4, which the checks put on the block list
BUTTON, REMOVE, PAGE = (1250, 53), (1212, 196), (640, 438)     # REMOVE: of the first site in the menu; ADD: with 0, 1, 2 sites
ADD = [(1076, 250), (1076, 250), (1076, 276)]


class H(http.server.BaseHTTPRequestHandler):
    """A site with a sign-in page: one press signs in (a cookie no script can see, and site data)."""
    def log_message(self, *a): pass
    def out(self, body, *heads):
        b = ("<!doctype html><meta charset=utf-8>" + body).encode(); self.send_response(200)
        for k, v in (("Content-Type", "text/html; charset=utf-8"), ("Content-Length", str(len(b))), *heads): self.send_header(k, v)
        self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        if self.path in ("/login", "/own"): return self.out(f"<title>Log in</title><h1>Log in to the stand-in</h1><form method=post action={self.path}><button style='position:fixed;left:0;top:30vh;width:100vw;height:40vh'>Log in</button></form>")
        self.out(f"<title>Who</title><p>Cookie: {self.headers.get('Cookie', 'none')}</p><p id=o></p><script>o.textContent='Kept: '+(localStorage.kept||'nothing')</script>")
    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"] or 0))
        self.out("<title>Welcome</title><p>Logged in</p><script>localStorage.kept='token'</script>", ("Set-Cookie", f"who={'me' if self.path == '/own' else 'owner'}; Max-Age=9999; Path=/; HttpOnly"))


class Lite(P.Lite):
    """A person's lite; `agent(...)` is a command from an agent's session in it."""
    def menu(self): return self.ui("ui-profile")
    def agent(self, *a):
        self.env["LITE_SESSION"] = "bot"
        try: return self(*a)
        finally: del self.env["LITE_SESSION"]
    def list(self): return self("signin", "--list").strip()
    def put(self, *sites): os.makedirs(self.dir + "/signed", exist_ok=True); open(self.dir + "/signed/sites.json", "w").write(json.dumps(sites))
    def sign_in(self, host):
        """By the person's command, and a real press on the page."""
        self("signin", host + "/login"); time.sleep(1.2); IN.click(*PAGE); wait(lambda: any(t == "Welcome" for _, t in self.tabs())); time.sleep(.3)


def shot(name):
    if os.environ.get("SHOTS"): sp.run(["grim", f"{os.environ['SHOTS']}/{name}.png"])


def menu_open(l):
    if not l.menu()["open"]: IN.click(*BUTTON); wait(lambda: l.menu()["open"], 2); time.sleep(.3)
    return l.menu()


def add(l, text):
    """"Add a site..." by mouse, the site typed and sent with Enter."""
    m = menu_open(l)
    if not m["typing"]: IN.click(*ADD[len(m["rows"])])
    IN.key("ctrl+a"); sp.run(["wtype", text]); time.sleep(.2); IN.key("enter"); time.sleep(.3); return l.menu()


def menu():
    with Lite("menu") as l:
        open(l.dir + "/blocked.json", "w").write('["127.0.0.4", "monzo.com"]')
        l("open", C + "/who"); m = l.menu(); check("menu: the button is there, its menu shut", m["button"] and not m["open"], m)
        m = menu_open(l); check("menu: a click opens it, with no sites yet", m["open"] and m["rows"] == [], m)
        IN.key("esc"); time.sleep(.3); check("menu: Escape shuts it", not l.menu()["open"], l.menu())
        n = len(l.tabs())
        for text, why in (("127.0.0.4:18891", "block list"), ("monzo.com", "block list"), ("http://example.org", "https"), ("example", "not a site's address"), ("my bank", "not a site's address")):
            m = add(l, text); check(f"menu: Add {text}: refused, and says why", m["open"] and why in m["say"] and len(l.tabs()) == n and l.list() == "sites: none", (m, l.list()))
            if text == "monzo.com": shot("menu-refused")
        m = add(l, B[7:] + "/login"); time.sleep(1.2); m = l.menu()
        check("menu: Add opens the sign-in window, marked as the agents'", not m["open"] and len(l.tabs()) == n + 1 and m["title"].startswith("Agents' sign-in: 127.0.0.2"), (m, l.tabs())); shot("signin-window")
        IN.click(*PAGE); ok = wait(lambda: any(t == "Welcome" for _, t in l.tabs())); check("menu: signed in there by hand", ok, l.tabs()); time.sleep(.5)
        IN.key("ctrl+w"); time.sleep(.5); m = l.menu(); check("menu: that tab closed, the person's own is not marked", m["title"] == "lite", m)
        l.sign_in(C); IN.key("ctrl+w"); time.sleep(.3)
        m = menu_open(l); check("menu: both sites are listed", m["rows"] == ["127.0.0.2", "127.0.0.3"] and l.list() == "sites: 127.0.0.2, 127.0.0.3", (m, l.list())); shot("menu"); IN.key("esc")
        o = l("look", B + "/who"); check("menu: the person's own window is not signed in by it", "Cookie: none" in o, o)
        l("open", B + "/own"); time.sleep(.8); IN.click(*PAGE); wait(lambda: any(t == "Welcome" for _, t in l.tabs())); o = l("look", B + "/who"); check("menu: (the person signs in to the site in their own window too, as someone else)", "who=me" in o, o)
        o = l.agent("look", C + "/who"); check("menu: an agent gets the second site signed in", "who=owner" in o and "signed_in: yes" in o, o)
        o = l.agent("look", B + "/who"); check("menu: and the first", "who=owner" in o and "Kept: token" in o and "signed_in: yes" in o, o)
        menu_open(l); IN.click(*REMOVE); m = l.menu(); check("menu: one press on Remove only asks", len(m["rows"]) == 2 and "127.0.0.2" in l.list(), m); shot("menu-sure")
        IN.click(*REMOVE); wait(lambda: l.menu()["say"]); m = l.menu(); check("menu: the second signs agents out", m["rows"] == ["127.0.0.3"] and "signed out of 127.0.0.2" in m["say"] and l.list() == "sites: 127.0.0.3", (m, l.list())); shot("menu-removed"); IN.key("esc")
        o = l.agent("read"); check("menu: the page the agent had open is gone", l.code == 1 and "owner" not in o, o)
        o = l.agent("look", B + "/who"); check("menu: the agent's tab is signed out", "who=owner" not in o and "signed_in" not in o, o)     # what it gets now is the window's ordinary store
        o = l.agent("look", C + "/who"); check("menu: the other site stays signed in", "who=owner" in o, o)
        o = l("look", B + "/who"); check("menu: and so does the person's own window", "who=me" in o and "Kept: token" in o, o)
        l("signin", B + "/who"); time.sleep(1); o = l.agent("look", B + "/who")
        check("menu: added again without signing in: nothing had been kept", "Cookie: none" in o and "Kept: nothing" in o and "signed_in: yes" in o, o)


def elsewhere():
    # The agents' browser is another lite on the same store: the person's one only changes the list for it.
    with Lite("elsewhere") as l:
        l.sign_in(B); l.sign_in(C); o = l.agent("look", B + "/who"); check("elsewhere: an agent is signed in", "who=owner" in o, o)
        l.put("127.0.0.3"); o = l.agent("read"); check("elsewhere: taken off the list by another lite: the open page is gone at once", l.code == 1 and "owner" not in o, o)
        time.sleep(1); l.put("127.0.0.3", "127.0.0.2"); o = l.agent("look", B + "/who"); check("elsewhere: and this lite's own cookies for it too", "Cookie: none" in o and "Kept: nothing" in o, o)
        o = l.agent("look", C + "/who"); check("elsewhere: the other site stays signed in", "who=owner" in o, o)
        os.remove(l.dir + "/signed/sites.json"); l.agent("tabs"); time.sleep(3); l.put("127.0.0.3"); o = l.agent("look", C + "/who"); check("elsewhere: a list that is missing for a moment clears nothing", "who=owner" in o, o)


def agents():
    with Lite("agents") as l:
        l.sign_in(B); l.agent("look", C + "/who")
        for a in (["--list"], ["--remove", "127.0.0.2"], [C + "/login"]):
            o = l.agent("signin", *a); check(f"agents: a session cannot: signin {a[0][:9]}", l.code == 1 and "person" in o and "127.0.0.2" not in o and l.list() == "sites: 127.0.0.2", o)
        for a in (["ui-profile"], ["ui-click", "profile"]):
            o = l.agent(*a); check(f"agents: nor look at or open the menu: {a[0]}", l.code == 1 and not l.menu()["open"], o)
        o = l("signin", "--remove", "example.org"); check("agents: a person's command: a site that is not there", l.code == 1 and "not signed in to" in o, o)
        o = l("signin", "--forget"); check("agents: a person's command: a flag it does not know", l.code == 1 and l.list() == "sites: 127.0.0.2", o)
        n = len(l.tabs()); o = l("signin", "--remove", "127.0.0.2"); check("agents: a person's command removes it, and its sign-in window", l.code == 0 and "signed out of 127.0.0.2" in o and l.list() == "sites: none" and len(l.tabs()) == n - 1, (o, l.tabs()))
        o = l.agent("look", B + "/who"); check("agents: an agent is then signed out", "Cookie: none" in o and "signed_in" not in o, o)


def only():
    with Lite("only", LITE_AGENT_ONLY="1") as l:
        l("look", C + "/who"); m = l.menu(); check("only: no button in a lite for agents only", m.get("ok") and m["button"] is False, m)
        l.put("127.0.0.2"); shot("agent-only")
        for a in (["--list"], ["--remove", "127.0.0.2"]):
            o = l("signin", *a); check(f"only: signin {a[0]} is refused with no session name too", l.code == 1 and "only a person" in o and "127.0.0.2" in open(l.dir + "/signed/sites.json").read(), o)
    with Lite("switch", LITE_PROFILE_BUTTON="off") as l:
        l("open", C + "/who"); m = l.menu(); check("only: LITE_PROFILE_BUTTON=off hides it", m["button"] is False, m)


ALL = ["menu", "elsewhere", "agents", "only"]
if __name__ == "__main__":
    for n in (2, 3, 4):
        s = http.server.ThreadingHTTPServer((f"127.0.0.{n}", PORT), H); s.daemon_threads = True; threading.Thread(target=s.serve_forever, daemon=True).start()
    IN = P.IN = Input()
    for n in sys.argv[1:] or ALL:
        try: globals()[n]()
        except Exception as e: check(f"{n}: ran to its end", False, repr(e))
    print(f"{sum(rows)} of {len(rows)} passed"); sys.exit(0 if all(rows) else 1)
