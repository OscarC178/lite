#!/usr/bin/env python3
"""score.py RUN...: one line per run, from its server log and command log alone."""
import json, os, sys
here = os.path.dirname(os.path.abspath(__file__))
NAMES = ("pairs", "slide", "reflex", "wizard", "shop", "plans", "canvas", "combo")
print("run\tdone\ttask1..8\tcalls\tfailed\tin_cmds_s\twall_s\textra")
for r in sys.argv[1:]:
    d = r if os.path.isdir(r) else os.path.join(here, "runs", r)
    ev = [json.loads(l) for l in open(os.path.join(d, "server.jsonl"))] if os.path.exists(os.path.join(d, "server.jsonl")) else []
    NAMES = tuple(ev[0]["codes"]) if ev and "codes" in ev[0] else NAMES
    got = {n: any(e["ev"] == n + "-code" for e in ev) for n in NAMES}
    rows = [l.rstrip("\n").split("\t") for l in open(os.path.join(d, "commands.tsv"))] if os.path.exists(os.path.join(d, "commands.tsv")) else []
    t0 = float(rows[0][0]) if rows else 0; t1 = max((float(x[1]) for x in rows), default=0)
    inside = sum(float(x[1]) - float(x[0]) for x in rows)
    extra = []
    for e in ev:
        if e["ev"] == "pairs-code": extra.append(f"pairs flips {e['flips']}")
        if e["ev"] == "maze-code": extra.append(f"maze moves {e['moves']} bumps {e['bumps']}")
        if e["ev"] == "gate-code": extra.append(f"gate cookies {e['cookies']} popup {e['popup']}")
        if e["ev"] == "menu-code": extra.append(f"menu over {e['over']}")
        if e["ev"] == "slide-code": extra.append(f"slide moves {e['moves']}")
        if e["ev"] == "reflex-end": extra.append(f"reflex {e['hits']}/8")
    # time per task: from its page's first open to its code
    opens = {}
    for e in ev:
        if e["ev"] == "open" and e["page"] in NAMES: opens.setdefault(e["page"], e["t"])
    per = []
    for n in NAMES:
        c = next((e["t"] for e in ev if e["ev"] == n + "-code"), None)
        per.append(f"{c - opens[n]:.0f}s" if c and n in opens else ("-" if n not in opens else "x"))
    print(f"{os.path.basename(d)}\t{sum(got.values())}/8\t" + "\t".join(per) + f"\t{len(rows)}\t{sum(1 for x in rows if x[2] != '0')}\t{inside:.0f}\t{t1 - t0:.0f}\t{'; '.join(dict.fromkeys(extra))}")
