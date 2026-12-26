#!/usr/bin/env python3
"""crash.py FILE.ips: a macOS crash report in a few lines (reason and the crashed thread)."""
import json, sys
t = open(sys.argv[1], errors="replace").read()
head, body = t.split("\n", 1)
b = json.loads(body)
print("==", b.get("procName"), b.get("captureTime"), b.get("exception"), b.get("termination"), str(b.get("asi"))[:600])
im = b.get("usedImages", [])
for th in b.get("threads", []):
    if th.get("triggered"):
        for f in th["frames"][:28]:
            print("  ", im[f["imageIndex"]].get("name"), f.get("symbol") or hex(f["imageOffset"]))
