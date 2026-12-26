#!/usr/bin/env python3
"""Round 3: where does the memory peak come from while 15 sites load?

  python3 bench/r3peak.py LABEL RUN OUT_DIR [ENV=VALUE ...]

Opens the 15 sites of research/fifteen.py one after another in front, 9 s apart, then
waits 20 s. Every 250 ms it records, for every process lite owns: its kind and cgroup,
Pss + compressed swap; the unmapped shared memory of the whole tree; the container
total; and each tab's state (awake/frozen/asleep, loading, shown). Each web process is
put in one class:
  front      web process in the shown tab's cgroup
  old-tab    web process in the cgroup of a hidden tab that is still awake (or frozen)
  spare      web process in main/ (pre-started spare, or a page WebKit moved there)
  other      the UI process, network process, helpers
Samples go to OUT_DIR/peak-LABEL-RUN.jsonl; a summary line to OUT_DIR/peak.jsonl.
A run where any tab crashed is marked invalid.
"""
import json, os, sys, threading, time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tests'))
from lite import Lite, RUN, power_profile  # noqa: E402

FIFTEEN = '''https://en.wikipedia.org/wiki/London https://www.bbc.co.uk/news https://github.com/servo/servo https://news.ycombinator.com/ https://www.theguardian.com/uk
https://developer.mozilla.org/en-US/docs/Web/HTML https://stackoverflow.com/questions https://www.gov.uk/ https://www.reuters.com/ https://docs.rs/gtk4/latest/gtk4/
https://archlinux.org/ https://www.rust-lang.org/ https://www.imdb.com/ https://www.nhs.uk/ https://en.wikipedia.org/wiki/Rust_(programming_language)'''.split()
HEAVY = {'reuters', 'imdb', 'theguardian', 'bbc'}


def zram_ratio():
    try:
        f = [int(x) for x in open('/sys/block/zram0/mm_stat').read().split()]
        return f[1] / f[0] if f[0] else 1.0
    except (OSError, ValueError, IndexError):
        return 1.0


def rollup(pid):
    d = {}
    try:
        for line in open(f'/proc/{pid}/smaps_rollup'):
            p = line.split()
            if p[0] in ('Pss:', 'SwapPss:', 'Pss_Shmem:'):
                d[p[0][:-1]] = int(p[1])
    except (OSError, IndexError, ValueError):
        return None
    return d


def comm(pid):
    try:
        return open(f'/proc/{pid}/comm').read().strip()
    except OSError:
        return '?'


def sample(l, tabs):
    ratio = zram_ratio()
    procs, mapped_shmem = [], 0
    for d, _, _ in os.walk(l.cgroup):
        try:
            pids = [int(x) for x in open(d + '/cgroup.procs').read().split()]
        except OSError:
            continue
        rel = os.path.relpath(d, l.cgroup)
        for p in pids:
            r = rollup(p)
            if not r:
                continue
            mapped_shmem += r.get('Pss_Shmem', 0)
            procs.append({'pid': p, 'comm': comm(p), 'cg': rel, 'mb': round((r.get('Pss', 0) + r.get('SwapPss', 0) * ratio) / 1024, 1)})
    shmem = 0
    for line in open(l.cgroup + '/memory.stat'):
        if line.startswith('shmem '):
            shmem = int(line.split()[1])
    unmapped = max(0, shmem - mapped_shmem * 1024) / 2**20
    container = int(open(l.cgroup + '/memory.current').read()) / 2**20
    by_tab = {f"t{t['id']}": t for t in tabs}
    front = next((f"t{t['id']}" for t in tabs if t.get('vis')), None)
    cls = {'front': 0.0, 'old-tab': 0.0, 'spare': 0.0, 'other': 0.0}
    for p in procs:
        if p['comm'].startswith('WebKitWebProces'):
            top = p['cg'].split('/')[0]
            if top == front:
                c = 'front'
            elif top in by_tab:
                c = 'old-tab'
            else:
                c = 'spare'
        else:
            c = 'other'
        p['class'] = c
        cls[c] += p['mb']
    pss = sum(p['mb'] for p in procs)
    return {'t': time.time(), 'pss': round(pss), 'unmapped': round(unmapped), 'full': round(pss + unmapped),
            'container': round(container), 'by_class': {k: round(v) for k, v in cls.items()},
            'loading': sum(1 for t in tabs if t.get('loading')),
            'awake_hidden': sum(1 for t in tabs if not t.get('vis') and t['state'] == 'awake'),
            'front': front, 'front_uri': next((t['uri'][:50] for t in tabs if t.get('vis')), None),
            'states': {s: sum(1 for t in tabs if t['state'] == s) for s in ('awake', 'frozen', 'asleep', 'crashed')},
            'procs': procs}


def all_tabs(l):
    """Round 5: every page of `tabs --long` (full records; the short list lacks uri)."""
    out, frm = [], None
    for _ in range(10):
        r = l.ctl('tabs', '--long', *(['--from', frm] if frm else []), timeout=5)
        for t in r.get('tabs', []):
            if t['id'] not in [x['id'] for x in out]:
                out.append(t)
        if not r.get('more'):
            break
        frm = r['more'].split()[-1]
    return out


def main():
    label, run, out = sys.argv[1], int(sys.argv[2]), os.path.abspath(sys.argv[3])
    env = dict(a.split('=', 1) for a in sys.argv[4:])
    os.makedirs(out, exist_ok=True)
    prof = os.path.join(RUN, f'profile-peak-{label}')
    l = Lite(f'peak-{label}', args=[FIFTEEN[0]], env=env, profile=prof)
    samples, stop = [], threading.Event()
    opened = {}

    def loop():
        while not stop.is_set():
            t0 = time.time()
            try:
                tabs = all_tabs(l)
                samples.append(sample(l, tabs))
            except Exception as e:
                samples.append({'t': time.time(), 'error': repr(e)[:100]})
            time.sleep(max(0, 0.25 - (time.time() - t0)))
    th = threading.Thread(target=loop, daemon=True)
    t_start = time.time()
    opened[FIFTEEN[0]] = t_start
    th.start()
    try:
        for u in FIFTEEN[1:]:
            time.sleep(9)
            opened[u] = time.time()
            l.ctl('open', u)
        time.sleep(29)
        stop.set()
        th.join(5)
        tabs = all_tabs(l)
        log = l.ctl('log')['log']
    finally:
        stop.set()
        l.stop()
    good = [s for s in samples if 'full' in s]
    crashed = any(s['states'].get('crashed') for s in good)
    with open(os.path.join(out, f'peak-{label}-{run}.jsonl'), 'w') as f:
        for s in samples:
            f.write(json.dumps(s) + '\n')

    def heavy(s):
        return any(h in (s.get('front_uri') or '') for h in HEAVY)
    pk = max(good, key=lambda s: s['full'])
    ordinary = [s for s in good if not heavy(s)]
    pk_o = max(ordinary, key=lambda s: s['full']) if ordinary else None
    # Peak per front site (by the new figure), to name heavy sites.
    per_site = {}
    for s in good:
        k = (s.get('front_uri') or '').split('/')[2] if s.get('front_uri') and '://' in s['front_uri'] else str(s.get('front_uri'))
        per_site[k] = max(per_site.get(k, 0), s['full'])
    summ = {'test': 'r3-peak', 'label': label, 'run': run, 'env': env, 'valid': not crashed, 'crashed': crashed,
            'samples': len(good), 'power_profile': power_profile(), 'time': time.strftime('%F %T'),
            'peak_full': pk['full'], 'peak_pss': max(s['pss'] for s in good), 'peak_container': max(s['container'] for s in good),
            'at_peak': {k: pk[k] for k in ('full', 'pss', 'unmapped', 'container', 'by_class', 'loading', 'awake_hidden', 'front_uri')},
            'peak_ordinary': pk_o and {k: pk_o[k] for k in ('full', 'pss', 'by_class', 'loading', 'awake_hidden', 'front_uri')},
            'peak_per_front_site': per_site,
            'max_loading_at_once': max(s['loading'] for s in good),
            'max_old_tab_mb': max(s['by_class']['old-tab'] for s in good),
            'max_spare_mb': max(s['by_class']['spare'] for s in good),
            'end_states': {s: sum(1 for t in tabs if t['state'] == s) for s in ('awake', 'frozen', 'asleep', 'crashed')},
            'total_s': round(time.time() - t_start, 1),
            'log_tail': [x for x in log if 'crash' in x.lower() or 'ended' in x][-5:]}
    with open(os.path.join(out, 'peak.jsonl'), 'a') as f:
        f.write(json.dumps(summ) + '\n')
    print(json.dumps({k: summ[k] for k in ('label', 'run', 'valid', 'peak_full', 'peak_pss', 'peak_container', 'at_peak', 'peak_ordinary', 'max_loading_at_once', 'max_old_tab_mb', 'max_spare_mb')}), flush=True)


if __name__ == '__main__':
    main()
