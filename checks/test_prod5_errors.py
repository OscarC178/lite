#!/usr/bin/env python3
"""prod5 test, fault 6: honest errors.

  a. look a dead host (lite-p5-nohost.invalid): exit 1, `error:` saying it could not be
     found, naming the address; not "status: HTTP 500" / about:blank.
  b. look a refused port (127.0.0.1:18859, nothing listens; port 1 is one WebKit refuses itself): exit 1, "refused", names the address.
  c. open ht!tp://:: refused (exit 1).
  d. look file:///etc/hostname refused (exit 1) and the file's text not given.
     d2 (loop 1, red team 4): LITE_ALLOW_FILE=on set on the call only does not open it;
         lite decides from the settings it was started with.
  e. a web page that sets location to file:///etc/hostname stays on its page.
  f. a page loaded twice shows 2x in history.
  (g. "Unsupported result type" wording: not reproducible from outside on demand; covered
     by the cargo unit test drive::tests::plain_js_error_words.)

usage: LITE_BIN=... LITECTL=... python3 test_prod5_errors.py OUT.json
Local pages only (the .invalid name is never sent anywhere: it cannot resolve).
"""
import json, os, socket, subprocess, sys, time
from common import *  # noqa: F401,F403
import p5srv

OUT = sys.argv[1]
C = Checks('prod5_errors')
p5srv.serve()
S = p5srv.A
l = T.Lite('p5err', ['about:blank'], env={'LITE_ALLOW_FILE': 'off'})  # the helper turns file: on, which would hide d2
host = open('/etc/hostname').read().strip()


def run(*a, t=90, env=None):
    try:
        return ct(l, *a, timeout=t, env=env)
    except subprocess.TimeoutExpired:
        return ('HANG', '')


try:
    rc, out = run('look', 'http://lite-p5-nohost.invalid/')
    C.check('a: dead host: exit 1 with error:', rc == 1 and 'error' in out, (rc, out[:300]))
    C.check('a: ... the reason is that the name could not be found, and the address is named',
            ('could not be found' in out or 'resolve' in out) and 'nohost.invalid' in out and 'HTTP 500' not in out, out[:300])
    rc, out = run('look', 'http://127.0.0.1:18859/')
    C.check('b: refused port: exit 1, says refused, names the address',
            rc == 1 and 'refused' in out and '127.0.0.1:18859' in out and 'HTTP 500' not in out, (rc, out[:300]))
    rc, out = run('open', 'ht!tp://::')
    C.check('c: open ht!tp://:: refused (exit 1)', rc == 1, (rc, out[:200]))
    rc, out = run('look', 'file:///etc/hostname')
    C.check('d: look file:///etc/hostname refused (exit 1), file text not given',
            rc == 1 and (not host or host not in out.replace('file:///etc/hostname', '')), (rc, out[:300]))
    rc, out = run('look', 'file:///etc/hostname', env={'LITE_ALLOW_FILE': 'on'})
    C.check('d2: LITE_ALLOW_FILE=on on the call alone is still refused, file text not given',
            rc == 1 and (not host or host not in out.replace('file:///etc/hostname', '')), (rc, out[:300]))
    rc, out = run('look', f'{S}/p/tofile.html')
    time.sleep(2)
    rc, out = run('read')
    C.check('e: a web page that sends its tab to file:/// stays on its page',
            'To file' in out or 'Going' in out, (rc, out[:300]))
    C.check('e: ... and the file text is not shown', not host or host not in out, out[:300])
    # The tester's case: the same page loaded twice in a row (the same tab).
    run('look', f'{S}/p/count.html')
    time.sleep(1)
    run('look', f'{S}/p/count.html')
    time.sleep(2)
    rc, out = run('history', '--find', 'Count')
    C.check('f: a page loaded twice shows 2x in history', '2x' in out, out[:300])
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
