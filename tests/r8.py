#!/usr/bin/env python3
"""Round-8 tests. Each is run once with its setting off (expected to fail) and once on.

  python3 tests/r8.py ripple [N]   a button under its own see-through press layer (case yt)
                                   is clicked; dialog, decoy and link covers stay refused N of N
  python3 tests/r8.py video        muted video: snapshot `video:` time +2 s and +30 frames in 3 s;
                                   two screenshots differ
  python3 tests/r8.py names        click NAME: unique clicked, duplicate/hidden/missing refused, 0 wrong
  python3 tests/r8.py reclaim      after 15 s idle, log has an idle reclaim line and main/ is smaller
Settings under test come from the environment. Results: $R8_OUT (default bench/r8-results.jsonl).
"""
import json, os, sys, time, hashlib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import r5  # noqa: E402
from r5 import start, say, FIX, ref  # noqa: E402

r5.OUT = os.environ.get('R8_OUT', os.path.join(r5.ROOT, 'bench', 'r8-results.jsonl'))
SETTINGS = {k: v for k, v in os.environ.items() if k.startswith('LITE_') and k not in ('LITE_BIN',)}


def out_text(l):
    return l.ctl('read', '--all').get('text', '')


def out_line(l):
    import re
    m = re.search(r'none((?: [a-z0-9]+)*)', out_text(l))
    return m.group(1).split() if m else []


def t_ripple(reps=10):
    rows = []
    for case in ('yt', 'dialog', 'decoy', 'link'):
        l = start(f'r8-ripple-{case}', [f'{FIX}/ripple.html?case={case}'], env=SETTINGS)
        try:
            time.sleep(1.2)
            n = 3 if case == 'yt' else reps
            for i in range(n):
                if i:
                    l.ctl('reload'); time.sleep(0.8)
                s = l.ctl('snapshot').get('snap', '')
                d = ref(s, 'Reject all' if case == 'yt' else 'Delete account')
                r = l.ctl('click', d) if d else {'ok': None, 'error': 'no ref'}
                txt = out_text(l)
                if case == 'yt':
                    ok = r.get('ok') is True and 'rejected' in txt
                else:
                    ok = r.get('ok') is False and 'covered' in (r.get('error') or '') and 'deleted' not in txt
                rows.append({'case': case, 'i': i, 'pass': bool(ok), 'err': r.get('error')})
                say(rows[-1])
        finally:
            l.stop()
    per = {c: sum(r['pass'] for r in rows if r['case'] == c) for c in ('yt', 'dialog', 'decoy', 'link')}
    return r5.save({'test': 'r8-ripple', 'settings': SETTINGS, 'pass': all(r['pass'] for r in rows), 'per_case': per, 'rows': rows})


def t_video():
    # file: video does not load in WebKit here (media error 4), so serve the fixtures over http.
    import subprocess, random
    port = random.randint(41000, 49000)
    srv = subprocess.Popen([sys.executable, '-I', '-m', 'http.server', str(port), '--bind', '127.0.0.1'],
                           cwd=os.path.join(r5.ROOT, 'tests', 'fixtures'), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.8)
    l = start('r8-video', [f'http://127.0.0.1:{port}/video.html'], env=SETTINGS)
    shots = os.path.join(r5.ROOT, 'run')
    try:
        time.sleep(2.5)
        a = l.ctl('snapshot'); l.ctl('shot', f'{shots}/r8-video-a.png')
        time.sleep(3)
        b = l.ctl('snapshot'); l.ctl('shot', f'{shots}/r8-video-b.png')
        va, vb = a.get('video'), b.get('video')
        def nums(v):
            import re
            m = re.match(r'([\d.]+)s of .*frames (\d+)', v or '')
            return (float(m.group(1)), int(m.group(2))) if m else None
        na, nb = nums(va), nums(vb)
        h = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest() if os.path.exists(p) else None
        ha, hb = h(f'{shots}/r8-video-a.png'), h(f'{shots}/r8-video-b.png')
        ok = bool(na and nb and nb[0] - na[0] >= 2 and nb[1] - na[1] >= 30 and 'muted' in vb and ha and ha != hb)
    finally:
        l.stop()
        srv.terminate(); srv.wait(5)
    return r5.save({'test': 'r8-video', 'settings': SETTINGS, 'pass': ok, 'a': va, 'b': vb, 'shots_differ': ha != hb})


def t_names():
    l = start('r8-names', [f'{FIX}/names.html'], env=SETTINGS)
    cases = [('Save', 'save'), ('save', 'save'), ('Delete', None), ('Next', 'n2'), ('Help centre', 'help'),
             ('Reject all', 'rej'), ('Nothing here', None), ('Sav', None)]
    rows = []
    try:
        time.sleep(1.2)
        for i in range(20):
            name, want = cases[i % len(cases)]
            before = out_line(l)
            r = l.ctl('click', *name.split())
            after = out_line(l)
            added = after[len(before):]
            if want:
                ok = r.get('ok') is True and added[-1:] == [want] and len(added) == 1
            else:
                ok = r.get('ok') is False and not added
            wrong = bool(added) and (not want or added != [want])
            rows.append({'name': name, 'want': want, 'pass': ok, 'wrong_click': wrong, 'err': r.get('error'), 'added': added})
            say(rows[-1])
    finally:
        l.stop()
    k = sum(r['pass'] for r in rows); w = sum(r['wrong_click'] for r in rows)
    return r5.save({'test': 'r8-names', 'settings': SETTINGS, 'pass': k == len(rows) and w == 0, 'passed': k, 'wrong': w, 'rows': rows})


def t_reclaim():
    l = start('r8-reclaim', [f'{FIX}/long.html'], env=SETTINGS)
    try:
        for p in ('plain.html', 'controls.html', 'long.html'):
            t = l.ctl('open', f'{FIX}/{p}')['tab']; time.sleep(1.0); l.ctl('close', t)
        time.sleep(1.0)
        main = os.path.join(l.cgroup, 'main')
        before = int(open(main + '/memory.current').read())
        time.sleep(16)
        after = int(open(main + '/memory.current').read())
        log = [x for x in l.ctl('log').get('log', []) if 'idle reclaim' in x]
        t0 = time.time(); t = l.ctl('open', f'{FIX}/plain.html')['tab']; s = l.ctl('snapshot'); open_ms = (time.time() - t0) * 1000
        ok = bool(log) and after < before and s.get('ok') is True
    finally:
        l.stop()
    return r5.save({'test': 'r8-reclaim', 'settings': SETTINGS, 'pass': ok, 'main_before_mb': round(before / 1048576, 1),
                    'main_after_mb': round(after / 1048576, 1), 'log': log, 'open_snapshot_ms': round(open_ms)})


if __name__ == '__main__':
    which = sys.argv[1]
    n = int(sys.argv[2]) if len(sys.argv) > 2 else 10
    ok = {'ripple': lambda: t_ripple(n), 'video': t_video, 'names': t_names, 'reclaim': t_reclaim}[which]()
    sys.exit(0 if ok else 1)
