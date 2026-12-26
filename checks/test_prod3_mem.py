#!/usr/bin/env python3
"""prod3 test, fault A (memory): a bound on tabs kept awake for agents, and the
memory-pressure rule. The long measured run is memrun.py (60 loads, 8 tabs).

usage: LITE_BIN=... LITECTL=... python3 test_prod3_mem.py OUT.json
Local pages only.
 1. Five tabs, each with an agent `fill` (prod2 marked each one "edited" and kept all
    five awake for ever): at most the shown tab + LITE_AGENT_AWAKE (2) stay awake.
 2. LITE_PRESSURE_PCT=1 (any use counts as pressure): hidden tabs are put to sleep
    least recently used first, never the shown one, and `tabs --long` says why.
"""
import json, sys, time
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
C = Checks('prod3_mem')
serve()


def tabs(l):
    return [t for t in l.ctl('tabs', '--long').get('tabs', []) if isinstance(t, dict)]


l = T.Lite('p3mem1', ['about:blank'])
try:
    for i in range(5):
        l.ctl('open', f'{A}/t8.html?{i}')
        time.sleep(1.2)
        ct(l, 'fill', 'Name', f'Ada{i}')
    time.sleep(6)
    ts = tabs(l)
    awake = [t['id'] for t in ts if t.get('state') == 'awake']
    shown = [t['id'] for t in ts if t.get('vis')]
    C.check('A1 five agent-filled tabs: at most 3 awake (shown + 2)', len(awake) <= 3, [(t['id'], t['state'], t.get('keep')) for t in ts])
    C.check('A1 the shown tab stays awake', shown and shown[0] in awake, (shown, awake))
finally:
    l.stop()

l = T.Lite('p3mem2', ['about:blank'], env={'LITE_PRESSURE_PCT': '1', 'LITE_PRESSURE_HARD_PCT': '99'})
try:
    for p in ('t1', 't2', 't3', 'count'):
        l.ctl('open', f'{A}/{p}.html')
        time.sleep(1)
    time.sleep(8)
    ts = tabs(l)
    shown = [t for t in ts if t.get('vis')]
    slept = [t for t in ts if 'slept-for-memory' in (t.get('keep') or [])]
    C.check('A2 under memory pressure hidden tabs are put to sleep and marked slept-for-memory', len(slept) >= 2, [(t['id'], t['state'], t.get('keep')) for t in ts])
    C.check('A2 the shown tab is never put to sleep', shown and shown[0].get('state') == 'awake', shown)
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
