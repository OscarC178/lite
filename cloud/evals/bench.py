#!/usr/bin/env python3
"""bench.py LITECTL [LABEL]: time lite's own commands on local pages, no model.
A small page (40 elements) and a large one (about 6,000 elements). Each command is
run N times; the median wall-clock in ms is printed. Run under cloud/run-headless.sh.
Compare two builds by running it once with each litectl."""
import http.server, json, os, statistics, subprocess, sys, tempfile, threading, time

L = sys.argv[1]; LABEL = sys.argv[2] if len(sys.argv) > 2 else os.path.basename(os.path.dirname(L))
d = tempfile.mkdtemp(prefix="bench-")
small = """<!doctype html><title>Small</title><h1>Small page</h1>
<p id=out>none</p><button id=noop>Do nothing</button>
<button id=say onclick="document.getElementById('out').textContent='said '+(++n)">Say</button>
<label>Name <input id=name></label><script>var n=0</script>""" + "".join(f"<p>Line {i} of plain text.</p>" for i in range(30))
rows = "".join(f"<tr class='row r{i%7}'><td>{i}</td><td><a href='#i{i}'>Item {i}</a></td><td><span class=tag>t{i%13}</span></td><td><button data-i={i}>Pick {i}</button></td></tr>" for i in range(1000))
big = f"""<!doctype html><title>Big</title><style>.row:nth-child(odd){{background:#eee}} .tag::after{{content:" tag"}}</style><h1>Big page</h1>
<p id=out>none</p><button id=noop>Do nothing</button>
<button id=say onclick="document.getElementById('out').textContent='said '+(++n)">Say</button>
<label>Name <input id=name></label><script>var n=0</script><table>{rows}</table>"""
open(f"{d}/small.html", "w").write(small); open(f"{d}/big.html", "w").write(big)
class H(http.server.SimpleHTTPRequestHandler):
    def __init__(s, *a, **k): super().__init__(*a, directory=d, **k)
    def log_message(s, *a): pass
srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H); port = srv.server_address[1]
threading.Thread(target=srv.serve_forever, daemon=True).start()
env = dict(os.environ, LITE_SESSION="bench", LITE_RUNTIME_DIR=f"{d}/rt", LITE_PROFILE=f"{d}/prof")
os.makedirs(f"{d}/rt", exist_ok=True)
failed = []
def run(*a):
    t = time.time(); p = subprocess.run([L, *a], env=env, capture_output=True, text=True, timeout=90)
    # A command that fails is quick, so its time would pass for a good one.
    if p.returncode != 0 and a[0] != "quit": failed.append(" ".join(a)[:60] + ": " + (p.stdout + p.stderr).strip().split("\n")[0][:120])
    return (time.time() - t) * 1000, p.stdout
def med(n, *a):
    xs = []
    for _ in range(n): xs.append(run(*a)[0])
    return round(statistics.median(xs))
run("open", f"http://127.0.0.1:{port}/small.html"); time.sleep(1)
res = {}
for page in ("small", "big"):
    u = f"http://127.0.0.1:{port}/{page}.html"
    res[f"{page} look"] = med(5, "look", u)
    res[f"{page} snapshot"] = med(5, "snapshot")
    res[f"{page} read"] = med(5, "read")
    res[f"{page} find"] = med(5, "find", "Do nothing")
    res[f"{page} query"] = med(5, "query", "button")
    res[f"{page} click no-op"] = med(9, "click", "css:#noop")
    res[f"{page} click change"] = med(9, "click", "css:#say")
    res[f"{page} fill"] = med(9, "fill", "css:#name", "Ada") if "css" in run("fill", "css:#name", "x")[1] or True else 0
    res[f"{page} steps x5"] = med(3, "steps", "click css:#say", "click css:#say", "click css:#say", "click css:#say", "click css:#say")
run("quit")
print(json.dumps({"label": LABEL, "ms": res}))
if failed:
    print(f"bench: {len(failed)} commands failed, so the times above are not to be used:"); print("\n".join(sorted(set(failed))[:10])); sys.exit(1)
