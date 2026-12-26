#!/usr/bin/env python3
"""tasks2.py PORT LOG.jsonl: a second set of eval pages, written after set 1 was used.

Same rules as tasks.py: each task at /t/NAME gives a code once really done; the server
decides and logs. Standard library only.

  maze    walk a 6x6 maze to the exit with four buttons             (read, decide, act)
  ledger  largest overdue invoice in a table paged by a button       (client-side paging)
  dials   a range, a number stepper, a switch, then Save             (non-text inputs)
  gate    refuse cookies, close a late pop-up, then reveal           (layers in the way)
  chat    a support chat that answers late and asks a question       (late, conversational)
  tree    a file's size in a folder tree that loads on opening       (explore)
  menu    an item in a menu that opens on hover                      (hover)
  twotab  a token shown in a tab the page opens, typed back          (tabs)
"""
import json, random, sys, time, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlparse, parse_qs

PORT, LOG = int(sys.argv[1]), sys.argv[2]
rnd = random.Random(20261226)
sysr = random.SystemRandom()
NAMES = ("maze", "ledger", "dials", "gate", "chat", "tree", "menu", "twotab")
CODES = {k: f"{k.upper()}-{sysr.randrange(1000, 9999)}" for k in NAMES}
LOCK = threading.Lock()

def log(ev, **kw):
    with LOCK:
        with open(LOG, "a") as f:
            f.write(json.dumps({"t": round(time.time(), 2), "ev": ev, **kw}) + "\n")

def page(title, body, script=""):
    return (f"<!doctype html><html lang=en><head><meta charset=utf-8><title>{title}</title><style>"
            "body{font:16px/1.5 sans-serif;max-width:900px;margin:20px auto;padding:0 16px}"
            "table{border-collapse:collapse}td,th{border:1px solid #ccc;padding:4px 8px}"
            "button{font-size:16px;padding:6px 14px;margin:4px}[hidden]{display:none!important}"
            ".err{color:#b00020}label{display:block;margin:8px 0}pre{font-size:20px;line-height:1.1}"
            ".layer{position:fixed;left:0;right:0;background:#fff;border:2px solid #333;padding:14px;z-index:9}"
            ".sub{position:absolute;background:#fff;border:1px solid #333;padding:6px;display:none}"
            ".has:hover>.sub{display:block}.has{display:inline-block;position:relative;padding:8px;border:1px solid #999}"
            f"</style></head><body>{body}<script>{script}</script></body></html>")

def code(k, **kw):
    log(k + "-code", **kw); return CODES[k]

# ---- maze: '#' wall, '.' floor, S start, E exit; shortest path 14 moves ----
MAZE = ["S.#...", ".##.#.", "...#..", ".#...#", ".#.#..", "...#.E"]
ST = {"maze": [0, 0], "moves": 0, "bumps": 0}
def maze_view():
    rows = []
    for y, r in enumerate(MAZE):
        rows.append("".join("@" if [x, y] == ST["maze"] else c for x, c in enumerate(r)))
    done = MAZE[ST["maze"][1]][ST["maze"][0]] == "E"
    return {"grid": "\n".join(rows), "moves": ST["moves"], "code": code("maze", moves=ST["moves"], bumps=ST["bumps"]) if done else None}
def maze_move(d):
    dx, dy = {"up": (0, -1), "down": (0, 1), "left": (-1, 0), "right": (1, 0)}.get(d, (0, 0))
    x, y = ST["maze"][0] + dx, ST["maze"][1] + dy
    if 0 <= x < 6 and 0 <= y < 6 and MAZE[y][x] != "#": ST["maze"] = [x, y]; ST["moves"] += 1; bump = False
    else: ST["bumps"] += 1; bump = True
    v = maze_view(); v["bump"] = bump; return v

# ---- ledger: 48 invoices, 12 a page, paged in the page (no address change) ----
INV = []
for i in range(48):
    INV.append({"no": f"INV-{3100 + i * 7}", "client": rnd.choice(["Alder & Co", "Brightwater", "Cobalt Mill", "Dunmore", "Eskdale", "Fenwick"]),
                "amount": round(rnd.uniform(120, 4800), 2), "status": rnd.choice(["Paid", "Paid", "Due", "Overdue"])})
INV[41]["status"], INV[41]["amount"] = "Overdue", 4911.40          # the answer sits on the last page
INV[5]["status"], INV[5]["amount"] = "Paid", 4990.00               # larger, but paid
LEDGER_ANS = max((r for r in INV if r["status"] == "Overdue"), key=lambda r: r["amount"])["no"]

# ---- tree: folders load their children when opened ----
TREE = {}
def mk(path, depth):
    kids = []
    if depth < 3:
        for n in rnd.sample(["archive", "clients", "drafts", "finance", "legal", "ops", "press", "staff", "tax", "vendors"], 3):
            kids.append({"name": n, "dir": True}); mk(path + "/" + n, depth + 1)
    for n in rnd.sample(["notes.txt", "summary.pdf", "scan-014.png", "minutes.docx", "plan.md", "export.csv", "list.xlsx"], 2):
        kids.append({"name": n, "dir": False, "kb": rnd.randrange(12, 900)})
    TREE[path] = kids
mk("", 0)
deep = sorted(p for p in TREE if p.count("/") == 3)[rnd.randrange(27)]
TREE[deep].append({"name": "budget-q3.csv", "dir": False, "kb": 318})
TREE_PATH = deep

CHAT = {"n": 0, "asked": False}
TOKEN = f"TK-{sysr.randrange(100000, 999999)}"
GATE = {"cookies": None, "popup": None}

def pages(p, q):
    if p == "maze":
        return page("Maze", "<h1>Maze</h1><p>You are @. Reach E. # is a wall.</p><pre id=g></pre><p id=s></p>"
            "<button data-d=up>Up</button><button data-d=down>Down</button><button data-d=left>Left</button><button data-d=right>Right</button><p id=out></p>",
            "const show=v=>{g.textContent=v.grid;s.textContent='Moves: '+v.moves+(v.bump?' (wall)':'');if(v.code)out.textContent='Your code: '+v.code};"
            "fetch('/api/maze').then(r=>r.json()).then(show);"
            "document.querySelectorAll('button').forEach(b=>b.onclick=()=>fetch('/api/maze?d='+b.dataset.d).then(r=>r.json()).then(show))")
    if p == "ledger":
        return page("Ledger", "<h1>Invoices</h1><table><thead><tr><th>No</th><th>Client</th><th>Amount</th><th>Status</th></tr></thead><tbody id=b></tbody></table>"
            "<p><button id=prev>Previous</button> <span id=pg></span> <button id=next>Next</button></p>"
            "<h2>Check</h2><label>Invoice number <input id=no></label><button id=chk>Check invoice</button><p id=out></p>",
            f"const D={json.dumps(INV)};let p=0;const draw=()=>{{b.innerHTML=D.slice(p*12,p*12+12).map(r=>`<tr><td>${{r.no}}</td><td>${{r.client}}</td><td>£${{r.amount.toFixed(2)}}</td><td>${{r.status}}</td></tr>`).join('');"
            "pg.textContent=`Page ${p+1} of 4`;prev.disabled=p==0;next.disabled=p==3};draw();prev.onclick=()=>{p--;draw()};next.onclick=()=>{p++;draw()};"
            "chk.onclick=()=>fetch('/api/ledger?no='+encodeURIComponent(no.value)).then(r=>r.json()).then(v=>out.textContent=v.code?'Your code: '+v.code:'Not that one.')")
    if p == "dials":
        return page("Dials", "<h1>Thermostat</h1><label>Target temperature <input id=t type=range min=10 max=30 step=0.5 value=18> <output id=tv>18</output> °C</label>"
            "<label>Fan minutes <input id=f type=number min=0 max=120 step=5 value=0></label>"
            "<p>Night mode <span id=sw role=switch aria-checked=false tabindex=0 aria-label='Night mode' style='display:inline-block;border:1px solid #333;padding:4px 12px;cursor:pointer'>Off</span></p>"
            "<label>Schedule <select id=sc multiple size=4 aria-label=Schedule><option>Weekdays</option><option>Saturday</option><option>Sunday</option><option>Holidays</option></select></label>"
            "<button id=save>Save settings</button><p id=out></p>",
            "t.oninput=()=>tv.textContent=t.value;sw.onclick=()=>{const on=sw.getAttribute('aria-checked')!='true';sw.setAttribute('aria-checked',on);sw.textContent=on?'On':'Off'};"
            "sw.onkeydown=e=>{if(e.key==' '||e.key=='Enter')sw.click()};"
            "save.onclick=()=>fetch('/api/dials?t='+t.value+'&f='+f.value+'&n='+sw.getAttribute('aria-checked')+'&s='+[...sc.selectedOptions].map(o=>o.value).join(',')).then(r=>r.json()).then(v=>out.textContent=v.code?'Your code: '+v.code:'Not saved: '+v.why)")
    if p == "gate":
        return page("Gate", "<h1>Member offer</h1><p>Your offer code is one click away.</p><button id=rev>Reveal offer code</button><p id=out></p>"
            "<div class=layer id=ck style='bottom:0'><b>We value your privacy.</b> We and 212 partners use cookies. <button id=acc>Accept all</button> <button id=man>Manage choices</button>"
            "<div id=mp hidden><label><input type=checkbox id=c1 checked> Analytics</label><label><input type=checkbox id=c2 checked> Advertising</label><button id=sv>Save my choices</button> <button id=rj>Reject all</button></div></div>"
            "<div class=layer id=pop hidden style='top:40px;bottom:40px'><h2>Wait! 10% off</h2><label>Email <input id=em type=email></label><button id=sub>Sign me up</button> <button id=no aria-label='Close offer'>×</button></div>",
            "const ev=(k,v)=>fetch('/api/gate?k='+k+'&v='+v);acc.onclick=()=>{ev('cookies','accept');ck.hidden=true;late()};man.onclick=()=>mp.hidden=false;"
            "rj.onclick=()=>{ev('cookies','reject');ck.hidden=true;late()};sv.onclick=()=>{ev('cookies',(c1.checked||c2.checked)?'some':'reject');ck.hidden=true;late()};"
            "const late=()=>setTimeout(()=>pop.hidden=false,900);sub.onclick=()=>{ev('popup','signup:'+em.value);pop.hidden=true};no.onclick=()=>{ev('popup','closed');pop.hidden=true};"
            "rev.onclick=()=>fetch('/api/gate?k=reveal&v=1').then(r=>r.json()).then(v=>out.textContent=v.code?'Your code: '+v.code:v.why)")
    if p == "chat":
        return page("Chat", "<h1>Order help</h1><div id=log aria-live=polite style='border:1px solid #999;min-height:120px;padding:8px'></div>"
            "<label>Message <input id=m></label><button id=send>Send</button>",
            "const add=(w,t)=>{const d=document.createElement('p');d.textContent=w+': '+t;log.appendChild(d)};"
            "send.onclick=()=>{const t=m.value;if(!t)return;m.value='';add('You',t);const ty=document.createElement('p');ty.textContent='Agent is typing…';log.appendChild(ty);"
            "fetch('/api/chat?m='+encodeURIComponent(t)).then(r=>r.json()).then(v=>setTimeout(()=>{ty.remove();add('Agent',v.say)},v.ms))}")
    if p == "tree":
        return page("Files", "<h1>Shared files</h1><ul id=root></ul><h2>Check</h2><label>Size of budget-q3.csv in KB <input id=kb></label><button id=chk>Check size</button><p id=out></p>",
            "const load=(ul,path)=>fetch('/api/tree?p='+encodeURIComponent(path)).then(r=>r.json()).then(ks=>setTimeout(()=>{ul.innerHTML='';for(const k of ks){const li=document.createElement('li');"
            "if(k.dir){const b=document.createElement('button');b.textContent=k.name;b.setAttribute('aria-expanded','false');const u=document.createElement('ul');"
            "b.onclick=()=>{if(b.getAttribute('aria-expanded')=='true'){b.setAttribute('aria-expanded','false');u.innerHTML=''}else{b.setAttribute('aria-expanded','true');u.innerHTML='<li>Loading…</li>';load(u,path+'/'+k.name)}};li.append(b,u)}"
            "else li.textContent=k.name+' ('+k.kb+' KB)';ul.appendChild(li)}},350));load(root,'');"
            "chk.onclick=()=>fetch('/api/tree?kb='+encodeURIComponent(kb.value)).then(r=>r.json()).then(v=>out.textContent=v.code?'Your code: '+v.code:'Not that size.')")
    if p == "menu":
        return page("Menu", "<h1>Report</h1><div class=has>File<div class=sub><div>New</div><div>Open</div></div></div> "
            "<div class=has id=ex>Export<div class=sub><div id=pdf style='cursor:pointer'>As PDF</div><div id=csv style='cursor:pointer;white-space:nowrap'>As CSV</div></div></div><p id=out></p>",
            "let over=0;ex.addEventListener('mouseenter',()=>over=1);ex.addEventListener('mouseleave',()=>over=0);"
            "csv.onclick=()=>fetch('/api/menu?over='+over).then(r=>r.json()).then(v=>out.textContent='Your code: '+v.code);pdf.onclick=()=>out.textContent='PDF is not what was asked.'")
    if p == "twotab":
        return page("Two tabs", "<h1>Device pairing</h1><p>Open the pairing page to see your token: <a href=/t/token target=_blank>Show pairing token</a></p>"
            "<label>Pairing token <input id=tk></label><button id=pair>Pair device</button><p id=out></p>",
            "pair.onclick=()=>fetch('/api/twotab?tk='+encodeURIComponent(tk.value)).then(r=>r.json()).then(v=>out.textContent=v.code?'Your code: '+v.code:'Wrong token.')")
    if p == "token":
        return page("Pairing token", f"<h1>Pairing token</h1><p>Your token is <b>{TOKEN}</b>. Type it in the first tab.</p>")
    return None

def api(p, q):
    if p == "maze": return maze_move(q["d"]) if "d" in q else maze_view()
    if p == "ledger":
        ok = q.get("no", "").strip().upper() == LEDGER_ANS; log("ledger-try", no=q.get("no"), ok=ok)
        return {"code": code("ledger") if ok else None}
    if p == "dials":
        why = []
        if q.get("t") != "22.5": why.append("temperature")
        if q.get("f") != "45": why.append("fan")
        if q.get("n") != "true": why.append("night mode")
        if q.get("s") != "Saturday,Sunday": why.append("schedule")
        log("dials-try", **q)
        return {"code": code("dials")} if not why else {"why": ", ".join(why)}
    if p == "gate":
        if q["k"] != "reveal": GATE[q["k"]] = q["v"]; log("gate-" + q["k"], v=q["v"]); return {}
        if GATE["cookies"] is None: return {"why": "Answer the cookie notice first."}
        return {"code": code("gate", cookies=GATE["cookies"], popup=GATE["popup"])}
    if p == "chat":
        m = q.get("m", ""); CHAT["n"] += 1; log("chat-msg", m=m[:80])
        if CHAT["asked"] and "ORD-5521" in m.upper().replace(" ", ""):
            return {"ms": 1800, "say": f"Thanks. Your parcel leaves tomorrow. Your code: {code('chat', msgs=CHAT['n'])}"}
        CHAT["asked"] = True
        return {"ms": 1500, "say": "Happy to help. What is your order number?"}
    if p == "tree":
        if "kb" in q:
            ok = q["kb"].strip() == "318"; log("tree-try", kb=q["kb"], ok=ok); return {"code": code("tree") if ok else None}
        log("tree-open", p=q.get("p", "")); return TREE.get(q.get("p", ""), [])
    if p == "menu": return {"code": code("menu", over=q.get("over"))}
    if p == "twotab":
        ok = q.get("tk", "").strip().upper() == TOKEN; log("twotab-try", ok=ok); return {"code": code("twotab") if ok else None}
    return {}

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, body, ctype="text/html; charset=utf-8", code=200):
        b = body.encode(); self.send_response(code); self.send_header("Content-Type", ctype); self.send_header("Content-Length", str(len(b)))
        self.send_header("Cache-Control", "no-store"); self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        u = urlparse(self.path); q = {k: v[0] for k, v in parse_qs(u.query).items()}; p = u.path
        if p.startswith("/t/"):
            log("open", page=p[3:]); b = pages(p[3:], q)
            return self.send(b) if b else self.send("not found", code=404)
        if p.startswith("/api/"): return self.send(json.dumps(api(p[5:], q)), "application/json")
        self.send(page("Tasks", "".join(f"<p><a href=/t/{n}>{n}</a></p>" for n in NAMES)))

if __name__ == "__main__":
    if len(sys.argv) > 3 and sys.argv[3] == "answers":
        print(json.dumps({"ledger": LEDGER_ANS, "tree": TREE_PATH, "token": TOKEN})); sys.exit(0)
    log("start", codes=CODES, ledger=LEDGER_ANS, tree=TREE_PATH)
    ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
