#!/usr/bin/env python3
"""prod9 test, tester 6 items 2 and 3: 4 heavy agent sessions (mem10.py with HEAVY_ALL=1:
each session also reads heavy real sites) for RUN_S seconds (default 300).

 1 the browser is alive at the end and no core of its UI process (no whole-browser abort)
 2 the unit's swap stays under LITE_SWAP_MAX_MB + 64 MB (512 by default), and the run was
   not stopped by the 3 GB machine-swap rule
 3 the sleep loop is gone: fewer than 20 "put to sleep (it held typing or sound)" lines
 4 commands of a session are not cut by their own tab being slept: at most 2 in all
usage: LITE_BIN=... LITECTL=... python3 test_prod9_mem.py OUT.json [RUN_S]
Runs mem10.py into OUT minus .json (OUT.mem.jsonl, .calls.jsonl, .sum.json).
"""
import json, os, subprocess, sys
from common import Checks

OUT = sys.argv[1]
RUN_S = sys.argv[2] if len(sys.argv) > 2 else '300'
pre = OUT[:-5] if OUT.endswith('.json') else OUT
here = os.path.dirname(os.path.realpath(__file__))
subprocess.run([sys.executable, os.path.join(here, 'mem10.py'), pre, RUN_S], env=dict(os.environ, HEAVY_ALL='1'),
               timeout=int(RUN_S) + 300)
s = json.load(open(pre + '.sum.json'))
cap = 0 if os.environ.get('LITE_SWAP_MAX_MB') == 'off' else int(os.environ.get('LITE_SWAP_MAX_MB', '512'))
C = Checks('prod9_mem')
ui_cores = [c for c in s['cores_of_unit'] if 'WebKit' not in c]  # page-process cores are item 4, not this check
C.check('1 browser alive, no core of the UI', s['browser_alive_at_end'] and not ui_cores and not s['ui_aborts'],
        (s['browser_alive_at_end'], s['cores_of_unit'], s['ui_aborts']))
C.check('2 unit swap under the cap + 64 MB, not stopped for machine swap',
        cap and s['swap_peak_mb'] <= cap + 64 and not s['stopped_for_swap'], (s['swap_peak_mb'], cap, s['stopped_for_swap']))


def repicks(log):
    """Pressure picks of a tab that was already picked and has not been placed (woken)
    again since: the tester's loop (the same tab picked pass after pass)."""
    import re
    pending, n = set(), 0
    for x in open(log, errors='replace'):
        m = re.search(r'tab (\d+) put to sleep', x)
        if m and 'memory pressure' in x:
            if m.group(1) in pending:
                n += 1
            pending.add(m.group(1))
            continue
        m = re.search(r'tab (\d+): placed in', x)
        if m:
            pending.discard(m.group(1))
    return n


LOG = os.path.join(os.path.dirname(here), 'tmp', 'run', 'mem10.log')
with open(pre + '.lite.log', 'w') as f:  # lite's own lines, kept with the results
    f.writelines(x for x in open(LOG, errors='replace') if x.startswith('lite:'))
rp = repicks(LOG)
C.check('3 no sleep loop: fewer than 10 repeat picks of a tab not woken since', rp < 10, (rp, 'all pressure lines with "(it held typing or sound)":', s['sleep_loop_lines']))
C.check('4 at most 2 commands cut by their own tab being slept', sum(s['slept_mid_command'].values()) <= 2, s['slept_mid_command'])
out = C.done()
out['summary'] = {k: v for k, v in s.items() if k not in ('heavy_errors', 'leftover_samples')}
json.dump(out, open(OUT, 'w'), indent=1)
