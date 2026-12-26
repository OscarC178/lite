#!/usr/bin/env python3
"""recipes2.py [PORT]: the second task set by fixed litectl commands, no AI (see recipes.py)."""
import json, os, re, subprocess, sys, time
here = os.path.dirname(os.path.abspath(__file__))
port = sys.argv[1] if len(sys.argv) > 1 else "8898"
name = "recipes2"
subprocess.run([f"{here}/ev.sh", "start", "lite", name, port], check=True, stdout=subprocess.DEVNULL, env={**os.environ, "SET": "2"})
L = f"{here}/runs/{name}/bin/litectl"; B = f"http://127.0.0.1:{port}/t"
def lc(*a, t=90):
    r = subprocess.run([L, *a], capture_output=True, text=True, timeout=t); return r.stdout + r.stderr
def code(out, k):
    m = re.search(k.upper() + r"-\d{4}", out); return m.group(0) if m else None
time.sleep(1.5)
start = json.loads(open(f"{here}/runs/{name}/server.jsonl").readline())
res, times = {}, {}
def maze():
    return code(lc("steps", f"open {B}/maze", *[f"click {d}" for d in "Down Down Right Right Down Right Right Down Down Right".split()], "read"), "maze")
def ledger():
    out = lc("steps", f"open {B}/ledger", "read", "click Next", "read", "click Next", "read", "click Next", "read")
    rows = re.findall(r"(INV-\d+) .*? £([\d.]+) Overdue", out)
    best = max(rows, key=lambda r: float(r[1]))[0]
    return code(lc("steps", f'fill "Invoice number" {best}', 'click "Check invoice"', 'wait "Your code"', "read"), "ledger")
def dials():
    return code(lc("steps", f"open {B}/dials", 'fill "Target temperature" 22.5', 'fill "Fan minutes" 45', 'click "Night mode"',
                   'fill Schedule "Saturday, Sunday"', 'click "Save settings"', 'wait "Your code"', "read"), "dials")
def gate():
    return code(lc("steps", f"open {B}/gate", 'click "Manage choices"', 'click "Reject all"', 'wait "10% off"', 'click "Close offer"',
                   'click "Reveal offer code"', 'wait "Your code"', "read"), "gate")
def chat():
    return code(lc("steps", f"open {B}/chat", 'fill Message "When does my order ship?"', "click Send", 'wait "order number" --timeout 10',
                   "fill Message ORD-5521", "click Send", 'wait "Your code" --timeout 10', "read"), "chat")
def tree():
    # open every closed folder, one a round, until the file shows (the playbook's loop)
    out = lc("steps", f"open {B}/tree", 'until exists li.found, #none: click css:#root button[aria-expanded=false]', "read") if False else ""
    for _ in range(4):
        out = lc("steps", f"open {B}/tree" if not out else "read", 'until not exists #root button[aria-expanded=false]: click css:#root button[aria-expanded=false]', "read")
        if "budget-q3.csv (" in out: break
    m = re.search(r"budget-q3\.csv \((\d+) KB\)", out)
    return code(lc("steps", f'fill "Size of budget-q3.csv in KB" {m.group(1)}', 'click "Check size"', 'wait "Your code"', "read"), "tree")
def menu():
    return code(lc("steps", f"open {B}/menu", "hover css:#ex", 'click "As CSV"', 'wait "Your code"', "read"), "menu")
def twotab():
    out = lc("steps", f"open {B}/twotab", 'click "Show pairing token"')
    n = re.search(r"opened: tab (\d+)", out).group(1)
    first = re.search(r"^page: (\d+)", out, flags=re.M)
    tk = re.search(r"TK-\d+", lc("steps", f"tab {n}", "read")).group(0)
    tabs = lc("tabs")
    one = re.search(r"^\s*(\d+)\s.*Two tabs", tabs, flags=re.M).group(1)
    return code(lc("steps", f"tab {one}", f'fill "Pairing token" {tk}', 'click "Pair device"', 'wait "Your code"', "read"), "twotab")
for k, f in (("maze", maze), ("ledger", ledger), ("dials", dials), ("gate", gate), ("chat", chat), ("tree", tree), ("menu", menu), ("twotab", twotab)):
    t0 = time.time()
    try: res[k] = f()
    except Exception as e: res[k] = None; print(f"{k}: {type(e).__name__}: {e}")
    times[k] = time.time() - t0
log = [json.loads(l) for l in open(f"{here}/runs/{name}/server.jsonl")]
ok = 0
for k, want in start["codes"].items():
    good = res.get(k) == want and any(e["ev"] == k + "-code" for e in log); ok += good
    print(f"{k:8} {'ok  ' if good else 'FAIL'} {times[k]:5.1f} s  {res.get(k) or ''}")
print(f"recipes2: {ok} of 8 in {sum(times.values()):.0f} s")
subprocess.run([f"{here}/ev.sh", "end", name], stdout=subprocess.DEVNULL)
sys.exit(0 if ok == 8 else 1)
