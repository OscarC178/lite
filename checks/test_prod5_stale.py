#!/usr/bin/env python3
"""prod5 test, fault 3: stale content returned as fresh.

The tester's sequence, 3 rounds, on local slow endpoints:
  look /slow?s=8   (arrives: "Slow 8")
  look /slow?s=40  (still loading: exit 1)
  read             (still loading: exit 1)
  look /never      prod4: exit 0, "busy:", the OLD Slow 8 title, address and text.
                   prod5: exit 1, an error naming /never; nothing of Slow 8.
Then history: /never must not be recorded (it never arrived), certainly not as "Slow".

usage: LITE_BIN=... LITECTL=... python3 test_prod5_stale.py OUT.json
Local pages only.
"""
import json, subprocess, sys, time
from common import *  # noqa: F401,F403
import p5srv

OUT = sys.argv[1]
C = Checks('prod5_stale')
p5srv.serve()
S = p5srv.A
l = T.Lite('p5stale', ['about:blank'])


def run(*a, t=90):
    try:
        return ct(l, *a, timeout=t)
    except subprocess.TimeoutExpired:
        return ('HANG', '')


try:
    for k in range(3):
        rc, out = run('look', f'{S}/slow?s=8&k={k}')
        C.check(f'{k}: set-up: look slow?s=8 arrives', rc == 0 and 'Slow page 8' in out, (rc, out[:200]))
        rc, out = run('look', f'{S}/slow?s=40&k={k}')
        C.check(f'{k}: set-up: look slow?s=40 says still loading (exit 1)', rc == 1 and 'still loading' in out, (rc, out[:200]))
        rc, out = run('read')
        C.check(f'{k}: read while it loads: exit 1, nothing of Slow 8', rc == 1 and 'Slow page 8' not in out, (rc, out[:200]))
        rc, out = run('look', f'{S}/never?k={k}')
        C.check(f'{k}: look /never: exit 1 and no Slow 8 title, address or text', rc == 1 and 'Slow' not in out and 's=8' not in out, (rc, out[:400]))
        C.check(f'{k}: ... and the error names the address asked for', '/never' in out, out[:400])
        time.sleep(1)
    rc, out = run('history', '--find', 'never')
    C.check('history: /never not recorded under the slow page\'s title', 'Slow' not in out, out[:400])
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
