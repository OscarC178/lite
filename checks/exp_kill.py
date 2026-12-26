#!/usr/bin/env python3
"""prod8 experiment (item 8): kill litectl 1 s into `look SLOWURL 'fill Note killed'
'click Save'` and print the server hits and lite's log lines with times.
usage: python3 exp_kill.py"""
import os, signal, subprocess, sys, time
from common import *  # noqa: F401,F403
import p6srv

p6srv.serve()
l = T.Lite('kill8', ['about:blank'], env={'LITE_LOG_TIME': 'on'})
try:
    env = dict(os.environ, LITE_RUNTIME_DIR=l.rt, LITE_AUTOSTART='off', LITE_SESSION='kx')
    t0 = time.time()
    p = subprocess.Popen(['strace', '-f', '-e', 'trace=connect,write', '-o', os.path.join(T.RUN, 'kill8.strace'),
                          LITECTL, 'look', p6srv.url(8, '/agent?a=kx&n=1&d=3'), 'fill Note killed', 'click Save'], env=env,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) if os.path.exists('/usr/bin/strace') else \
        subprocess.Popen([LITECTL, 'look', p6srv.url(8, '/agent?a=kx&n=1&d=3'), 'fill Note killed', 'click Save'], env=env,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(1.0)
    p.send_signal(signal.SIGTERM)
    print('rc', p.wait(10), 'at', round(time.time() - t0, 2))
    time.sleep(5)
    with p6srv.LOCK:
        print([(round(a - t0, 2), h) for a, h in p6srv.HITS if a >= t0])
finally:
    l.stop()
print(open(os.path.join(T.RUN, 'kill8.log')).read()[-1500:])
