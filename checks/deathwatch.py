#!/usr/bin/env python3
"""prod9 diagnosis: watch the newest lite-p9-mem10 unit every 200 ms until it ends.
Records memory.events, memory.swap.events, the UI process's state and each process's
comm/state, so a death shows whether one process or the whole group went, and what the
counters did. usage: python3 deathwatch.py OUT.jsonl"""
import glob, json, os, sys, time

OUT = open(sys.argv[1], 'w')
base = '/sys/fs/cgroup/user.slice/user-1000.slice/user@1000.service/app.slice/'


def rd(p):
    try:
        return open(p).read()
    except OSError:
        return ''


cg = None
for _ in range(300):
    c = sorted(glob.glob(base + 'lite-p9-mem10-*.service'), key=os.path.getmtime)
    if c:
        cg = c[-1]
        break
    time.sleep(0.2)
ui = int((rd(os.path.join(os.path.dirname(cg), '..', 'x')) or '0').strip() or 0)
last = None
while os.path.isdir(cg):
    pids = []
    for f in glob.glob(cg + '/**/cgroup.procs', recursive=True):
        for p in rd(f).split():
            st = rd(f'/proc/{p}/stat')
            comm = st[st.find('(') + 1:st.rfind(')')] if st else '?'
            state = st[st.rfind(')') + 2:][:1] if st else '?'
            pids.append((int(p), comm, state, os.path.basename(os.path.dirname(f))))
    rec = {'t': round(time.time(), 2), 'ev': rd(cg + '/memory.events').split(), 'sev': rd(cg + '/memory.swap.events').split(),
           'cur': int(rd(cg + '/memory.current') or 0) >> 20, 'swap': int(rd(cg + '/memory.swap.current') or 0) >> 20,
           'n': len(pids), 'lite': [p for p in pids if p[1] == 'lite'], 'states': ''.join(sorted(p[2] for p in pids))}
    OUT.write(json.dumps(rec) + '\n')
    OUT.flush()
    time.sleep(0.2)
OUT.write(json.dumps({'t': time.time(), 'gone': True}) + '\n')
