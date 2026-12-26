#!/usr/bin/env python3
"""prod6 test, priority 2: several agents sharing one browser must not interfere.

Three agent sessions (LITE_SESSION=agA, agB, agC) each run jobs on their own local agent
pages (unique marker MARKER-X-N-XYZ; every page's button is just "Press" and every Note
field is the same, so an action that lands on the wrong page is possible and is seen in
the server's hit log). Each job is, in turn:
  sep    look URL; click Press; fill Note TOKEN; click Save; read   (separate commands)
  look   look URL 'click Press' 'fill Note TOKEN' 'click Save'; read
  steps  look URL; steps 'click Press' 'fill Note TOKEN' 'click Save'; read
Meanwhile a 4th session (agD) opens pages on the same sites, switches tabs (any tab id
it can see), sets `mode noscripts` and back, goes back and loads other pages; a default-
session client (no LITE_SESSION, like a person's own litectl) now and then opens a page
on an agent site and sets `mode noscripts` on it for 13 s; and a simulated person
(the ui-tab hook) changes the tab the window shows every 2-4 s.

Verified from the server's hit log and the replies:
  wrong landing   a click/save hit on a page whose agent did not claim it, or a save
                  carrying agent X's token on another page
  wrong content   an exit-0 reply holding another page's marker (or the `read` not
                  holding its own job's marker)
  false success   an action claimed done (exit 0) with no matching hit
Refusals (exit not 0) are counted, with every reason. Peak tab count and unit memory.

On prod5 LITE_SESSION is not known: the same test gives the "before" figures.
usage: LITE_BIN=... LITECTL=... python3 test_prod6_sessions.py OUT.json   (DURATION=300)
"""
import collections, json, os, random, re, socket, sys, threading, time, urllib.parse
from common import *  # noqa: F401,F403
import p6srv

OUT = sys.argv[1]
C = Checks('prod6_sessions')
DURATION = int(os.environ.get('DURATION', '300'))
p6srv.serve()
l = T.Lite('sess', (['--debug'] if os.environ.get('DBG_RETRY') else []) + ['about:blank'])
MARK = re.compile(r'MARKER-([A-Z])-(\d+)-XYZ')
stats = collections.Counter()
refusals = collections.Counter()
problems = []          # (kind, detail)
claims = collections.Counter()   # (page, act) -> successful claims
attempts = collections.Counter()  # (page, act) -> times this page's own agent tried it
LOCKS = threading.Lock()
TRAIL = {}   # page -> [(command, exit, reply start)] for the report
end = time.time() + DURATION


def raw(cmd, args=(), timeout=30):
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(timeout)
    try:
        s.connect(l.sock)
        s.sendall((json.dumps({'cmd': cmd, 'args': [str(a) for a in args]}) + '\n').encode())
        buf = b''
        while not buf.endswith(b'\n'):
            d = s.recv(65536)
            if not d:
                break
            buf += d
        return json.loads(buf) if buf else None
    except (OSError, ValueError):
        return None
    finally:
        s.close()


def first_err(text):
    for ln in text.splitlines():
        if ln.startswith('error:'):
            return re.sub(r'\d+', 'N', ln[6:].strip())[:110]
    return re.sub(r'\d+', 'N', text.strip().splitlines()[0] if text.strip() else 'no output')[:110]


def run(sess, who, *args, timeout=60):
    return run_p(sess, who, None, *args, timeout=timeout)


def run_p(sess, who, page, *args, timeout=60):
    env = {'LITE_SESSION': sess} if sess else {}
    try:
        code, text = ct(l, *args, env=env, timeout=timeout)
    except Exception as e:  # a hang over the limit
        code, text = 99, f'error: litectl did not answer ({type(e).__name__})'
    with LOCKS:
        if page:
            TRAIL.setdefault(page, []).append((time.strftime('%T'), ' '.join(map(str, args))[:60], code, text[:400]))
        stats[f'{who}_cmds'] += 1
        if code != 0 and who.startswith('ag') and who != 'agD':
            stats['agent_refusals'] += 1
            refusals[first_err(text)] += 1
        # finishing round: the person-style client's own refusals are listed too.
        if code != 0 and who == 'default':
            stats['default_refusals'] += 1
            refusals['(default client) ' + first_err(text)] += 1
    return code, text


def agent(name, idx):
    rnd = random.Random(idx)
    sess = f'ag{name}'
    n = 0
    while time.time() < end:
        n += 1
        host = 2 + (n + idx) % 3           # the three agents share the three sites
        page = f'agent-{name}-{n}'
        u = p6srv.url(host, f'/agent?a={name}&n={n}&g=1')
        tok = f'{name}{n}tok'
        kind = ('sep', 'look', 'steps')[n % 3]

        def own(text, code, must=True):
            got = {(a, int(k)) for a, k in MARK.findall(text)}
            bad = [g for g in got if g != (name, n)]
            if code == 0 and bad:
                problems.append(('wrong content', f'{name} job {n} ({kind}) got {bad}'))
            if code == 0 and must and (name, n) not in got:
                problems.append(('wrong content', f'{name} job {n} ({kind}) read without its own marker: {text[:160]!r}'))

        def claim(act, code):
            with LOCKS:
                attempts[(page, act)] += 1
            if code == 0:
                with LOCKS:
                    claims[(page, act)] += 1
        if kind == 'sep':
            c, t = run_p(sess, sess, page, 'look', u)
            own(t, c, must=False)
            if c != 0:
                continue
            c, t = run_p(sess, sess, page, 'click', 'Press'); own(t, c, False); claim('click', c)
            c, t = run_p(sess, sess, page, 'fill', 'Note', tok); own(t, c, False)
            c, t = run_p(sess, sess, page, 'click', 'Save'); own(t, c, False); claim('save:' + tok, c)
        elif kind == 'look':
            c, t = run_p(sess, sess, page, 'look', u, 'click Press', f'fill Note {tok}', 'click Save')
            own(t, c, must=False)
            claim('click', c)
            claim('save:' + tok, c)
        else:
            c, t = run_p(sess, sess, page, 'look', u)
            own(t, c, must=False)
            if c != 0:
                continue
            c, t = run_p(sess, sess, page, 'steps', 'click Press', f'fill Note {tok}', 'click Save')
            own(t, c, False)
            claim('click', c)
            claim('save:' + tok, c)
        c, t = run_p(sess, sess, page, 'read')
        own(t, c, must=True)
        if c == 0 and f'Saved {tok}' not in t and (page, 'save:' + tok) in claims:
            problems.append(('false success', f'{name} job {n} ({kind}): read after a claimed save does not show "Saved {tok}"'))
            if os.environ.get('DBG_RETRY'):
                time.sleep(1)
                run_p(sess, sess, page, 'click', 'Press')
                run_p(sess, sess, page, 'read')
                run_p(sess, sess, page, 'eval', 'return typeof hit + " " + typeof c + " " + document.scripts.length')
                run_p(sess, sess, page, 'console', '--all')
        with LOCKS:
            stats['jobs'] += 1
        time.sleep(rnd.uniform(0.0, 0.5))


def disruptor():
    rnd = random.Random(99)
    sess = 'agD'
    while time.time() < end:
        x = rnd.random()
        if x < 0.2:
            run(sess, 'agD', 'open', p6srv.url(2 + rnd.randrange(3), f'/plain?n=d{rnd.randrange(99)}'))
        elif x < 0.45:
            r = raw('tabs', ['--all']) or {}
            ids = [t['id'] for t in r.get('tabs', [])]
            if ids:
                run(sess, 'agD', 'tab', rnd.choice(ids))
        elif x < 0.6:
            run(sess, 'agD', 'mode', 'noscripts')
            time.sleep(rnd.uniform(1, 4))
            run(sess, 'agD', 'mode', 'full')
        elif x < 0.75:
            run(sess, 'agD', 'back')
        else:
            run(sess, 'agD', 'go', p6srv.url(2 + rnd.randrange(3), f'/go?to=/plain%3Fn%3Dx{rnd.randrange(99)}'))
        time.sleep(rnd.uniform(0.3, 1.5))


def default_client():
    """No LITE_SESSION: a person's own litectl setting noscripts on an agent site."""
    rnd = random.Random(55)
    time.sleep(20)
    while time.time() < end - 20:
        site = 2 + rnd.randrange(3)
        run_p(None, 'default', 'default', 'open', p6srv.url(site, f'/plain?n=p{rnd.randrange(99)}'))
        for word in ('noscripts', 'full'):
            if os.environ.get('DEF_NOMODE'):
                break
            code, text = run_p(None, 'default', 'default', 'mode', word)
            # finishing round: `mode` must apply to the site this client opened, never to
            # whatever tab the window (or another client) shows now.
            if code == 0 and f'for_site: 127.0.0.{site}' not in text:
                with LOCKS:
                    problems.append(('wrong landing', f'default mode {word} for site 127.0.0.{site} applied elsewhere: {text[:200]!r}'))
            if code == 0:
                stats[f'default_mode_{word}_ok'] += 1
            if word == 'noscripts':
                time.sleep(13)
        time.sleep(rnd.uniform(15, 30))


def person():
    rnd = random.Random(77)
    while time.time() < end:
        r = raw('tabs', ['--all']) or {}
        ids = [t['id'] for t in r.get('tabs', [])]
        if ids:
            raw('ui-tab', [rnd.choice(ids)])
            stats['person_switches'] += 1
        time.sleep(rnd.uniform(2, 4))


peak = {'tabs': 0, 'mem_mb': 0}
mems = []


def sampler():
    while time.time() < end + 5:
        r = raw('tabs', ['--all']) or {}
        peak['tabs'] = max(peak['tabs'], len(r.get('tabs', [])))
        try:
            m = int(open(l.cgroup + '/memory.current').read()) // (1 << 20)
            mems.append(m)
            peak['mem_mb'] = max(peak['mem_mb'], m)
        except OSError:
            pass
        time.sleep(5)


ths = [threading.Thread(target=agent, args=(nm, i), daemon=True) for i, nm in enumerate('ABC')]
# OFF=disruptor,person,default leaves those out (to find which one causes a problem).
OFF = os.environ.get('OFF', '').split(',')
ths += [threading.Thread(target=f, daemon=True) for f in (disruptor, default_client, person, sampler)
        if f.__name__ not in OFF and not (f is default_client and 'default' in OFF)]
for t in ths:
    t.start()
for t in ths:
    t.join(DURATION + 120)
time.sleep(2)
alive = T.unit_state(l.unit) == 'active'
# Reconcile the hit log with the claims.
got = collections.Counter()
for p in p6srv.hits('/hit?'):
    q = dict(urllib.parse.parse_qsl(urllib.parse.urlparse(p).query))
    got[(q.get('page', ''), q.get('act', ''))] += 1
for (page, act), k in got.items():
    m = re.match(r'agent-([A-Z])-(\d+)', page)
    if act.startswith('save:'):
        tokname = act[5:6]
        if m and tokname != m.group(1):
            problems.append(('wrong landing', f'{act} saved on {page}'))
            continue
    if k > attempts.get((page, act), 0):
        # prod8: the job's command trail is kept with the problem, to find its cause.
        problems.append(('wrong landing', f'{page} {act}: {k} hits but {attempts.get((page, act), 0)} attempts by its own agent', TRAIL.get(page)))
for (page, act), k in claims.items():
    if got.get((page, act), 0) < k:
        problems.append(('false success', f'{page} {act}: claimed {k}, {got.get((page, act), 0)} hits', TRAIL.get(page)))
l.stop()
kinds = collections.Counter(p[0] for p in problems)
agent_cmds = sum(v for k, v in stats.items() if k in ('agA_cmds', 'agB_cmds', 'agC_cmds'))
rate = round(100 * stats['agent_refusals'] / agent_cmds, 1) if agent_cmds else None
print(f'jobs {stats["jobs"]}, agent cmds {agent_cmds}, refusals {stats["agent_refusals"]} ({rate}%), problems {dict(kinds)}, peak {peak}', flush=True)
for r, k in refusals.most_common():
    print(f'  refusal x{k}: {r}', flush=True)
for p in problems[:25]:
    print('  ', p, flush=True)
C.check('browser still running at the end', alive)
C.check('0 wrong landings', kinds['wrong landing'] == 0, [p for p in problems if p[0] == 'wrong landing'][:10])
C.check('0 wrong-content replies', kinds['wrong content'] == 0, [p for p in problems if p[0] == 'wrong content'][:10])
C.check('0 false successes', kinds['false success'] == 0, [p for p in problems if p[0] == 'false success'][:10])
C.check('refusal rate under 5 % of agent commands', rate is not None and rate < 5, rate)
C.check('peak tab count stays under 40', peak['tabs'] < 40, peak)
out = C.done()
out.update({'stats': dict(stats), 'refusals': dict(refusals), 'problems': problems[:200], 'kinds': dict(kinds),
            'refusal_rate_pct': rate, 'peak': peak, 'mem_median_mb': sorted(mems)[len(mems) // 2] if mems else None,
            'duration_s': DURATION, 'default_trail': TRAIL.get('default')})
json.dump(out, open(OUT, 'w'), indent=1)
