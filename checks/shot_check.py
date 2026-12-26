#!/usr/bin/env python3
"""prod7: does `shot` work (or fail honestly) with no frames reaching the window?
Opens a local page in the shown tab and in a hidden session tab, takes a shot of each,
and reports reply, time and the PNG's size.  usage: python3 shot_check.py OUT.json"""
import json, os, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
p6srv.serve()
l = T.Lite('shot', ['about:blank'])
res = {}
try:
    l.ctl('open', p6srv.url(2, '/heavy?n=shot1'))
    time.sleep(3)
    for case, env in (('shown', None), ('hidden-session', {'LITE_SESSION': 'shotS'})):
        if env:
            ct(l, 'open', p6srv.url(3, '/plain?n=shot2'), env=env)
            time.sleep(2)
        p = os.path.join(T.RUN, f'shot-{case}.png')
        if os.path.exists(p):
            os.remove(p)
        t0 = time.time()
        rc, out = ct(l, 'shot', p, env=env, timeout=40)
        size = os.path.getsize(p) if os.path.exists(p) else 0
        res[case] = {'rc': rc, 'out': out[:200], 's': round(time.time() - t0, 2), 'png_bytes': size}
        if os.path.exists(p):
            os.remove(p)
finally:
    l.stop()
print(json.dumps(res))
json.dump(res, open(OUT, 'w'), indent=1)
