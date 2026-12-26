#!/usr/bin/env python3
"""prod4 fault 1: the tester's mixed stress pattern (runs/r86/breaker/tmp/stress.py,
adapted), with a memory sampler and crash/kill counting.

usage: python3 burst.py BUILD_APP_DIR ROUNDS SEED OUT_PREFIX [LITE_X=Y ...]
  BUILD_APP_DIR  the app folder whose run.sh / target/release/{lite,litectl} to use
                 (prod3's for the baseline, prod4's for the new build)
Writes OUT_PREFIX.jsonl (one line per litectl call), OUT_PREFIX.mem.jsonl (one sample
per second: unit memory.current, the hard figure, oom kills, unit state) and
OUT_PREFIX.sum.json (computed by script from those two files).

The mix (as the tester's): each round reads `tabs`, then with 10 tabs closes one;
30 % `open URL` + `snapshot`; 40 % `look URL --limit 800`; 10 % a burst of 4-8 rapid
`tab N` switches; 10 % `close`; else `tab N` + `read`. `mem` and `tabs --long` every
10 rounds. Real public sites, reading only. lite runs in its own unit, socket folder and
profile under this round's tmp/; autostart stays on (as for the tester) so that a crash is
followed by a restart; each lite start is counted from the unit's MainPID.
"""
import json, os, random, re, subprocess, sys, threading, time

APP, ROUNDS, SEED, PRE = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
EXTRA = dict(a.split('=', 1) for a in sys.argv[5:])
HERE = os.path.dirname(os.path.realpath(__file__))
TMP = os.path.join(os.path.dirname(HERE), 'tmp')
name = os.path.basename(PRE)
UNIT = f'lite-p9-{name}'
L = os.path.join(APP, 'target/release/litectl')
ENV = dict(os.environ, LITE_UNIT=UNIT, LITE_RUNTIME_DIR=os.path.join(TMP, 'rt-' + name),
           LITE_PROFILE=os.path.join(TMP, 'profile-' + name), TMPDIR=TMP,
           LITE_RUN_SH=os.path.join(APP, 'run.sh'), **EXTRA)
os.makedirs(ENV['LITE_RUNTIME_DIR'], exist_ok=True)
SITES = [x.split()[0] for x in open(os.path.expanduser('~/Work/lite-browser/runs/r86/breaker/tmp/sites.txt'))
         if x.strip() and not x.startswith('#')]
random.seed(SEED)
out = open(PRE + '.jsonl', 'w')
memf = open(PRE + '.mem.jsonl', 'w')
stop = threading.Event()


def rd(p, d=''):
    try:
        return open(p).read()
    except OSError:
        return d


def show(prop):
    return subprocess.run(['systemctl', '--user', 'show', '-p', prop, '--value', UNIT],
                          capture_output=True, text=True).stdout.strip()


def sampler():
    """Every second: the unit's memory, its hard figure (current - file + shmem), oom kills."""
    while not stop.is_set():
        cg = '/sys/fs/cgroup' + show('ControlGroup') if show('ActiveState') == 'active' else ''
        s = {'t': round(time.time(), 1), 'state': show('ActiveState'), 'pid': show('MainPID')}
        if cg:
            s['cur_mb'] = int(rd(cg + '/memory.current', '0') or 0) // 1048576
            st = dict(x.split() for x in rd(cg + '/memory.stat').splitlines() if x)
            s['hard_mb'] = (int(rd(cg + '/memory.current', '0') or 0) - int(st.get('file', 0)) + int(st.get('shmem', 0))) // 1048576
            s['swap_mb'] = int(rd(cg + '/memory.swap.current', '0') or 0) // 1048576
            ev = dict(x.split() for x in rd(cg + '/memory.events').splitlines() if x)
            s['oom_kill'] = int(ev.get('oom_kill', 0))
            s['high_ev'] = int(ev.get('high', 0))
        memf.write(json.dumps(s) + '\n'); memf.flush()
        stop.wait(1.0)


def run(args, timeout=40):
    t0 = time.time()
    try:
        p = subprocess.run([L] + args, env=ENV, capture_output=True, text=True, timeout=timeout)
        rc, so, se = p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired as e:
        rc, so, se = 'HANG', (e.stdout.decode() if isinstance(e.stdout, bytes) else (e.stdout or '')), ''
    dt = round(time.time() - t0, 2)
    rec = dict(t=time.strftime('%F %T'), args=args, rc=rc, dt=dt, first=(so.strip().splitlines() or [''])[0][:200],
               drawn_false='drawn: false' in so, crashed_note=bool(re.search(r'tab \d+ crashed', so)),
               crashed_n=max([int(x) for x in re.findall(r'"crashed":(\d+)', so)] or [0]),
               note=[x for x in so.splitlines() if x.startswith(('note:', 'error:', 'busy:', 'warning'))][:5],
               stderr=se[:300], pid=show('MainPID'))
    # prod7: content checks for look/read that succeeded: the page block is empty (under
    # 40 characters of text), or a `look URL` reply's url: line is on another host.
    if rc == 0 and args[:1] in (['look'], ['read']):
        body = re.findall(r'--- page \(untrusted\) until --- end (\S+)\n(.*?)\n--- end \1', so, re.S)
        text = '\n'.join(b for _, b in body)
        text = '\n'.join(x for x in text.splitlines() if not re.match(r'^(url|title|part|page|given|loads|tab):', x))
        rec['empty'] = len(text.strip()) < 40
        if args[:1] == ['look'] and len(args) > 1 and args[1].startswith('http'):
            want = re.sub(r'^www\.', '', args[1].split('/')[2])
            got = re.search(r'^url: https?://([^/\s]+)', so, re.M)
            rec['wrong_host'] = bool(got) and want.split('.')[-2] not in got.group(1)
    if rc != 0 or rec['drawn_false'] or rec.get('empty') or rec.get('wrong_host'):
        rec['out_head'] = so[:1200]
    out.write(json.dumps(rec) + '\n'); out.flush()
    return rc, so


def tabids():
    rc, so = run(['tabs'])
    ids, on = [], False
    for line in so.splitlines():
        if line.startswith('tabs:'):
            on = True
            continue
        if on and line[:1].isdigit():
            ids.append(line.split()[0])
    return ids


# Start lite through run.sh (as the tester did); the unit is ours by name.
subprocess.Popen([os.path.join(APP, 'run.sh'), 'about:blank'], env=ENV,
                 stdout=open(PRE + '.lite.log', 'w'), stderr=subprocess.STDOUT)
for _ in range(100):
    if show('ActiveState') == 'active' and run(['tabs'])[0] == 0:
        break
    time.sleep(0.2)
threading.Thread(target=sampler, daemon=True).start()
ops = 0
try:
    for r in range(ROUNDS):
        ids = tabids(); n = len(ids)
        choice = random.random(); url = random.choice(SITES)
        if n > 10:
            run(['close', random.choice(ids[1:])])
        elif n < 10 and choice < 0.30:
            run(['open', url]); run(['snapshot'])
        elif choice < 0.70:
            run(['look', url, '--limit', '800'])
        elif choice < 0.80 and n > 1:
            for _ in range(random.randint(4, 8)):
                run(['tab', random.choice(ids)])
        elif choice < 0.90 and n > 2:
            run(['close', random.choice(ids)])
        else:
            run(['tab', random.choice(ids or ['1'])]); run(['read'])
        # prod5: BIG_BURSTS=R1,R2 adds a long burst (25 rapid `tab N`, 0.1 s apart) at
        # those rounds (the brief's "two bursts of rapid tab switching").
        if str(r) in os.environ.get('BIG_BURSTS', '').split(','):
            ids = tabids()
            for _ in range(25):
                if len(ids) > 1:
                    run(['tab', random.choice(ids)])
                time.sleep(0.1)
        ops += 1
        if ops % 10 == 0:
            run(['mem']); run(['tabs', '--long'])
finally:
    stop.set(); time.sleep(1.2)
    try:
        subprocess.run([L, 'quit'], env=ENV, capture_output=True, timeout=10)
    except Exception:
        pass
    time.sleep(2)
    if show('ActiveState') in ('active', 'activating', 'deactivating'):
        subprocess.run(['systemctl', '--user', 'stop', UNIT])
    memf.close(); out.close()

# Summary, from the raw files.
mem = [json.loads(x) for x in open(PRE + '.mem.jsonl')]
ops_ = [json.loads(x) for x in open(PRE + '.jsonl')]
cur = sorted(m['cur_mb'] for m in mem if 'cur_mb' in m)
hard = sorted(m['hard_mb'] for m in mem if 'hard_mb' in m)
pids = []
for m in mem + ops_:
    p = m.get('pid')
    if p and p != '0' and p not in pids:
        pids.append(p)
# oom kills: memory.events resets with each new unit start, so sum the maximum per lite pid.
kills = {}
for m in mem:
    if 'oom_kill' in m:
        kills[m['pid']] = max(kills.get(m['pid'], 0), m['oom_kill'])
med = lambda v: v[len(v) // 2] if v else None
summ = dict(build=APP, rounds=ROUNDS, seed=SEED, extra=EXTRA, calls=len(ops_),
            lite_starts=len(pids), browser_crashes=max(0, len(pids) - 1), oom_kills=sum(kills.values()),
            crashed_tab_notes=sum(1 for o in ops_ if o['crashed_note']),
            web_process_ended=sum(1 for x in open(PRE + '.lite.log', errors='replace') if 'web process ended' in x),
            max_crashed_tabs=max([o.get('crashed_n', 0) for o in ops_] or [0]),
            awake_max=max([int(x) for o in ops_ for x in re.findall(r'"awake":(\d+)', o.get('first', ''))] or [0]),
            hangs=sum(1 for o in ops_ if o['rc'] == 'HANG'), rc1=sum(1 for o in ops_ if o['rc'] == 1),
            drawn_false=sum(1 for o in ops_ if o['drawn_false']),
            cur_peak=cur[-1] if cur else None, cur_median=med(cur), hard_peak=hard[-1] if hard else None,
            hard_median=med(hard), samples=len(cur),
            tab_switch_dt_median=med(sorted(o['dt'] for o in ops_ if o['args'][:1] == ['tab'])),
            empty_content=sum(1 for o in ops_ if o.get('empty')),
            wrong_host=sum(1 for o in ops_ if o.get('wrong_host')),
            auto_restarts=sum(1 for x in open(PRE + '.lite.log', errors='replace') if 'restarting it in a new process' in x),
            stopped_drawing_notes=sum(1 for x in open(PRE + '.lite.log', errors='replace') if 'stopped drawing' in x or 'no frame drawn' in x),
            look_dt_median=med(sorted(o['dt'] for o in ops_ if o['args'][:1] == ['look'])))
json.dump(summ, open(PRE + '.sum.json', 'w'), indent=1)
print(json.dumps(summ))
