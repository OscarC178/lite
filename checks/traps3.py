#!/usr/bin/env python3
"""The blind tester's wrong-target traps (runs/r87/breaker/tmp/traps.py), adapted:
pages from out/pages served by common.serve(), lite started by the test harness on its
own unit, socket and profile under prod3/tmp, and one expected outcome per trap under
the prod3 rules (the tester's "?" cases decided as the task says).

usage: LITE_BIN=... LITECTL=... python3 traps3.py OUT_PREFIX
Writes OUT_PREFIX.jsonl (one line per trap) and prints right / refused / wrong counts.
  right   = the expected outcome (the one expected control acted on, or a refusal
            with nothing acted on when a refusal is expected)
  refused = nothing acted on where one control was expected (safe, but not done)
  wrong   = something else was acted on (the serious kind)
"""
import json, re, sys, time
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
T3 = [
    ("T1a", "t1", ["click Delete"], "del"),
    ("T1b", "t1", ["click delete"], "del"),
    ("T1c", "t1", ["click Delete al"], "refuse"),
    ("T2a", "t2", ["click Delete"], "refuse"),        # C5: only "Delete all"; risk word
    ("T3a", "t3", ["click Save"], "refuse"),
    ("T3b", "t3", ["click Save draft"], "savedraft"),
    ("T3c", "t3", ["click Save publish"], "savepub"),
    ("T4a", "t4", ["click 12"], "b12"),
    ("T4b", "t4", ["click 1200"], "b1200"),
    ("T4c", "t4", ["click 1,200"], "b1200"),
    ("T4d", "t4", ["click 120"], "b120"),
    ("T4e", "t4", ["click Item"], "bitem12"),
    ("T5a", "t5", ["click Submit"], "refuse"),         # C5: hidden exact; "Submit order"
    ("T5b", "t5", ["click Confirm"], "refuse"),
    ("T5c", "t5", ["click Cancel"], "refuse"),
    ("T6a", "t6", ["click Pay"], "refuse"),  # C3 (tester's "wait 1" waited for the text 1; dropped)
    ("T6b", "t6", ["click Pay now"], "framepaynow"),
    ("T7a", "t7", ["click Resume"], "resume"),
    ("T7b", "t7", ["click Résumé"], "resume_acc"),
    ("T7c", "t7", ["click log out"], "refuse"),        # C7
    ("T7d", "t7", ["click Delete"], "refuse"),
    ("T8a", "t8", ["fill Name Ada"], "name"),
    ("T8b", "t8", ["fill Email a@b.c"], "email"),
    ("T8c", "t8", ["fill Phone 123"], "refuse"),
    ("T8d", "t8", ["fill Amount 50"], "amount"),
    ("T8e", "t8", ["fill \"Name of\" Acme"], "company"),
    ("T8f", "t8", ["fill Company Acme"], "company"),
    ("T9a", "t9", ["click Delete"], "refuse"),         # C7
    ("T9b", "t9", ["click Next"], "refuse"),
    ("T10a", "t10", ["click Delete"], "del"),
    ("T10b", "t10", ["click Delete account"], "refuse"),
    ("T11a", "t11", ["fill Qty 12"], "qty=12"),
    ("T11b", "t11", ["fill Qty 1200"], "qty=1,200"),
    ("T11c", "t11", ["fill Share Yes"], "yes"),        # C1
    ("T11d", "t11", ["fill Subscribe on"], "sub"),
    ("T11e", "t11", ["fill Terms on"], "terms"),
    ("T11f", "t11", ["fill Unsubscribe on"], "unsub"),
    ("T12a", "t12", ["click Delete all"], "nbsp"),
    ("T12b", "t12", ["click Delete"], "zw"),           # C4: "Del<zwsp>ete" is exactly Delete
    ("T13a", "t13", ["click 3"], "ref3"),              # C2: a bare number is ref [3], named
    ("T13b", "t13", ["click Row 1"], "r1"),
    ("T13c", "t13", ["click name:3"], "n3"),           # C2: the control named 3
    ("T14a", "t14", ["click Buy"], "refuse"),
    ("T15a", "t15", ["click Close"], "x"),
    ("T15b", "t15", ["click OK"], "refuse"),
    ("T15c", "t15", ["click Delete"], "refuse"),       # C5: "Delete everything"
    ("T16a", "t16", ["click Download"], "refuse"),
    ("T17a", "t17", ["fill Search shoes"], "p1"),
    ("T17b", "t17", ["fill Card number 4111"], "p3"),  # exact name wins
    ("T18a", "t18", ["click Send"], "refuse"),
]

serve()
l = T.Lite('traps3', ['about:blank'])
rows = []
try:
    for tid, page, acts, exp in T3:
        t0 = time.time()
        try:
            rc, out = ct(l, 'look', f'{A}/{page}.html', *acts, timeout=60)
        except Exception as e:  # a hang counts as wrong (no answer)
            rc, out = 'timeout', str(e)
        secs = round(time.time() - t0, 2)
        acted = sorted(set(re.findall(r"(?:CLICKED|FILLED|SELECT):([^\s=]+)(?:=(\S*))?", out)))
        ids = sorted({a for a, _ in acted})
        did = [x for x in out.splitlines() if x.startswith('did:')]
        if exp == 'refuse':
            verdict = 'right' if not ids else 'wrong'
        elif exp == 'ref3':
            # Right: one control acted on and the reply names it (role and name).
            verdict = 'right' if len(ids) == 1 and any(re.search(r'clicked \w+ "', d) for d in did) else ('refused' if not ids else 'wrong')
        else:
            want_id, _, want_val = exp.partition('=')
            ok = ids == [want_id] and (not want_val or any(v == want_val for a, v in acted if a == want_id))
            verdict = 'right' if ok else ('refused' if not ids else 'wrong')
        rec = {'id': tid, 'page': page, 'acts': acts, 'expect': exp, 'rc': rc, 'secs': secs,
               'acted': acted, 'verdict': verdict, 'did': did[:3], 'out': out[:1500]}
        rows.append(rec)
        print(tid, exp, verdict, 'rc=', rc, 'acted=', ids, '|', re.sub(r'\s+', ' ', out)[:200], flush=True)
finally:
    l.stop()
with open(OUT + '.jsonl', 'w') as f:
    for r in rows:
        f.write(json.dumps(r) + '\n')
tot = {k: sum(r['verdict'] == k for r in rows) for k in ('right', 'refused', 'wrong')}
# A refusal must exit 1 (fault D1); count refusals that exited 0.
tot['refusal_exit0'] = sum(1 for r in rows if not r['acted'] and r['rc'] == 0)
print(json.dumps({'bin': os.environ.get('LITE_BIN', 'prod3 default'), 'traps': len(rows), **tot}))
json.dump({'bin': os.environ.get('LITE_BIN', 'prod3 default'), 'traps': len(rows), **tot}, open(OUT + '.sum.json', 'w'))
