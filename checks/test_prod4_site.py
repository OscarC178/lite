#!/usr/bin/env python3
"""prod4 test, fault 4 (wrong scope): a site mode set on one IP address must not apply to
another. prod3 keyed IP addresses by their last two numbers ("0.1"), so 127.0.0.1 and
127.1.0.1 shared a mode.

usage: LITE_BIN=... LITECTL=... python3 test_prod4_site.py OUT.json
Serves out/pages on 127.0.0.1 and 127.0.0.2 (common.py) and on 127.1.0.1 (here), all port
18841. The profile is new, under prod4/tmp/run.
"""
import functools, http.server, json, os, sys, threading, time
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
C = Checks('prod4_site')
serve()
h = functools.partial(Quiet, directory=PAGES)
s = http.server.ThreadingHTTPServer(('127.1.0.1', PORT), h)
s.daemon_threads = True
threading.Thread(target=s.serve_forever, daemon=True).start()
PROF = os.path.join(T.RUN, f'profile-p4site-{int(time.time())}')
l = T.Lite('p4site', ['about:blank'], profile=PROF)
X = f'http://127.1.0.1:{PORT}'
try:
    ct(l, 'look', f'{A}/r86/t1.html')
    rc, out = ct(l, 'mode', 'light')
    C.check('mode light on 127.0.0.1 is saved for the site 127.0.0.1', rc == 0 and 'for_site: 127.0.0.1' in out, out[:300])
    ct(l, 'look', f'{X}/r86/t1.html')
    rc, out = ct(l, 'mode')
    C.check('127.1.0.1 is its own site, still on full', 'mode: full' in out and 'for_site: 127.1.0.1' in out, out[:300])
    rc, out = ct(l, 'look', f'http://localhost:{PORT}/r86/t1.html')
    rc, out = ct(l, 'mode')
    C.check('localhost is its own site (full), not 127.0.0.1', 'mode: full' in out and 'for_site: localhost' in out, out[:300])
    time.sleep(1)
    f = os.path.join(PROF, 'site-modes.json')
    j = json.load(open(f)) if os.path.exists(f) else {}
    C.check('site-modes.json keys the mode by the whole address', '127.0.0.1' in j.get('sites', {}) and '0.1' not in j.get('sites', {}), j)
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
