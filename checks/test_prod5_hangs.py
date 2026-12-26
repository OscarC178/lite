#!/usr/bin/env python3
"""prod5 test, fault 4: bounded replies, and a form answer that stops drawing.

A. /p/busy.html: once loaded, its own script keeps the page's main thread busy for
   60 s (as CNN's did for ~26 s). `look` must reply within 35 s (the guide's bound
   is 30 s plus start-up), with the page's text or an error saying the page is busy.
   prod4 waited until the page was free (~60 s). 2 rounds.
B. `mode noscripts` on that busy page replies within 45 s (prod4: the script question
   about typed text waited for the page).
C. A form answer (POST) whose page then hangs for good: after switching away and back,
   lite must neither send the form again (the server counts POSTs) nor stay silent;
   within 30 s of the switch back the tab either draws again, or a reply says it is a
   form answer that stopped drawing and what was done.

usage: LITE_BIN=... LITECTL=... python3 test_prod5_hangs.py OUT.json
Local pages only.
"""
import json, subprocess, sys, time
from common import *  # noqa: F401,F403
import p5srv

OUT = sys.argv[1]
C = Checks('prod5_hangs')
p5srv.serve()
S = p5srv.A
l = T.Lite('p5hang', ['about:blank'])


def run(*a, t=120):
    t0 = time.time()
    try:
        rc, out = ct(l, *a, timeout=t)
    except subprocess.TimeoutExpired:
        rc, out = 'HANG', ''
    return rc, out, time.time() - t0


try:
    # C: the form answer that hangs.
    p5srv.HITS.clear()
    rc, out, dt = run('look', f'{S}/p/form.html', 'click Send')
    form_tab = l.ctl('tabs').get('tabs', [{}])
    cur = [x['id'] for x in form_tab if isinstance(x, dict) and x.get('vis')]
    time.sleep(3)                              # the answer page hangs 1 s after load
    ct(l, 'open', f'{S}/p/plain.html')
    time.sleep(2)
    rc, out, dt = run('tab', cur[0] if cur else 1, t=60)
    replies = [out]
    t0 = time.time()
    good = False
    while time.time() - t0 < 30:
        r2, o2, _ = run('read', t=40)
        replies.append(o2)
        if 'Form answer' in o2 or 'form' in o2.lower() and ('stopped drawing' in o2 or 'sent form' in o2):
            good = True
            break
        time.sleep(3)
    C.check('C: the form was sent once only (no resend on recovery)', p5srv.HITS.count('post') == 1, p5srv.HITS)
    C.check('C: within 30 s the form-answer tab reads again or a reply says what happened to it', good,
            [x[:250] for x in replies][-3:])
    for t in sorted((x['id'] for x in l.ctl('tabs').get('tabs', []) if isinstance(x, dict)), reverse=True)[:-1]:
        l.ctl('close', t)
    for k in range(2):
        rc, out, dt = run('look', f'{S}/p/busy.html?k={k}')
        C.check(f'A{k}: look on a page busy for 60 s replies within 35 s (guide: 30 s) ({dt:.1f} s)', dt < 35, (rc, round(dt, 1), out[:300]))
        C.check(f'A{k}: ... with its text, or an error saying the page is busy',
                (rc == 0 and 'Busy text' in out) or (rc == 1 and 'busy' in out), (rc, out[:300]))
        time.sleep(1)
    run('look', f'{S}/p/busy.html?k=m')
    rc, out, dt = run('mode', 'noscripts')
    C.check(f'B: mode noscripts on a busy page replies within 45 s ({dt:.1f} s)', dt < 45 and rc != 'HANG', (rc, round(dt, 1), out[:300]))
    run('mode', 'full')
    for t in sorted((x['id'] for x in l.ctl('tabs').get('tabs', []) if isinstance(x, dict)), reverse=True)[:-1]:
        l.ctl('close', t)
    rc, out, dt = run('tabs', '--long')
    print('tabs after C:', out[:500], flush=True)
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
