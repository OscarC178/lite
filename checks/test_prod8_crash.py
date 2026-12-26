#!/usr/bin/env python3
"""prod8 test, tester 5 item 3 (reply part): when a tab's page process dies, the session
that owns the tab is told in its next reply, once, with `litectl reload N`; another
session's replies say nothing about it.
The page process is ended by this test (SIGKILL to the WebKitWebProcess in the tab's own
cgroup, t<N>, of the test's own lite unit), as the kernel's OOM killer would.
 1 B's next reply (another session) has no crash note
 2 A's next reply names tab N crashed and `litectl reload N`
 3 A's reply after that does not repeat the note
 4 litectl reload N brings the page back
 5 the same for the default session (no LITE_SESSION) with a session asking first
usage: LITE_BIN=... LITECTL=... python3 test_prod8_crash.py OUT.json
"""
import json, os, re, signal, sys, time
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
C = Checks('prod8_crash')
p6srv.serve()
l = T.Lite('crash', ['about:blank'])
A, B = {'LITE_SESSION': 'cra'}, {'LITE_SESSION': 'crb'}


def tab_of(env):
    c, t = ct(l, 'tabs', env=env)
    ids = re.findall(r'^(\d+) ', t, re.M)
    return int(ids[-1]) if ids else None


def kill_page(n):
    """SIGKILL the web process(es) in tab n's cgroup; returns the pids."""
    d = os.path.join(l.cgroup, f't{n}')
    pids = l.page_pids(n) if sys.platform == 'darwin' else []
    try:
        for p in open(d + '/cgroup.procs').read().split():
            if open(f'/proc/{p}/comm').read().startswith('WebKitWebProces'):
                pids.append(int(p))
    except OSError:
        pass
    for p in pids:
        os.kill(p, signal.SIGKILL)
    return pids


def note_lines(t, n):
    return [x for x in t.splitlines() if f'tab {n} crashed' in x]


try:
    ct(l, 'look', p6srv.url(2, '/plain?n=ca'), env=A)
    ct(l, 'look', p6srv.url(3, '/plain?n=cb'), env=B)
    time.sleep(6)  # past the end gate's age, as a page that has been open a while
    n = tab_of(A)
    pids = kill_page(n)
    time.sleep(2)
    c, tb = ct(l, 'read', env=B)
    C.check('1 another session\'s next reply has no crash note', pids and not note_lines(tb, n) and 'PLAIN-cb' in tb, (n, pids, tb[-300:]))
    c, ta = ct(l, 'read', env=A)
    C.check('2 owning session\'s next reply names the crash and litectl reload N',
            note_lines(ta, n) and f'litectl reload {n}' in ta, ta[-400:])
    c, ta2 = ct(l, 'tabs', env=A)
    C.check('3 the note is not repeated', not [x for x in ta2.splitlines() if x.startswith('note:') and f'tab {n} crashed' in x], ta2[-300:])
    c, tr = ct(l, 'reload', str(n), env=A)
    time.sleep(1.5)
    c, ta3 = ct(l, 'read', env=A)
    C.check('4 litectl reload N brings the page back', 'PLAIN-ca' in ta3, (tr[-200:], ta3[-200:]))

    # 5 default session
    ct(l, 'open', p6srv.url(4, '/plain?n=cd'))
    time.sleep(6)
    c, td = ct(l, 'tabs')
    nd = int(re.findall(r'^(\d+) .*Plain cd', td, re.M)[0]) if re.findall(r'^(\d+) .*Plain cd', td, re.M) else None
    pids = kill_page(nd) if nd else []
    time.sleep(2)
    c, tb = ct(l, 'read', env=B)
    c, td2 = ct(l, 'tabs')
    C.check('5 default session told (not session B first)', pids and not note_lines(tb, nd) and note_lines(td2, nd) and f'litectl reload {nd}' in td2,
            (nd, pids, tb[-200:], td2[-300:]))
finally:
    l.stop()

out = C.done()
json.dump(out, open(OUT, 'w'), indent=1)
