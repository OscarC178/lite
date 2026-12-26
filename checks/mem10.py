#!/usr/bin/env python3
"""prod8 item 3 proof: memory with 4 agent sessions plus a heavy-page client.

4 session clients (LITE_SESSION=m1..m4), each in a loop for RUN_S seconds (default 600):
  - look AGENT_PAGE 'fill Note TOKEN' 'click Save' (own page, unique marker); checked from
    the reply (marker, "Saved TOKEN") and the server's hit log (page=agent-mK-J)
  - every 3rd round: open a /fat page (40 MB of script memory, big DOM) on its own address
  - every 4th round: tab N to one of its own earlier tabs, then read
The heavy client (LITE_SESSION=heavy) does `look URL --limit 400` on real public sites
(reading only, one every ~4 s, sites from runs/r86/breaker/tmp/sites.txt).
A sampler reads the unit's memory every second (memory.current, hard = current - file +
shmem, oom_kill, high events) and every 10 s `tabs --all` (awake/asleep counts) and the
`mem` reply (leftovers held), and lists core dumps of the unit afterwards.
usage: LITE_BIN=... LITECTL=... python3 mem10.py OUT_PREFIX [RUN_S]
Writes OUT_PREFIX.mem.jsonl, OUT_PREFIX.calls.jsonl, OUT_PREFIX.sum.json.
"""
import json, os, random, re, subprocess, sys, threading, time
from common import *  # noqa: F401,F403
import p6srv

PRE = sys.argv[1]
RUN_S = int(sys.argv[2]) if len(sys.argv) > 2 else 600
p6srv.serve()
SITES = [x.split()[0] for x in open(os.path.expanduser('~/Work/lite-browser/runs/r86/breaker/tmp/sites.txt'))
         if x.strip() and not x.startswith('#')]
l = T.Lite('mem10', ['about:blank'])
t_start = time.time()
SWAP0 = 0  # machine swap is checked as absolute use above this (set at start)
try:
    _mi = dict((x.split(':')[0], int(x.split()[1])) for x in open('/proc/meminfo').read().splitlines() if x.split()[1:2])
    SWAP0 = (_mi['SwapTotal'] - _mi['SwapFree']) // 1024 * 0  # absolute: the rule is 3 GB in use
except Exception:  # noqa: BLE001
    pass
stop = threading.Event()
calls = open(PRE + '.calls.jsonl', 'w')
memf = open(PRE + '.mem.jsonl', 'w')
lock = threading.Lock()
LATE = []
DEAD = []
stats = {'wrong_landing': 0, 'wrong_content': 0, 'false_success': 0, 'errors': [], 'crash_notes': 0, 'actions': 0}


def rd(p, d=''):
    try:
        return open(p).read()
    except OSError:
        return d


def call(sess, *a, timeout=60):
    t0 = time.time()
    try:
        c, t = ct(l, *a, env={'LITE_SESSION': sess}, timeout=timeout)
    except subprocess.TimeoutExpired:
        c, t = 'HANG', ''
    dt = round(time.time() - t0, 2)
    with lock:
        calls.write(json.dumps({'t': round(t0, 1), 's': sess, 'args': list(map(str, a))[:4], 'rc': c, 'dt': dt,
                                'head': t[:300]}) + '\n')
        if re.search(r'tab \d+ crashed', t):
            stats['crash_notes'] += 1
    return c, t


def agent(k):
    s = f'm{k}'
    host = k + 1  # 127.0.0.2..5 for the agent pages
    j = 0
    while not stop.is_set():
        j += 1
        tok = f'T{k}x{j}'
        url = p6srv.url(host, f'/agent?a={s}&n={j}')
        c, t = call(s, 'look', url, 'fill Note ' + tok, 'click Save')
        time.sleep(0.4)
        hits = p6srv.hits(f'/hit?page=agent-{s}-{j}&')
        with lock:
            stats['actions'] += 1
            if c == 0:
                if f'MARKER-{s}-{j}-XYZ' not in t:
                    stats['wrong_content'] += 1
                if not any(tok in h for h in hits):
                    LATE.append((s, j, tok))  # checked again at the end (the hit may be late)
            else:
                stats['errors'].append((s, 'look', t.splitlines()[0][:160] if t else c))
        if j % 3 == 0:
            call(s, 'open', p6srv.url(6 + k % 3, f'/fat?mb=40&n={s}-{j}'))
        # prod9 (HEAVY_ALL=1, tester 6's load): every session also looks at a heavy real
        # site every 2nd round, in its own tab (one look per session per ~10 s).
        if os.environ.get('HEAVY_ALL') == '1' and j % 2 == 0:
            u = SITES[(k * 7 + j) % len(SITES)]
            c, t = call(s, 'look', u, '--limit', '300', timeout=90)
            with lock:
                stats.setdefault('heavy_looks', 0)
                stats['heavy_looks'] += 1
                if c != 0:
                    stats.setdefault('heavy_errors', []).append((s, t.splitlines()[0][:140] if t else str(c)))
        if j % 4 == 0:
            c, t = call(s, 'tabs')
            ids = re.findall(r'^(\d+) ', t, re.M)
            if ids:
                call(s, 'tab', random.choice(ids))
                call(s, 'read', '--limit', '300')
        time.sleep(random.uniform(0.2, 1.0))


def heavy():
    i = 0
    while not stop.is_set():
        u = SITES[i % len(SITES)]
        i += 1
        call('heavy', 'look', u, '--limit', '400', timeout=90)
        stop.wait(4)


def sampler():
    cg = l.cgroup
    k = 0
    while not stop.is_set():
        s = {'t': round(time.time(), 1)}
        cur = int(rd(cg + '/memory.current', '0') or 0)
        st = dict(x.split() for x in rd(cg + '/memory.stat').splitlines() if x)
        s['cur_mb'] = cur // 1048576
        s['hard_mb'] = (cur - int(st.get('file', 0)) + int(st.get('shmem', 0))) // 1048576
        ev = dict(x.split() for x in rd(cg + '/memory.events').splitlines() if x)
        s['oom_kill'] = int(ev.get('oom_kill', 0))
        s['high_ev'] = int(ev.get('high', 0))
        s['max_ev'] = int(ev.get('max', 0))
        s['alive'] = l.proc.poll() is None
        # prod9: a dead browser ends the run (5 s grace), instead of running on empty.
        if not s['alive']:
            DEAD.append(time.time())
            if time.time() - DEAD[0] > 5:
                stop.set()
        # prod9: the unit's swap and the machine's; stop the run past 3 GB machine swap.
        s['swap_mb'] = int(rd(cg + '/memory.swap.current', '0') or 0) // 1048576
        mi = dict((x.split(':')[0], int(x.split()[1])) for x in rd('/proc/meminfo').splitlines() if x.split()[1:2])
        s['m_swap_mb'] = (mi.get('SwapTotal', 0) - mi.get('SwapFree', 0)) // 1024
        s['m_avail_mb'] = mi.get('MemAvailable', 0) // 1024
        if s['m_swap_mb'] - SWAP0 > 3072:
            s['stopped_for_swap'] = True
            stop.set()
        if k % 10 == 0:
            try:
                tb = l.ctl('tabs', '--all', timeout=10)
                s['counts'] = tb.get('counts')
                s['ntabs'] = len(tb.get('tabs', []))
                m = l.ctl('mem', timeout=10)
                s['unowned_mb'] = m.get('unowned_mb')
                # Web processes by cgroup folder: those in main/ are no tab's (leftovers
                # awaiting the end gate, prewarmed or cached processes).
                webs = {'main': 0, 'tabs': 0}
                for d, _, _ in os.walk(cg):
                    for p in rd(d + '/cgroup.procs').split():
                        if rd(f'/proc/{p}/comm').startswith('WebKitWebProces'):
                            webs['main' if d.endswith('/main') else 'tabs'] += 1
                s['leftovers'] = webs['main']
                s['web_in_tabs'] = webs['tabs']
            except Exception as e:  # noqa: BLE001
                s['ctl_err'] = str(e)[:100]
        memf.write(json.dumps(s) + '\n')
        memf.flush()
        k += 1
        stop.wait(1.0)


ths = [threading.Thread(target=agent, args=(k,), daemon=True) for k in range(1, 5)]
ths += [threading.Thread(target=heavy, daemon=True), threading.Thread(target=sampler, daemon=True)]
try:
    for t in ths:
        t.start()
    stop.wait(RUN_S)  # prod9: a stop (dead browser, machine swap) ends the run at once
finally:
    stop.set()
    for t in ths:
        t.join(100)
    alive = l.proc.poll() is None
    l.stop()
    calls.close()
time.sleep(2)
since = time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(t_start))
cores = subprocess.run(['coredumpctl', 'list', '--no-pager', '--since', since], capture_output=True, text=True).stdout
cores = [x for x in cores.splitlines()[1:] if x.strip()]
cores_unit = []
for line in cores:
    pid = line.split()[4] if len(line.split()) > 4 else ''
    info = subprocess.run(['coredumpctl', 'info', '--no-pager', pid], capture_output=True, text=True).stdout
    if l.unit in info:
        cores_unit.append(line.strip())
kills = subprocess.run(['journalctl', '-k', '--no-pager', '--since', since], capture_output=True, text=True).stdout
kills = [x for x in kills.splitlines() if 'Killed process' in x and l.unit in x or ('oom_memcg' in x and l.unit in x)]
rows = [json.loads(x) for x in open(PRE + '.mem.jsonl')]
hard = sorted(r['hard_mb'] for r in rows)
cur = sorted(r['cur_mb'] for r in rows)


def pc(v, p):
    return v[min(len(v) - 1, int(len(v) * p))] if v else None


stats['false_success'] = len([1 for s_, j, tok in LATE if not any(tok in h for h in p6srv.hits(f'/hit?page=agent-{s_}-{j}&'))])
stats['late_hits'] = len(LATE) - stats['false_success']
cap = int(os.environ.get('LITE_MEM_MAX_MB', '2048'))
lg = open(l.log.name).read()
summ = {
    'unit': l.unit, 'run_s': RUN_S, 'samples': len(rows), 'browser_alive_at_end': alive,
    'cur_median': pc(cur, 0.5), 'cur_p90': pc(cur, 0.9), 'cur_peak': cur[-1] if cur else None,
    'hard_median': pc(hard, 0.5), 'hard_p90': pc(hard, 0.9), 'hard_peak': hard[-1] if hard else None,
    'pct_at_cap': round(100 * sum(1 for r in rows if r['cur_mb'] >= cap - 60) / max(1, len(rows)), 1),
    'oom_kill': rows[-1]['oom_kill'] if rows else None, 'max_events': rows[-1]['max_ev'] if rows else None,
    'kernel_kill_lines': len([k for k in kills if 'Killed process' in k]),
    'cores_of_unit': cores_unit,
    'ui_aborts': sum(1 for c in cores_unit if c.split()[-3].endswith('/lite') or ' lite' in c),
    'peak_tabs': max([r.get('ntabs', 0) for r in rows] or [0]),
    'peak_awake': max([(r.get('counts') or {}).get('awake', 0) for r in rows] or [0]),
    'leftover_samples': [r.get('leftovers') for r in rows if 'leftovers' in r][:80],
    'leftovers_median': pc(sorted(r['leftovers'] for r in rows if 'leftovers' in r), 0.5),
    'leftovers_peak': max([r['leftovers'] for r in rows if 'leftovers' in r] or [0]),
    'awake_median': pc(sorted((r.get('counts') or {}).get('awake', 0) for r in rows if 'counts' in r), 0.5),
    'swap_peak_mb': max([r.get('swap_mb', 0) for r in rows] or [0]),
    'swap_median_mb': pc(sorted(r.get('swap_mb', 0) for r in rows), 0.5),
    'machine_swap_peak_mb': max([r.get('m_swap_mb', 0) for r in rows] or [0]),
    'machine_avail_min_mb': min([r.get('m_avail_mb', 99999) for r in rows] or [0]),
    'stopped_for_swap': any(r.get('stopped_for_swap') for r in rows),
    'sleep_loop_lines': len(re.findall(r'put to sleep \(it held typing or sound\)', lg)),
    'slept_mid_command': {s_: len([1 for x in open(PRE + '.calls.jsonl') if json.loads(x)['s'] == s_ and ('put to sleep while this command ran' in json.loads(x)['head'] or 'still waking after' in json.loads(x)['head'])]) for s_ in ('m1', 'm2', 'm3', 'm4', 'heavy')},
    'pre_sweep_waits': len(re.findall(r'pre-sweep: waited', lg)),
    'web_process_ended_notes': len(re.findall(r'web process ended', lg)),
    **{k: v for k, v in stats.items() if k != 'errors'},
    'errors_n': len(stats['errors']), 'errors_first': stats['errors'][:15],
    'calls': sum(1 for _ in open(PRE + '.calls.jsonl')),
    'look_median_s': pc(sorted(json.loads(x)['dt'] for x in open(PRE + '.calls.jsonl') if json.loads(x)['args'][0] == 'look' and json.loads(x)['s'] != 'heavy'), 0.5),
}
json.dump(summ, open(PRE + '.sum.json', 'w'), indent=1)
print(json.dumps({k: v for k, v in summ.items() if k not in ('leftover_samples', 'errors_first')}, indent=1))
