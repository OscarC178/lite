#!/usr/bin/env python3
"""One click in the address bar selects the whole address, whatever came before it.

  test_addrbar.py [CASE...]     (none named: all; TIMES=5 rounds of each)

After any page load or change of tab, the next click selects the whole address, a second one
puts the cursor there, and a double click picks a word. Real presses on a hidden sway screen
(realinput.py); LITECTL picks the build. Local pages only."""
import glob, http.server, os, subprocess as sp, sys, threading, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import test_popup as P
from test_popup import A, BAR, PAGE, WORD, WIDE, Lite, check, rows
from realinput import Input

TIMES = int(os.environ.get("TIMES", 5))
P.PAGES |= {
    "/link": f"<title>Link</title><a {WIDE} href=/two>Go</a>",
    "/moved": "<title>Moved</title><script>setTimeout(()=>location.replace('/two?moved'),400)</script>",
    "/push": f"<title>Push</title><button {WIDE} onclick=\"history.pushState(0,'','/push?'+Date.now())\">Go</button>",
    "/wait": "<title>Wait</title><p>Came late</p>",
    "/late": "<title>Late</title><script>setTimeout(()=>history.replaceState(0,'','/late?id=77'),500)</script>",
}
BLANK = (900, 600)     # an empty part of every page


class H(P.H):
    def do_GET(self):
        if self.path == "/wait": time.sleep(1)
        super().do_GET()


def typed(words):
    sp.run(["wtype", words], check=True); IN.key("enter"); time.sleep(.7)


# Each case leaves the window as a person would, just before the click that is tested.
def enter(l): IN.click(*BLANK); IN.key("ctrl+l"); typed(A + "/two")
def click_enter(l): IN.click(*BLANK); IN.click(*BAR); typed(A + "/two")
def same_again(l): enter(l); IN.click(*BAR); IN.key("enter"); time.sleep(.7)
def ctrl_l(l): IN.click(*BLANK); IN.key("ctrl+l")
def reload(l): IN.click(*BLANK); IN.click(*BAR); time.sleep(.6); IN.click(*BAR); IN.key("f5"); time.sleep(.7)
def link(l): l.start(A + "/link"); IN.click(*PAGE); time.sleep(.7)
def bar_then_link(l): l.start(A + "/link"); IN.click(*BAR); IN.click(*PAGE); time.sleep(.7)
def redirect(l): IN.click(*BLANK); IN.key("ctrl+l"); typed(A + "/moved"); time.sleep(.7)
def late(l): IN.click(*BLANK); IN.key("ctrl+l"); typed(A + "/late"); time.sleep(.7)
def push(l): l.start(A + "/push"); IN.click(*PAGE); time.sleep(.4)
def new_tab(l): IN.key("ctrl+t"); time.sleep(.5); typed(A + "/two")
def back(l): enter(l); IN.click(*BAR); IN.key("alt+left"); time.sleep(.7)
def forward(l): back(l); IN.click(*BAR); IN.key("alt+right"); time.sleep(.7)
def switch(l): new_tab(l); IN.click(*BAR); time.sleep(.6); IN.click(*BAR); IN.key("ctrl+shift+tab"); time.sleep(.9)
def switch_back(l): switch(l); IN.click(*BAR); IN.key("ctrl+tab"); time.sleep(.9)
def other_window(l):
    """The cursor is in the bar; the person looks at another window and comes back."""
    IN.click(*BLANK); IN.click(*BAR); time.sleep(.6); IN.click(*BAR)
    IN.key("ctrl+h"); time.sleep(.6)
    sock = os.environ.get("SWAYSOCK") or glob.glob(os.environ["XDG_RUNTIME_DIR"] + "/sway-ipc.*")[0]
    sp.run(["swaymsg", "-s", sock, '[title="^History$"] kill'], check=True, stdout=sp.DEVNULL); time.sleep(.5)
def still_loading(l):
    """A click while a slow page is on its way; the page comes; the next click."""
    IN.click(*BLANK); IN.key("ctrl+l"); sp.run(["wtype", A + "/wait"], check=True); IN.key("enter"); time.sleep(.3); IN.click(*BAR); time.sleep(1.2)
def slip(l): IN.click(*BLANK)
def slip_enter(l): enter(l)


CASES = {f.__name__: f for f in (enter, click_enter, same_again, ctrl_l, reload, link, bar_then_link, redirect, late, push, new_tab,
                                 back, forward, switch, switch_back, other_window, still_loading, slip, slip_enter)}


def run(name):
    f, good, second, word, last = CASES[name], 0, 0, 0, []
    with Lite("addr") as l:
        l.start(A + "/one")
        for i in range(TIMES):
            for t, _ in l.tabs()[2:]: l("close", str(t))
            if name in ("back", "forward", "same_again"): l.start(A + "/one")
            f(l)
            IN.press(*BAR, dx=2 if name.startswith("slip") else 0); b = l.bar()
            ok = b["focused"] and b["len"] > 5 and b["selected"] == [0, b["len"]]; good += ok
            if not ok: last.append(b["selected"])
            time.sleep(.6); IN.press(*BAR); b = l.bar(); second += b["focused"] and not b["selected"]
            time.sleep(.6); IN.click(*WORD, times=2); s = l.bar()["selected"]; word += bool(s) and s != [0, b["len"]]
    check(f"{name}: first click selects all {good}/{TIMES}, second places the cursor {second}/{TIMES}, double click a word {word}/{TIMES}",
          good == second == word == TIMES, last)


def focus():
    """After Enter the keys go to the page."""
    with Lite("addr") as l:
        l.start(A + "/one"); n = 0
        for _ in range(TIMES): enter(l); n += not l.bar()["focused"]
    check(f"after Enter the page has the focus {n}/{TIMES}", n == TIMES)


if __name__ == "__main__":
    s = http.server.ThreadingHTTPServer(("127.0.0.1", 18881), H); s.daemon_threads = True; threading.Thread(target=s.serve_forever, daemon=True).start()
    IN = P.IN = Input()
    for n in sys.argv[1:] or [*CASES, "focus"]:
        try: focus() if n == "focus" else run(n)
        except Exception as e: check(f"{n}: ran to its end", False, repr(e))
    print(f"{sum(rows)} of {len(rows)} passed"); sys.exit(0 if all(rows) else 1)
