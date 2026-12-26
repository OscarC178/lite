#!/usr/bin/env python3
"""Round 4 (idea C): Speedometer 3.1 score and peak memory for one JIT setting.

  python3 bench/r4speedo.py ARM RUN OUT_DIR [ITERATIONS]
     ARM: default | noftl (JSC_useFTLJIT=false) | nojit (JSC_useJIT=false)

Starts lite (with --debug, needed to read the score) on Speedometer 3.1, checks that the
JSC setting is really in the page process's environment (else the run does not count),
samples `mem` every 2 s, and reads the score when the run ends. Run it through
lab/balanced. One JSON line per run goes to OUT_DIR/speedo.jsonl.
"""
import json, os, sys, time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tests'))
from lite import Lite, power_profile  # noqa: E402

ARMS = {'default': {}, 'noftl': {'JSC_useFTLJIT': 'false'}, 'nojit': {'JSC_useJIT': 'false'}}


def battery():
    out = {}
    base = '/sys/class/power_supply'
    for n in os.listdir(base) if os.path.isdir(base) else []:
        try:
            out[n] = {'status': open(f'{base}/{n}/status').read().strip(), 'capacity': open(f'{base}/{n}/capacity').read().strip()}
        except OSError:
            pass
    return out


def web_environ(l):
    """JSC_ variables seen in each WebKitWebProcess of this lite."""
    seen = {}
    for p in l.all_pids():
        try:
            if open(f'/proc/{p}/comm').read().strip() != 'WebKitWebProces':
                continue
            env = open(f'/proc/{p}/environ', 'rb').read().split(b'\0')
            seen[p] = sorted(e.decode(errors='replace') for e in env if e.startswith(b'JSC_'))
        except OSError:
            pass
    return seen


def main():
    arm, run, out = sys.argv[1], sys.argv[2], sys.argv[3]
    iters = int(sys.argv[4]) if len(sys.argv) > 4 else 3
    os.makedirs(out, exist_ok=True)
    url = f'https://browserbench.org/Speedometer3.1/?iterationCount={iters}&startAutomatically'
    env = dict(ARMS[arm])
    row = {'test': 'r4-speedometer', 'arm': arm, 'run': run, 'iterations': iters, 'env': env,
           'power_profile': power_profile(), 'battery': battery(), 'time': time.strftime('%F %T')}
    l = Lite(f'speedo-{arm}-{run}', args=['--debug', url], env=env)
    peak_lite = peak_cont = 0
    score = None
    try:
        time.sleep(8)
        envs = web_environ(l)
        row['page_env'] = envs
        want = [f'{k}={v}' for k, v in env.items()]
        row['setting_confirmed'] = bool(envs) and all(all(w in e for w in want) for e in envs.values())
        # Some runs need a click on Start; try once if the page did not start by itself.
        start = time.time()
        end = start + 840
        clicked = False
        while time.time() < end:
            m = l.ctl('mem')
            peak_lite = max(peak_lite, m.get('mb') or 0)
            peak_cont = max(peak_cont, m.get('container_mb') or 0)
            r = l.ctl('eval', "const e = document.querySelector('#result-number'); "
                              "const s = document.querySelector('.section.selected, section.selected'); "
                              "return [e ? e.textContent.trim() : '', s ? s.id : '', location.hash];")
            v = r.get('value') or ['', '', '']
            if v[0] and v[0] not in ('-', ''):
                try:
                    score = float(v[0])
                    break
                except ValueError:
                    pass
            if not clicked and time.time() - start > 20 and v[2] in ('', '#home'):
                l.ctl('eval', "const b = document.querySelector('.start-tests-button, #start-tests-button, button'); if (b) b.click(); return !!b;")
                clicked = True
            time.sleep(2)
        tabs = l.ctl('tabs').get('tabs', [])
        row['crashed'] = any(t.get('state') == 'crashed' for t in tabs)
    finally:
        l.stop()
    row.update({'score': score, 'seconds': round(time.time() - start, 1), 'peak_lite_mb': peak_lite,
                'peak_container_mb': peak_cont, 'clicked_start': clicked,
                'valid': bool(score) and row['setting_confirmed'] and not row['crashed']})
    with open(os.path.join(out, 'speedo.jsonl'), 'a') as f:
        f.write(json.dumps(row) + '\n')
    print(json.dumps(row)[:600], flush=True)


if __name__ == '__main__':
    main()
