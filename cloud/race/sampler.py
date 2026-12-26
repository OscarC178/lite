#!/usr/bin/env python3
"""Every 2 s: sum of PSS (kB) over the browser's processes, from /proc/PID/smaps_rollup.
usage: sampler.py lite|chrome OUT.tsv   (columns: epoch, browser_kb, driver_kb, processes)"""
import os, re, sys, time
tool, out = sys.argv[1], sys.argv[2]
BROWSER = {'lite': re.compile(r'(/target/release/lite$|WebKit\w+Process$)'),
           'chrome': re.compile(r'chrome-linux64/chrome')}[tool]
DRIVER = re.compile(r'(agent-browser|pp\.js)')
def pss(pid):
    try:
        with open(f'/proc/{pid}/smaps_rollup') as f:
            for line in f:
                if line.startswith('Pss:'): return int(line.split()[1])
    except OSError: pass
    return 0
with open(out, 'a', buffering=1) as f:
    while True:
        b = d = n = 0
        for pid in filter(str.isdigit, os.listdir('/proc')):
            try:
                exe = os.readlink(f'/proc/{pid}/exe')
                cmd = open(f'/proc/{pid}/cmdline', 'rb').read().replace(b'\0', b' ').decode('utf8', 'replace')
            except OSError: continue
            if BROWSER.search(exe): b += pss(pid); n += 1
            elif DRIVER.search(cmd) and 'sampler' not in cmd and not exe.endswith(('bash', 'sh', 'timeout')): d += pss(pid)
        f.write(f'{time.time():.1f}\t{b}\t{d}\t{n}\n')
        time.sleep(2)
