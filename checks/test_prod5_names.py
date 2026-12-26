#!/usr/bin/env python3
"""prod5 test, faults 5 and 7: downloads said in the reply; wrong-target leftovers.

Downloads go to LITE_DOWNLOAD_DIR inside this round's tmp/ (never ~/Downloads).
  5.  look /p/dl.html 'click "Get report"': the reply has a line
      `download: started report.csv -> PATH` with PATH inside the test folder, and the
      file is there.
  7a. look /p/seven.html 'click "7"': clicks the link named 7 (/hit/seven), exit 0.
  7b. look /p/buy.html 'click Buy now': the button shows "Buy now", is named "Close",
      no other candidate: clicked (/hit/buy), `did:` names both labels.
  7b2. look /p/buy2.html 'click Buy now': a real second "Buy now" exists: refused, nothing hit.
  7c. look /p/del.html 'click Delete': "Delete all" at once, exact "Delete" after 2 s:
      waits and clicks Delete (/hit/del), never Delete all.
  7c2. look /p/delonly.html 'click Delete': only "Delete all" ever: refused, nothing hit.

usage: LITE_BIN=... LITECTL=... python3 test_prod5_names.py OUT.json
Local pages only.
"""
import json, os, subprocess, sys, time
from common import *  # noqa: F401,F403
import p5srv

OUT = sys.argv[1]
C = Checks('prod5_names')
p5srv.serve()
S = p5srv.A
DL = os.path.join(T.RUN, f'dl-p5names-{int(time.time())}')
os.makedirs(DL, exist_ok=True)
l = T.Lite('p5names', ['about:blank'], env={'LITE_DOWNLOAD_DIR': DL})


def run(*a, t=90):
    try:
        return ct(l, *a, timeout=t)
    except subprocess.TimeoutExpired:
        return ('HANG', '')


def hits(fn):
    p5srv.HITS.clear()
    r = fn()
    time.sleep(1.5)
    return r, list(p5srv.HITS)


try:
    (rc, out), h = hits(lambda: run('look', f'{S}/p/dl.html', 'click "Get report"'))
    line = [x for x in out.splitlines() if x.startswith('download:')]
    C.check('5: the reply says download: started report.csv -> PATH', any('started' in x and 'report.csv' in x and '->' in x for x in line), out[:400])
    C.check('5: ... PATH is inside LITE_DOWNLOAD_DIR and the file is there',
            any(DL in x for x in line) and any(f.startswith('report') for f in os.listdir(DL)), (line, os.listdir(DL)))
    (rc, out), h = hits(lambda: run('look', f'{S}/p/seven.html', 'click "7"'))
    C.check('7a: click "7" in a step list clicks the link named 7', rc == 0 and h == ['seven'], (rc, h, out[:300]))
    (rc, out), h = hits(lambda: run('look', f'{S}/p/buy.html', 'click Buy now'))
    C.check('7b: click Buy now (shows "Buy now", named "Close", no other) is clicked', rc == 0 and h == ['buy'], (rc, h, out[:300]))
    C.check('7b: ... and did: names both labels', 'Close' in out and 'Buy now' in out, out[:300])
    (rc, out), h = hits(lambda: run('look', f'{S}/p/buy2.html', 'click Buy now'))
    C.check('7b2: two controls show "Buy now": refused, nothing clicked', rc == 1 and not h, (rc, h, out[:300]))
    (rc, out), h = hits(lambda: run('look', f'{S}/p/del.html', 'click Delete'))
    C.check('7c: click Delete waits for the exact "Delete" (2 s) and clicks it, not Delete all', rc == 0 and h == ['del'], (rc, h, out[:300]))
    (rc, out), h = hits(lambda: run('look', f'{S}/p/delonly.html', 'click Delete'))
    C.check('7c2: only "Delete all": refused, nothing clicked', rc == 1 and not h, (rc, h, out[:300]))
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
