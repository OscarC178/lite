#!/usr/bin/env python3
"""prod3 test, fault B: autostart says what it did (B1, B3) and session restore (B2).

usage: LITE_BIN=... LITECTL=... python3 test_prod3_session.py OUT.json
Every lite here runs on its own unit, socket folder and profile under prod3/tmp. The
"no LITE_PROFILE" check (B3) also sets HOME to a folder under prod3/tmp, so that even a
build that wrongly starts a browser there cannot reach the owner's ~/.local/share/lite.
Hard kill = `systemctl --user kill -s KILL UNIT` on the unit this test started.
"""
import json, os, stat, subprocess, sys, time
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
C = Checks('prod3_session')
serve()
TMP = os.path.join(os.path.dirname(HERE), 'tmp')
P = os.path.join(T.RUN, f'profile-p3sess-{int(time.time())}')
APP_RUN = os.path.join(APP, 'run.sh')


def tabs(l):
    r = l.ctl('tabs', '--long')
    return r, [t for t in r.get('tabs', []) if isinstance(t, dict)]


def unit_active(u):
    return subprocess.run(['systemctl', '--user', 'is-active', u], capture_output=True, text=True).stdout.strip() in ('active', 'activating')


def stop_unit(u):
    if unit_active(u):
        subprocess.run(['systemctl', '--user', 'stop', u])


try:
    # B2: tabs are recorded, owner-only.
    l = T.Lite('p3sess', ['about:blank'], profile=P)
    for p in ('t1', 't2', 'count'):
        l.ctl('open', f'{A}/{p}.html')
    time.sleep(4)
    f = os.path.join(P, 'session.json')
    ok = os.path.exists(f)
    mode = stat.S_IMODE(os.stat(f).st_mode) if ok else None
    saved = json.load(open(f)) if ok else {}
    C.check('B2 session.json is written, owner-only (0600)', ok and mode == 0o600, (ok, oct(mode or 0)))
    C.check('B2 it holds the open tabs\' addresses', all(any(p in t.get('uri', '') for t in saved.get('tabs', [])) for p in ('t1', 't2', 'count')), saved)
    # Unclean exit: the kernel-style kill of the whole unit.
    subprocess.run(['systemctl', '--user', 'kill', '-s', 'KILL', l.unit])
    time.sleep(2)
    l.stop()
    # The next start reopens them asleep, with a note.
    l = T.Lite('p3sess2', ['about:blank'], profile=P)
    time.sleep(1)
    r, ts = tabs(l)
    rest = [t for t in ts if any(p in str(t.get('url', t.get('uri', ''))) for p in ('t1.html', 't2.html', 'count.html'))]
    C.check('B2 after an unclean exit the 3 tabs come back', len(rest) == 3, ts)
    C.check('B2 ... asleep (not loaded)', rest and all(t.get('state') in ('asleep', 'sleeping') for t in rest), [(t.get('id'), t.get('state')) for t in rest])
    rc, out = ct(l, 'tabs')
    C.check('B2 tabs says they were reopened from the last session', 'last session' in out, out[:300])
    if rest:
        ct(l, 'tab', rest[0]['id'])
        time.sleep(2)
        r2, ts2 = tabs(l)
        st = [t.get('state') for t in ts2 if t.get('id') == rest[0]['id']]
        C.check('B2 choosing a restored tab loads it', st == ['awake'], st)
    # A clean quit: the next start is empty.
    l.stop()
    l = T.Lite('p3sess3', ['about:blank'], profile=P)
    time.sleep(1)
    r, ts = tabs(l)
    C.check('B2 after a clean quit the next start is empty', len(ts) == 1 and 'last session' not in json.dumps(r), ts)
    l.ctl('open', f'{A}/t3.html')  # something for LITE_RESTORE=always to bring back
    time.sleep(4)
    l.stop()
    # LITE_RESTORE=always: back after a clean quit too.
    l = T.Lite('p3sess4', ['about:blank'], profile=P, env={'LITE_RESTORE': 'always'})
    time.sleep(1)
    r, ts = tabs(l)
    C.check('B2 LITE_RESTORE=always restores after a clean quit', len(ts) >= 2, ts)
    l.stop()
    # LITE_RESTORE=off: nothing written.
    P2 = P + '-off'
    l = T.Lite('p3sess5', ['about:blank'], profile=P2, env={'LITE_RESTORE': 'off'})
    l.ctl('open', f'{A}/t1.html')
    time.sleep(4)
    C.check('B2 LITE_RESTORE=off writes no session file', not os.path.exists(os.path.join(P2, 'session.json')), os.listdir(P2))
    l.stop()

    # B1: litectl starting a new lite says so on its first line, with what it used.
    rt = os.path.join(T.RUN, f'rt-p3auto-{int(time.time())}')
    os.makedirs(rt, exist_ok=True)
    unit = f'lite-test-p3auto-{int(time.time())}'
    env = dict(os.environ, LITE_RUNTIME_DIR=rt, LITE_PROFILE=P + '-auto', LITE_UNIT=unit, LITE_RUN_SH=APP_RUN)
    env.pop('LITE_AUTOSTART', None)
    r = subprocess.run([LITECTL, 'tabs'], env=env, capture_output=True, text=True, timeout=60)
    first = (r.stdout.splitlines() or [''])[0]
    C.check('B1 first line: note: lite was not running; started a new one; earlier tabs are gone',
            first.startswith('note: lite was not running; started a new one') and 'earlier tabs are gone' in first, (r.returncode, r.stdout[:300], r.stderr[:200]))
    C.check('B1 the reply names the profile and socket it used', P + '-auto' in r.stdout and rt in r.stdout, r.stdout[:400])
    subprocess.run([LITECTL, 'quit'], env=dict(env, LITE_AUTOSTART='off'), capture_output=True, timeout=20)
    time.sleep(2)
    stop_unit(unit)

    # B3: LITE_RUNTIME_DIR without LITE_PROFILE: refuse to start (HOME points at tmp).
    # SKIP_B3=1 (used for prod2): not run, because prod2 would start a browser there.
    if os.environ.get('SKIP_B3') == '1':
        raise SystemExit(json.dump(C.done(), open(OUT, 'w'), indent=1))
    rt3 = os.path.join(T.RUN, f'rt-p3noprof-{int(time.time())}')
    os.makedirs(rt3, exist_ok=True)
    home = os.path.join(TMP, 'fakehome')
    os.makedirs(home, exist_ok=True)
    unit3 = f'lite-test-p3noprof-{int(time.time())}'
    env3 = dict(os.environ, LITE_RUNTIME_DIR=rt3, LITE_UNIT=unit3, LITE_RUN_SH=APP_RUN, HOME=home)
    for k in ('LITE_AUTOSTART', 'LITE_PROFILE'):
        env3.pop(k, None)
    r = subprocess.run([LITECTL, 'tabs'], env=env3, capture_output=True, text=True, timeout=60)
    started = unit_active(unit3) or os.path.exists(os.path.join(rt3, 'ctl.sock'))
    C.check('B3 LITE_RUNTIME_DIR without LITE_PROFILE: no browser started, error, exit 1',
            not started and r.returncode == 1 and r.stdout.startswith('error:'), (r.returncode, started, r.stdout[:300]))
    if started:
        subprocess.run([LITECTL, 'quit'], env=dict(env3, LITE_AUTOSTART='off'), capture_output=True, timeout=20)
        time.sleep(2)
        stop_unit(unit3)
finally:
    try:
        l.stop()
    except Exception:
        pass
json.dump(C.done(), open(OUT, 'w'), indent=1)
