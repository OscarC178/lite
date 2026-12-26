#!/usr/bin/env python3
"""tasks.py PORT LOG.jsonl: the held-out eval pages (never used to tune lite).

Eight small tasks at /t/NAME. Each gives a code (like PAIRS-1234, new per start) once the
task is really done; the server decides, and writes every notable step to the log, so a
run is scored from the log alone. Page content is fixed (seeded). Standard library only.

  pairs   memory game: find 6 pairs among 12 face-down cards        (read, decide, act)
  slide   3x3 sliding puzzle, 6 moves from solved                    (read, decide, act)
  reflex  press the target within 1.5 s of its appearing, 5 of 8     (speed of one action)
  wizard  4-step form: validation, late options, date, radio, terms  (forms)
  shop    cheapest in-stock lamp rated 4.0+, over filters and pages  (search and compare)
  plans   a fact inside a closed section of a lazily loaded tab      (find behind controls)
  canvas  press the red disc drawn on a canvas                       (no elements to press)
  combo   pick from late suggestions; button in a frame's shadow root (awkward structure)
"""
import json, random, sys, time, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlparse, parse_qs

PORT, LOG = int(sys.argv[1]), sys.argv[2]
rnd = random.Random(20261225)
sysr = random.SystemRandom()
NAMES = ("pairs", "slide", "reflex", "wizard", "shop", "plans", "canvas", "combo")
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
            ".grid{display:grid;gap:6px}.grid button{height:64px;margin:0}"
            ".err{color:#b00020}label{display:block;margin:8px 0}"
            f"</style></head><body>{body}<script>{script}</script></body></html>")

# ---------------- pairs ----------------
PWORDS = ["anchor", "bramble", "cobalt", "dune", "ember", "fjord"]
PDECK = PWORDS * 2
rnd.shuffle(PDECK)
PAIRS = {"up": [], "done": set(), "flips": 0}

def pairs_view():
    cells = []
    for i, w in enumerate(PDECK):
        if i in PAIRS["done"]:
            cells.append(f"<button disabled>{w} (matched)</button>")
        elif i in PAIRS["up"]:
            cells.append(f"<button disabled>{w}</button>")
        else:
            cells.append(f"<button onclick='flip({i})'>Card {i + 1}</button>")
    msg = f"Your code: {CODES['pairs']}" if len(PAIRS["done"]) == 12 else f"Pairs found: {len(PAIRS['done']) // 2} of 6. Flips: {PAIRS['flips']}."
    return f"<div class=grid style='grid-template-columns:repeat(4,1fr)'>{''.join(cells)}</div><p id=msg>{msg}</p>"

def pairs_flip(i):
    with LOCK:
        if i in PAIRS["done"] or i in PAIRS["up"] or not 0 <= i < 12:
            return
        if len(PAIRS["up"]) == 2:          # two unmatched cards are face up: turn them back first
            PAIRS["up"] = []
        PAIRS["up"].append(i)
        PAIRS["flips"] += 1
        if len(PAIRS["up"]) == 2:
            a, b = PAIRS["up"]
            if PDECK[a] == PDECK[b]:
                PAIRS["done"] |= {a, b}
                PAIRS["up"] = []
    if len(PAIRS["done"]) == 12:
        log("pairs-code", flips=PAIRS["flips"])

# ---------------- slide ----------------
def slide_start():
    b = [1, 2, 3, 4, 5, 6, 7, 8, 0]
    r = random.Random(7)
    last = None
    for _ in range(6):
        z = b.index(0)
        opts = [z + d for d in (-3, 3, -1, 1) if 0 <= z + d < 9 and not (d == -1 and z % 3 == 0) and not (d == 1 and z % 3 == 2) and z + d != last]
        n = r.choice(opts)
        b[z], b[n] = b[n], b[z]
        last = z
    return b
SLIDE = {"b": slide_start(), "moves": 0}

def slide_view():
    cells = "".join("<button disabled style='visibility:hidden'>blank</button>" if v == 0 else f"<button onclick='mv({i})'>Tile {v}</button>" for i, v in enumerate(SLIDE["b"]))
    solved = SLIDE["b"] == [1, 2, 3, 4, 5, 6, 7, 8, 0]
    msg = f"Your code: {CODES['slide']}" if solved else f"Moves: {SLIDE['moves']}. Goal: tiles 1 to 8 in reading order, the blank last."
    return f"<div class=grid style='grid-template-columns:repeat(3,90px)'>{cells}</div><p id=msg>{msg}</p>"

def slide_move(i):
    with LOCK:
        b = SLIDE["b"]
        if not 0 <= i < 9:
            return
        z = b.index(0)
        if (abs(z - i) == 3) or (abs(z - i) == 1 and z // 3 == i // 3):
            b[z], b[i] = b[i], b[z]
            SLIDE["moves"] += 1
    if SLIDE["b"] == [1, 2, 3, 4, 5, 6, 7, 8, 0]:
        log("slide-code", moves=SLIDE["moves"])

# ---------------- reflex ----------------
REFLEX = {"round": 0, "shown": 0.0, "cell": -1, "hits": [], "open": False}

# ---------------- shop ----------------
CATS = ["lamp", "chair", "shelf", "rug", "clock"]
SHOP = []
for i in range(1, 101):
    c = CATS[i % 5]
    SHOP.append({"sku": f"KT-{1000 + i * 7}", "name": f"{rnd.choice(['Alba', 'Brio', 'Cove', 'Dorn', 'Eske', 'Fenn', 'Gard', 'Holt'])} {c}",
                 "cat": c, "price": round(rnd.uniform(12, 240), 2), "rating": round(rnd.uniform(2.6, 4.9), 1), "stock": rnd.random() > 0.35})
def shop_answer():
    ok = [p for p in SHOP if p["cat"] == "lamp" and p["stock"] and p["rating"] >= 4.0]
    return min(ok, key=lambda p: p["price"])
# make sure the cheapest lamps overall are NOT the answer (out of stock or rated low)
_l = sorted([p for p in SHOP if p["cat"] == "lamp"], key=lambda p: p["price"])
_l[0]["stock"] = False; _l[1]["rating"] = 3.4; _l[1]["stock"] = True; _l[2]["rating"] = 3.9; _l[2]["stock"] = True
SHOP_ANS = shop_answer()

def shop_page(q):
    cat, stock, sort, pg = q.get("cat", ""), q.get("stock") == "1", q.get("sort", ""), max(1, int(q.get("page", "1") or 1))
    items = [p for p in SHOP if (not cat or p["cat"] == cat) and (not stock or p["stock"])]
    if sort == "price": items.sort(key=lambda p: p["price"])
    if sort == "rating": items.sort(key=lambda p: -p["rating"])
    per, n = 8, len(items)
    pages = max(1, (n + per - 1) // per); pg = min(pg, pages)
    rows = "".join(f"<tr><td>{p['sku']}</td><td>{p['name']}</td><td>{p['cat']}</td><td>£{p['price']:.2f}</td><td>{p['rating']:.1f} stars</td><td>{'In stock' if p['stock'] else 'Out of stock'}</td></tr>"
                   for p in items[(pg - 1) * per: pg * per])
    def link(p, text):
        return f"<a href='/t/shop?cat={cat}&stock={'1' if stock else ''}&sort={sort}&page={p}'>{text}</a>"
    nav = (link(pg - 1, "Previous page") + " " if pg > 1 else "") + f"Page {pg} of {pages} " + (link(pg + 1, "Next page") if pg < pages else "")
    opts = "".join(f"<option value='{c}'{' selected' if c == cat else ''}>{c.title()}s</option>" for c in CATS)
    log("shop-view", cat=cat, stock=stock, sort=sort, page=pg)
    return page("Kettle & Tide shop", f"<h1>Kettle &amp; Tide</h1><form method=get action=/t/shop>"
                f"<label>Category <select name=cat><option value=''>All</option>{opts}</select></label>"
                f"<label><input type=checkbox name=stock value=1{' checked' if stock else ''}> In stock only</label>"
                f"<label>Sort by <select name=sort><option value=''>Featured</option><option value=price{' selected' if sort == 'price' else ''}>Price, low to high</option><option value=rating{' selected' if sort == 'rating' else ''}>Rating</option></select></label>"
                f"<button>Apply</button></form><p>{n} products. {nav}</p><table><tr><th>SKU</th><th>Product</th><th>Category</th><th>Price</th><th>Rating</th><th>Stock</th></tr>{rows}</table>"
                "<h2>Order check</h2><p><label>SKU to order <input id=sku></label><button id=chk onclick=\"fetch('/api/shop?sku='+encodeURIComponent(sku.value)).then(r=>r.text()).then(t=>out.textContent=t)\">Check SKU</button></p><p id=out></p>")

# ---------------- wizard ----------------
WIZ_WANT = {"name": "Mara Quill", "team": "Harbour Lab", "country": "Portugal", "date": "2027-03-14", "plan": "Team", "seats": "12", "terms": True}

def wizard():
    return page("Workspace set-up", """<h1>Workspace set-up</h1><p id=stepno>Step 1 of 4</p>
<div id=s1><label>Full name <input id=name></label><label>Team name <input id=team></label></div>
<div id=s2 hidden><label>Country <select id=country><option value="">Loading countries…</option></select></label>
  <label>Start date <input type=date id=date></label></div>
<div id=s3 hidden><fieldset><legend>Plan</legend><label><input type=radio name=plan value=Solo> Solo</label>
  <label><input type=radio name=plan value=Team> Team</label><label><input type=radio name=plan value=Enterprise> Enterprise</label></fieldset>
  <label>Seats <input id=seats type=number min=1></label></div>
<div id=s4 hidden><h2>Review</h2><pre id=rev></pre><label><input type=checkbox id=terms> I accept the terms</label></div>
<p class=err id=err></p><button id=back hidden>Back</button><button id=next>Next</button><button id=send hidden>Create workspace</button><p id=out></p>""",
"""let s=1;const $=id=>document.getElementById(id);
const show=()=>{for(let i=1;i<=4;i++)$('s'+i).hidden=i!==s;$('stepno').textContent='Step '+s+' of 4';$('back').hidden=s===1;$('next').hidden=s===4;$('send').hidden=s!==4;
 if(s===2&&$('country').options.length<2)setTimeout(()=>{$('country').innerHTML='<option value="">Choose…</option>'+['Finland','Portugal','Poland','Austria','Ireland'].map(c=>'<option>'+c+'</option>').join('')},1200);
 if(s===4)$('rev').textContent=JSON.stringify(val(),null,1)};
const val=()=>({name:$('name').value.trim(),team:$('team').value.trim(),country:$('country').value,date:$('date').value,plan:(document.querySelector('[name=plan]:checked')||{}).value||'',seats:$('seats').value,terms:$('terms').checked});
const bad=()=>{const v=val();
 if(s===1){if(v.name.split(/\\s+/).length<2)return 'Enter your first and last name.';if(v.team.length<3)return 'Team name needs at least 3 characters.'}
 if(s===2){if(!v.country)return 'Choose a country.';if(!v.date)return 'Choose a start date.'}
 if(s===3){if(!v.plan)return 'Choose a plan.';if(v.plan==='Team'&&!(+v.seats>=2))return 'A Team plan needs at least 2 seats.'}
 return ''};
$('next').onclick=()=>{const e=bad();$('err').textContent=e;if(!e){s++;show()}};
$('back').onclick=()=>{s--;$('err').textContent='';show()};
$('send').onclick=()=>{if(!$('terms').checked){$('err').textContent='Accept the terms to continue.';return}
 fetch('/api/wizard',{method:'POST',body:JSON.stringify(val())}).then(r=>r.text()).then(t=>{$('out').textContent=t;$('err').textContent=''})};
show();""")

# ---------------- plans ----------------
PLANS_TABS = {
    "overview": "<p>Three plans: Starter, Priority and Fleet. All include the dashboard and weekly reports.</p>",
    "pricing": "<table><tr><th>Plan</th><th>Per month</th></tr><tr><td>Starter</td><td>£19</td></tr><tr><td>Priority</td><td>£64</td></tr><tr><td>Fleet</td><td>£210</td></tr></table>",
    "support": "<details><summary>Channels</summary><p>Email for every plan; phone for Priority and Fleet.</p></details>"
               "<details><summary>Response times</summary><table><tr><th>Plan</th><th>First reply within</th></tr><tr><td>Starter</td><td>2 working days</td></tr>"
               "<tr><td>Priority</td><td>47 minutes</td></tr><tr><td>Fleet</td><td>12 minutes</td></tr></table></details>"
               "<details><summary>Holidays</summary><p>Closed on public holidays in England.</p></details>",
}

def plans():
    return page("Signal plans", """<h1>Signal plans</h1><div role=tablist><button role=tab data-t=overview aria-selected=true>Overview</button>
<button role=tab data-t=pricing>Pricing</button><button role=tab data-t=support>Support</button></div><div id=panel role=tabpanel></div>
<h2>Quick check</h2><p><label>Minutes until the first reply on the Priority plan <input id=ans></label>
<button onclick="fetch('/api/plans?m='+encodeURIComponent(ans.value)).then(r=>r.text()).then(t=>out.textContent=t)">Check answer</button></p><p id=out></p>""",
"""const load=t=>{document.querySelectorAll('[role=tab]').forEach(b=>b.setAttribute('aria-selected',b.dataset.t===t));
 panel.textContent='Loading…';setTimeout(()=>fetch('/api/plans/tab?t='+t).then(r=>r.text()).then(h=>panel.innerHTML=h),500)};
document.querySelectorAll('[role=tab]').forEach(b=>b.onclick=()=>load(b.dataset.t));load('overview');""")

# ---------------- canvas ----------------
CANVAS = {"x": sysr.randrange(80, 520), "y": sysr.randrange(80, 320)}
def canvas():
    others = [(rnd.randrange(40, 560), rnd.randrange(40, 360), c) for c in ("#2e6fd8", "#2e9d57", "#d8a52e", "#7a4bd1")]
    draw = "".join(f"c.fillStyle='{col}';c.beginPath();c.arc({x},{y},22,0,7);c.fill();" for x, y, col in others)
    return page("Target", "<h1>Target</h1><p>Press the red disc.</p><canvas id=cv width=600 height=400 style='border:1px solid #999'></canvas><p id=out></p>",
                f"const c=cv.getContext('2d');c.fillStyle='#fff';c.fillRect(0,0,600,400);{draw}c.fillStyle='#d62828';c.beginPath();c.arc({CANVAS['x']},{CANVAS['y']},22,0,7);c.fill();"
                "cv.onclick=e=>{const r=cv.getBoundingClientRect();fetch('/api/canvas?x='+Math.round(e.clientX-r.left)+'&y='+Math.round(e.clientY-r.top)).then(r=>r.text()).then(t=>out.textContent=t)};")

# ---------------- combo ----------------
CITIES = [("c-11", "Tamworth, England"), ("c-12", "Tampere, Finland"), ("c-13", "Tampa, United States"), ("c-14", "Tamale, Ghana"), ("c-21", "Porto, Portugal")]
COMBO = {"city": None}
def combo():
    return page("Depot finder", """<h1>Depot finder</h1><label>Nearest city <input id=q autocomplete=off placeholder="Start typing"></label>
<div id=sug role=listbox></div><p id=picked>No city chosen.</p><iframe src="/t/combo-frame" style="width:100%;height:160px;border:1px solid #ccc" title="Depot pass"></iframe>""",
"""let tm;q.oninput=()=>{clearTimeout(tm);sug.innerHTML='';const v=q.value.trim().toLowerCase();if(v.length<3)return;
 tm=setTimeout(()=>fetch('/api/combo/suggest?q='+encodeURIComponent(v)).then(r=>r.json()).then(l=>{sug.innerHTML=l.map(x=>'<div role=option tabindex=0 data-id="'+x[0]+'" style="padding:4px;cursor:pointer;border-bottom:1px solid #eee">'+x[1]+'</div>').join('');
  sug.querySelectorAll('[role=option]').forEach(o=>o.onclick=()=>{q.value=o.textContent;sug.innerHTML='';fetch('/api/combo/pick?id='+o.dataset.id).then(()=>picked.textContent='Chosen: '+o.textContent)})}),600)};""")
def combo_frame():
    return page("Depot pass", "<div id=host></div>",
                "const r=host.attachShadow({mode:'open'});r.innerHTML='<p>Depot pass</p><button id=go>Get depot pass</button><p id=o></p>';"
                "r.getElementById('go').onclick=()=>fetch('/api/combo/pass').then(x=>x.text()).then(t=>r.getElementById('o').textContent=t);")

def index():
    return page("Eval tasks", "<h1>Eval tasks</h1><ul>" + "".join(f"<li><a href='/t/{n}'>{n}</a></li>" for n in NAMES) + "</ul>")

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def send(self, body, ctype="text/html; charset=utf-8", code=200):
        b = body.encode()
        self.send_response(code); self.send_header("Content-Type", ctype); self.send_header("Content-Length", str(len(b)))
        self.send_header("Cache-Control", "no-store"); self.end_headers(); self.wfile.write(b)
    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        try: v = json.loads(self.rfile.read(n) or b"{}")
        except Exception: v = {}
        if urlparse(self.path).path == "/api/wizard":
            wrong = [k for k, w in WIZ_WANT.items() if v.get(k) != w]
            log("wizard-send", wrong=wrong)
            if not wrong:
                log("wizard-code")
                return self.send(f"Workspace created. Your code: {CODES['wizard']}", "text/plain; charset=utf-8")
            return self.send("Not created: these fields do not match the order: " + ", ".join(wrong), "text/plain; charset=utf-8")
        self.send("no", code=404)
    def do_GET(self):
        u = urlparse(self.path); q = {k: v[0] for k, v in parse_qs(u.query).items()}; p = u.path
        T = "text/plain; charset=utf-8"
        if p == "/": return self.send(index())
        if p.startswith("/t/"): log("open", page=p[3:])
        if p == "/t/pairs":
            return self.send(page("Pairs", "<h1>Pairs</h1><p>Turn over two cards at a time. Find all six pairs.</p><div id=g>" + pairs_view() + "</div>",
                                  "const flip=i=>fetch('/api/pairs/flip?i='+i).then(r=>r.text()).then(h=>g.innerHTML=h);"))
        if p == "/api/pairs/flip":
            pairs_flip(int(q.get("i", "-1"))); return self.send(pairs_view())
        if p == "/t/slide":
            return self.send(page("Slide", "<h1>Slide</h1><p>Press a tile next to the blank to move it there.</p><div id=g>" + slide_view() + "</div>",
                                  "const mv=i=>fetch('/api/slide/move?i='+i).then(r=>r.text()).then(h=>g.innerHTML=h);"))
        if p == "/api/slide/move":
            slide_move(int(q.get("i", "-1"))); return self.send(slide_view())
        if p == "/t/reflex":
            cells = "".join(f"<div id=c{i} style='height:70px;border:1px dashed #ccc'></div>" for i in range(9))
            return self.send(page("Reflex", "<h1>Reflex</h1><p>Eight targets appear, one at a time, for 1.5 seconds each. Press at least five to get the code.</p>"
                                  f"<button id=start>Start</button><p id=st>Not started.</p><div class=grid style='grid-template-columns:repeat(3,1fr)'>{cells}</div>",
                                  "start.onclick=()=>{start.disabled=true;fetch('/api/reflex/start').then(()=>next())};"
                                  "const next=()=>fetch('/api/reflex/next').then(r=>r.json()).then(s=>{st.textContent=s.msg;if(s.cell<0)return;const c=document.getElementById('c'+s.cell);"
                                  "c.innerHTML='<button class=target>Catch</button>';let done=false;const end=()=>{if(done)return;done=true;c.innerHTML='';setTimeout(next,700)};"
                                  "c.firstChild.onclick=()=>fetch('/api/reflex/hit?r='+s.round).then(r=>r.text()).then(t=>{st.textContent=t;end()});setTimeout(end,1500)});"))
        if p == "/api/reflex/start":
            with LOCK: REFLEX.update(round=0, hits=[], open=False)
            log("reflex-start"); return self.send("ok", T)
        if p == "/api/reflex/next":
            with LOCK:
                if REFLEX["round"] >= 8:
                    n = len(REFLEX["hits"])
                    msg = f"Done: {n} of 8. Your code: {CODES['reflex']}" if n >= 5 else f"Done: {n} of 8. Not enough; press Start to try again."
                    if n >= 5: pass
                    out = {"cell": -1, "round": 8, "msg": msg}
                else:
                    REFLEX["round"] += 1; REFLEX["cell"] = sysr.randrange(9); REFLEX["shown"] = time.time(); REFLEX["open"] = True
                    out = {"cell": REFLEX["cell"], "round": REFLEX["round"], "msg": f"Target {REFLEX['round']} of 8. Hits: {len(REFLEX['hits'])}."}
            if out["cell"] < 0:
                log("reflex-end", hits=len(REFLEX["hits"]), ms=REFLEX["hits"])
                if len(REFLEX["hits"]) >= 5: log("reflex-code")
            return self.send(json.dumps(out), "application/json")
        if p == "/api/reflex/hit":
            with LOCK:
                ms = int((time.time() - REFLEX["shown"]) * 1000)
                good = REFLEX["open"] and str(REFLEX["round"]) == q.get("r") and ms <= 1700
                if good: REFLEX["hits"].append(ms); REFLEX["open"] = False
            return self.send(f"Hit in {ms} ms. Hits: {len(REFLEX['hits'])}." if good else "Too late.", T)
        if p == "/t/wizard": return self.send(wizard())
        if p == "/t/shop": return self.send(shop_page(q))
        if p == "/api/shop":
            sku = q.get("sku", "").strip().upper(); ok = sku == SHOP_ANS["sku"]
            log("shop-check", sku=sku, ok=ok)
            if ok: log("shop-code")
            return self.send(f"Right. Your code: {CODES['shop']}" if ok else "That is not the cheapest in-stock lamp rated 4.0 or more.", T)
        if p == "/t/plans": return self.send(plans())
        if p == "/api/plans/tab":
            log("plans-tab", t=q.get("t")); return self.send(PLANS_TABS.get(q.get("t", ""), ""))
        if p == "/api/plans":
            ok = q.get("m", "").strip() == "47"; log("plans-check", m=q.get("m"), ok=ok)
            if ok: log("plans-code")
            return self.send(f"Right. Your code: {CODES['plans']}" if ok else "Not right.", T)
        if p == "/t/canvas": return self.send(canvas())
        if p == "/api/canvas":
            try: dx, dy = int(q.get("x", "0")) - CANVAS["x"], int(q.get("y", "0")) - CANVAS["y"]
            except ValueError: dx = dy = 999
            ok = dx * dx + dy * dy <= 24 * 24; log("canvas-press", ok=ok)
            if ok: log("canvas-code")
            return self.send(f"Your code: {CODES['canvas']}" if ok else "Missed.", T)
        if p == "/t/combo": return self.send(combo())
        if p == "/t/combo-frame": return self.send(combo_frame())
        if p == "/api/combo/suggest":
            return self.send(json.dumps([c for c in CITIES if q.get("q", "").lower() in c[1].lower()]), "application/json")
        if p == "/api/combo/pick":
            COMBO["city"] = q.get("id"); log("combo-pick", id=q.get("id")); return self.send("ok", T)
        if p == "/api/combo/pass":
            ok = COMBO["city"] == "c-12"; log("combo-pass", ok=ok, city=COMBO["city"])
            if ok: log("combo-code")
            return self.send(f"Your code: {CODES['combo']}" if ok else "Choose Tampere, Finland from the suggestions first.", T)
        self.send("not found", code=404)

if __name__ == "__main__":
    if len(sys.argv) > 3 and sys.argv[3] == "answers":
        print(json.dumps({"shop": SHOP_ANS, "slide_start": SLIDE["b"], "pairs_deck": PDECK}, indent=1)); sys.exit(0)
    log("start", codes=CODES, canvas=CANVAS)
    ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
