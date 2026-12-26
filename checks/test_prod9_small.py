#!/usr/bin/env python3
"""prod9 test, tester 6 items 5-8 (runs/r9u/prod9/tmp/tester6-log.md).

 5  `form` with no URL on a tab still loading (three slow opens in a row): never presses
    Next with page 1's field unfilled; either the whole form is sent with both values,
    or the reply says "still loading" and nothing was sent. Several body delays.
 6  look URL 'fill Note X' 'click Save' on a page that empties the field after typing:
    never a success reply with an empty value sent (ms = 0 and 150).
    Same with `steps` on the open tab.
 7  default session (no LITE_SESSION), LITE_DEFAULT_TABS=5: a tab where litectl typed
    text (fill) is not the one the cap closes after 8 more opens.
 8a after a stop and a new start by litectl itself (autostart through run.sh), a session's
    first command does not say "earlier tabs are gone" when its tabs came back.
 8b after a form sent to another address (its answer page), the next command carries
    no "loaded again" note.
usage: LITE_BIN=... LITECTL=... python3 test_prod9_small.py OUT.json
"""
import json, os, re, subprocess, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
C = Checks('prod9_small')
p6srv.serve()
U = lambda n, p: p6srv.url(n, p)
prof = os.path.join(T.RUN, f'profile-small9-{int(time.time())}')
l = T.Lite('small9', ['about:blank'], env={'LITE_DEFAULT_TABS': '5'}, profile=prof)
try:
    # 5 form on a tab still loading
    bad5 = []
    for k, s in enumerate((3.3, 4.0, 5.0, 7.0)):
        S = {'LITE_SESSION': f'wz{k}'}
        for j in range(3):  # three slow opens in a row; the last is the current tab
            ct(l, 'open', U(2 + j, f'/wiz?s={s}&n={k}{j}'), env=S, timeout=60)
        c, t = ct(l, 'form', f'Thing=t{k}', f'Colour=c{k}', '--submit', 'Send it', env=S, timeout=90)
        time.sleep(1.5)
        sent = [h for h in p6srv.hits('/hit') if f'page=wiz-{k}2' in h]
        whole = any(f'thing=t{k}' in h and f'colour=c{k}' in h for h in sent)
        loading_err = c != 0 and 'still loading' in t and not sent
        skipped = any(f'thing=t{k}' not in h for h in sent)
        if not (whole or loading_err) or skipped:
            bad5.append((s, c, sent, t[:600]))
        ct(l, 'session', 'end', env=S)
    C.check('5 form on a still-loading tab: whole form sent or "still loading", never Next with page 1 unfilled', not bad5, bad5)

    # 6 fill that does not hold
    bad6 = []
    for ms in (0, 150):
        S = {'LITE_SESSION': f'rs{ms}'}
        before = len(p6srv.hits('/hit?page=resetter'))
        c, t = ct(l, 'look', U(5, f'/resetter?ms={ms}'), 'fill Note A-3', 'click Save', env=S, timeout=60)
        time.sleep(1.5)
        got = p6srv.hits('/hit?page=resetter')[before:]
        empty_sent = any(h.endswith('note=') for h in got)
        if c == 0 and (empty_sent or not got):
            bad6.append(('look', ms, c, got, t[-300:]))
        # steps on the tab now open (reload it so the field is fresh)
        ct(l, 'look', U(5, f'/resetter?ms={ms}'), env=S, timeout=60)
        c, snap = ct(l, 'snapshot', env=S)
        m = re.search(r'\[(\d+)\] textbox "Note"', snap)
        b = re.search(r'\[(\d+)\] button "Save"', snap)
        if m and b:
            before = len(p6srv.hits('/hit?page=resetter'))
            c, t = ct(l, 'steps', f'fill {m.group(1)} B-3', f'click {b.group(1)}', env=S, timeout=60)
            time.sleep(1.5)
            got = p6srv.hits('/hit?page=resetter')[before:]
            if c == 0 and (any(h.endswith('note=') for h in got) or not got):
                bad6.append(('steps', ms, c, got, t[-300:]))
        else:
            bad6.append(('steps: no refs', ms, snap[-300:]))
        ct(l, 'session', 'end', env=S)
    C.check('6 a fill that did not hold never gives a success reply with an empty value sent', not bad6, bad6)

    # 7 default-session cap and typed text
    c, t = ct(l, 'open', U(6, '/formpage/typed'))
    time.sleep(1.5)
    c, t = ct(l, 'fill', 'Thing', 'my draft text')
    filled = c == 0
    for i in range(8):
        ct(l, 'open', U(7, f'/plain?n=cap{i}'))
        time.sleep(0.5)
    c, ta = ct(l, 'tabs', '--all')
    C.check('7 default cap: the tab holding litectl-typed text is kept', filled and 'Form typed' in ta, (filled, t[-200:], ta[-600:]))
    ct(l, 'session', 'end')

    # 8b form sent to another address: no "loaded again" note on the next command
    S = {'LITE_SESSION': 'nt9'}
    notes = 0
    for i in range(4):
        c, t = ct(l, 'form', U(8, f'/formpage/n{i}'), f'Thing=x{i}', '--submit', 'Send it', env=S, timeout=60)
        time.sleep(2)
        c2, t2 = ct(l, 'read', env=S)
        if 'loaded again' in t2:
            notes += 1
    C.check('8b no "loaded again" note after a form sent to its answer page (4 forms)', notes == 0, notes)
    ct(l, 'session', 'end', env=S)

    # 8a restart by litectl: tabs back, no "earlier tabs are gone"
    E = {'LITE_SESSION': 'rs9'}
    for i in range(3):
        ct(l, 'open', U(2 + i, f'/plain?n=re{i}'), env=E)
    time.sleep(4)  # the session file is written every 2 s
    subprocess.run(['systemctl', '--user', 'stop', l.unit])
    time.sleep(2)
finally:
    l.stop()

# 8a: litectl starts lite itself through run.sh (same profile, own unit and runtime dir).
unit = f'lite-p9-auto9-{int(time.time())}'
rt = os.path.join(T.RUN, 'rt-auto9')
os.makedirs(rt, exist_ok=True)
env = dict(os.environ, LITE_SESSION='rs9', LITE_RUNTIME_DIR=rt, LITE_PROFILE=prof, LITE_UNIT=unit,
           LITE_RUN_SH=os.path.join(APP, 'run.sh'))
env.pop('LITE_AUTOSTART', None)
try:
    T.ramguard()
    r = subprocess.run([LITECTL, 'tabs'], env=env, capture_output=True, text=True, timeout=60)
    out = r.stdout + r.stderr
    C.check('8a restart by litectl: no "earlier tabs are gone" when the session\'s tabs came back',
            'earlier tabs are gone' not in out and 'reopened' in out and 'Plain re' in out, out[-600:])
finally:
    subprocess.run(['systemctl', '--user', 'stop', unit])

out = C.done()
json.dump(out, open(OUT, 'w'), indent=1)
