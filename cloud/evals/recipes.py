#!/usr/bin/env python3
"""recipes.py [PORT]: the eval tasks done by fixed litectl commands, no AI. About a minute.

Two uses: a fast regression check of lite on these page patterns (run it after any change),
and proof that the recipes the playbooks teach really work. It reads the server's log for
what a model would have to see (the canvas disc's place, the cards' words come from
replies). Exit 0 if every task gave its code.
"""
import json, os, re, subprocess, sys, time
here = os.path.dirname(os.path.abspath(__file__))
port = sys.argv[1] if len(sys.argv) > 1 else "8899"
name = "recipes"
subprocess.run([f"{here}/ev.sh", "start", "lite", name, port], check=True, stdout=subprocess.DEVNULL)
L = f"{here}/runs/{name}/bin/litectl"; B = f"http://127.0.0.1:{port}/t"
def lc(*a, t=90):
    r = subprocess.run([L, *a], capture_output=True, text=True, timeout=t)
    return r.stdout + r.stderr
def code(out, k):
    m = re.search(k.upper() + r"-\d{4}", out); return m.group(0) if m else None
res, times = {}, {}
def task(k, f):
    t0 = time.time()
    try: res[k] = f()
    except Exception as e: res[k] = None; print(f"{k}: {type(e).__name__}: {e}")
    times[k] = time.time() - t0

def pairs():
    out = lc("steps", f"open {B}/pairs", *[f'click "Card {i}"' for i in range(1, 13)], "read")
    words = {}
    for i, blk in enumerate(re.split(r"^step: \d+ of \d+ click", out, flags=re.M)[1:13], 1):
        m = re.search(r"text_new:\n(?:.*\n)*?([a-z]+)(?: \(matched\))?\n", blk)
        if m: words[i] = m.group(1)
    # cards whose word was not caught in a reply: read them one by one
    for i in range(1, 13):
        if i not in words:
            o = lc("click", f"Card {i}")
            m = re.search(r"text_new:\n(?:.*\n)*?([a-z]+)\n", o)
            if m: words[i] = m.group(1)
    by = {}
    for i, w in words.items(): by.setdefault(w, []).append(i)
    steps = []
    for w, ii in by.items():
        if len(ii) == 2: steps += [f'try click "Card {ii[0]}"', f'try click "Card {ii[1]}"']
    return code(lc("steps", *steps, "read"), "pairs")

def slide():
    out = lc("look", f"{B}/slide")
    b = [0 if x == "blank" else int(x) for x in re.findall(r"^(?:Tile (\d)|blank)$", out, flags=re.M)] if False else None
    order = re.findall(r"^Tile (\d)$", out, flags=re.M)
    q = lc("query", "#g button")
    b = [0 if "blank" in l else int(re.search(r"Tile (\d)", l).group(1)) for l in q.splitlines() if re.match(r"\d+\. ", l)]
    goal = (1, 2, 3, 4, 5, 6, 7, 8, 0)
    seen, todo = {tuple(b): []}, [tuple(b)]
    while todo:                                  # breadth-first: the shortest solution
        s = todo.pop(0)
        if s == goal: break
        z = s.index(0)
        for d in (-3, 3, -1, 1):
            n = z + d
            if not 0 <= n < 9 or (d in (-1, 1) and n // 3 != z // 3): continue
            t = list(s); t[z], t[n] = t[n], t[z]; t = tuple(t)
            if t not in seen: seen[t] = seen[s] + [s[n]]; todo.append(t)
    return code(lc("steps", *[f'click "Tile {v}"' for v in seen[goal]], "read"), "slide")

def reflex():
    return code(lc("steps", f"open {B}/reflex", "click Start", 'until text "Your code": click css:button.target', "read"), "reflex")

def wizard():
    return code(lc("form", f"{B}/wizard", "Full name=Mara Quill", "Team name=Harbour Lab", "Country=Portugal", "Start date=14 March 2027",
                   "Plan=Team", "Seats=12", "terms=on", "--next", "Next", "--submit", "Create workspace"), "wizard")

def shop():
    for pg in (1, 2, 3):
        out = lc("look", f"{B}/shop?cat=lamp&stock=1&sort=price&page={pg}")
        for sku, stars in re.findall(r"(KT-\d+)\n.*\n.*\n.*\n(\d\.\d) stars", out):
            if float(stars) >= 4.0:
                return code(lc("steps", f"fill SKU {sku}", 'click "Check SKU"', 'wait "Your code"', "read"), "shop")

def plans():
    out = lc("look", f"{B}/plans", "click Support", 'wait "Response times"', 'click "Response times"')
    m = re.search(r"Priority\s+(\d+) minutes", out)
    return code(lc("steps", f"fill Minutes {m.group(1)}", 'click "Check answer"', 'wait "Your code"', "read"), "plans")

def canvas():
    lc("look", f"{B}/canvas")
    at = json.loads(open(f"{here}/runs/{name}/server.jsonl").readline())["canvas"]
    box = re.search(r"box in the window is (\d+),(\d+)", lc("click", "css:canvas", "--at", "0,0"))
    x, y = int(box.group(1)) + 1 + at["x"], int(box.group(2)) + 1 + at["y"]      # +1: the canvas border
    return code(lc("steps", f"click css:canvas --at {x},{y}", 'wait "Your code"', "read"), "canvas")

def combo():
    return code(lc("steps", f"open {B}/combo", 'fill "Nearest city" Tam', 'wait "Tampere"', 'click "Tampere, Finland"', 'wait "Chosen"',
                   'click "Get depot pass"', 'wait "Your code"', "read"), "combo")

for k, f in (("pairs", pairs), ("slide", slide), ("reflex", reflex), ("wizard", wizard), ("shop", shop), ("plans", plans), ("canvas", canvas), ("combo", combo)):
    task(k, f)
log = [json.loads(l) for l in open(f"{here}/runs/{name}/server.jsonl")]
want = log[0]["codes"]
ok = 0
for k in want:
    good = res.get(k) == want[k] and any(e["ev"] == k + "-code" for e in log)
    ok += good
    print(f"{k:8} {'ok  ' if good else 'FAIL'} {times[k]:5.1f} s  {res.get(k) or ''}")
print(f"recipes: {ok} of {len(want)} in {sum(times.values()):.0f} s")
subprocess.run([f"{here}/ev.sh", "end", name], stdout=subprocess.DEVNULL)
sys.exit(0 if ok == len(want) else 1)
