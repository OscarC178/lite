#!/usr/bin/env python3
"""T4 (B-f): the five tasks in bench/ai-tasks.md with lite, then with agent-browser.

  python3 bench/t4.py [runs]      default 3 runs per tool

lite runs first and is closed before agent-browser starts (one browser at a time).
For every task: success, commands, characters of output the agent reads, seconds.
Results go to bench/results.json. agent-browser runs headless in its own session
"lite-t4" with the system Chromium, and is closed by session at the end.
"""
import json, os, re, subprocess, sys, time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tests'))
from lite import Lite, FIX, ROOT, record, median, ramguard

LITECTL = os.path.join(ROOT, 'target', 'release', 'litectl')
AB_ENV = dict(os.environ, AGENT_BROWSER_EXECUTABLE_PATH='/usr/bin/chromium')
SESSION = 'lite-t4'
# Round 6 (idea 3): T4_STEPS=on makes the lite tasks send their known actions as one
# `litectl steps` command; T4_LITE_ONLY=on skips the agent-browser half.
STEPS = os.environ.get('T4_STEPS') == 'on'
LITE_ONLY = os.environ.get('T4_LITE_ONLY') == 'on'


class Meter:
    """Runs tool commands and counts what an agent would read."""

    def __init__(self, base):
        self.base, self.cmds, self.chars, self.log = base, 0, 0, []

    def run(self, *args, env=None):
        r = subprocess.run(self.base + [str(a) for a in args], capture_output=True, text=True, timeout=60, env=env)
        out = r.stdout + r.stderr
        self.cmds += 1
        self.chars += len(out)
        self.log.append((' '.join(str(a) for a in args), out[:300]))
        return out


# ------------------------------------------------------------------------- lite
def lite_ref(snap, text):
    for line in snap.splitlines():
        if text in line and line.startswith('['):
            return line[1:line.index(']')]
    raise LookupError(f'no line with {text!r}')


def lite_done(m, out, want, tries=5):
    """Success if `want` is in the last output; else pause 0.5 s and re-read, up to 5
    times. lite has no wait command (cut in round 1), so the pause is the agent's own
    `sleep 0.5`, counted as a command with no output - the same pacing as
    agent-browser's `wait 500`."""
    for _ in range(tries):
        if want in out:
            return True
        time.sleep(0.5)
        m.cmds += 1
        m.log.append(('(agent sleeps 0.5 s)', ''))
        out = m.run('read')
    return want in out


def lite_tasks(m):
    def t1():
        m.run('open', FIX + '/login.html')
        s = m.run('snapshot')
        if STEPS:
            return lite_done(m, m.run('steps', f'fill {lite_ref(s, chr(34) + "Username" + chr(34))} ada',
                                      f'fill {lite_ref(s, chr(34) + "Password" + chr(34))} analytical',
                                      f'click {lite_ref(s, "button " + chr(34) + "Sign in" + chr(34))}'), 'Welcome, ada')
        m.run('fill', lite_ref(s, '"Username"'), 'ada')
        m.run('fill', lite_ref(s, '"Password"'), 'analytical')
        return lite_done(m, m.run('click', lite_ref(s, 'button "Sign in"')), 'Welcome, ada')

    def t2():
        m.run('open', FIX + '/covered.html')
        s = m.run('snapshot')
        out = m.run('click', lite_ref(s, '"Buy now"'))
        if 'covered by' in out:  # the reply names the banner; the snapshot has its button
            m.run('click', lite_ref(s, '"Accept cookies"'))
            out = m.run('click', lite_ref(s, '"Buy now"'))
        return lite_done(m, out, 'Bought')

    def t3():
        m.run('open', FIX + '/controls.html')
        s = m.run('snapshot')
        if STEPS:
            return lite_done(m, m.run('steps', f'fill {lite_ref(s, chr(34) + "Name" + chr(34))} Ada',
                                      f'fill {lite_ref(s, chr(34) + "Colour" + chr(34))} Green',
                                      f'click {lite_ref(s, chr(34) + "I agree" + chr(34))}',
                                      f'click {lite_ref(s, chr(34) + "Send" + chr(34))}'), 'Sent name=Ada colour=g agree=true')
        m.run('fill', lite_ref(s, '"Name"'), 'Ada')
        m.run('fill', lite_ref(s, '"Colour"'), 'Green')
        m.run('click', lite_ref(s, '"I agree"'))
        return lite_done(m, m.run('click', lite_ref(s, '"Send"')), 'Sent name=Ada colour=g agree=true')

    def t4():
        m.run('open', FIX + '/controls.html')
        s = m.run('snapshot')
        out = m.run('click', lite_ref(s, '"Menu"'))  # reply lists the new menu items with refs
        ref = re.search(r'\[(\d+)\] link \\?"Second item', out).group(1)
        return lite_done(m, m.run('click', ref), 'Menu Second item')

    def t5():
        m.run('open', FIX + '/delayed.html')
        s = m.run('snapshot')
        return lite_done(m, m.run('click', lite_ref(s, '"Step 7"')), 'Done 7')

    return [t1, t2, t3, t4, t5]


# ------------------------------------------------------------------------- agent-browser
def ab_ref(snap, text):
    for line in snap.splitlines():
        if text in line:
            r = re.search(r'ref=(e\d+)', line)
            if r:
                return '@' + r.group(1)
    raise LookupError(f'no line with {text!r}')


def ab_done(m, want, tries=5):
    for i in range(tries):
        if i:
            m.run('wait', '500', env=AB_ENV)
        if want in m.run('get', 'text', 'body', env=AB_ENV):
            return True
    return False


def ab_tasks(m):
    r = lambda *a: m.run(*a, env=AB_ENV)

    def t1():
        r('open', FIX + '/login.html')
        s = r('snapshot', '-i')
        r('fill', ab_ref(s, '"Username"'), 'ada')
        r('fill', ab_ref(s, '"Password"'), 'analytical')
        r('click', ab_ref(s, 'button "Sign in"'))
        return ab_done(m, 'Welcome, ada')

    def t2():
        r('open', FIX + '/covered.html')
        s = r('snapshot', '-i')
        out = r('click', ab_ref(s, '"Buy now"'))
        if 'covered' in out.lower():  # agent-browser also refuses, naming div#banner
            r('click', ab_ref(s, '"Accept cookies"'))
            r('click', ab_ref(s, '"Buy now"'))
        return ab_done(m, 'Bought')

    def t3():
        r('open', FIX + '/controls.html')
        s = r('snapshot', '-i')
        r('fill', ab_ref(s, '"Name"'), 'Ada')
        r('select', ab_ref(s, 'Colour'), 'Green')
        r('check', ab_ref(s, '"I agree"'))
        r('click', ab_ref(s, '"Send"'))
        return ab_done(m, 'Sent name=Ada colour=g agree=true')

    def t4():
        r('open', FIX + '/controls.html')
        s = r('snapshot', '-i')
        r('click', ab_ref(s, '"Menu"'))
        s = r('snapshot', '-i')  # agent-browser's click reply does not list new elements
        r('click', ab_ref(s, '"Second item"'))
        return ab_done(m, 'Menu Second item')

    def t5():
        r('open', FIX + '/delayed.html')
        s = r('snapshot', '-i')
        r('click', ab_ref(s, '"Step 7"'))
        return ab_done(m, 'Done 7')

    return [t1, t2, t3, t4, t5]


# ------------------------------------------------------------------------- run
def run_tasks(tool, make, base):
    rows = []
    for i in range(5):
        m = Meter(base)
        task = make(m)[i]
        t0 = time.time()
        try:
            ok = bool(task())
            err = None
        except Exception as e:  # a task that breaks is a failed task, logged
            ok, err = False, repr(e)
        rows.append({'task': i + 1, 'ok': ok, 'cmds': m.cmds, 'chars': m.chars, 'secs': round(time.time() - t0, 2),
                     'error': err, 'trace': m.log if not ok else None})
        print(f'  {tool} task {i+1}: {"ok " if ok else "FAIL"} {m.cmds} cmds {m.chars} chars {rows[-1]["secs"]} s {err or ""}', flush=True)
    return rows


def main(runs=3):
    allrows = []
    # ---- lite
    for run in range(1, runs + 1):
        t0 = time.time()
        q = os.environ.get('LITE_QUIET_MS')
        l = Lite(f't4-{run}', args=['about:blank'], env={'LITE_QUIET_MS': q} if q else None)
        start = round(time.time() - t0, 2)
        try:
            rows = run_tasks('lite', lite_tasks, [LITECTL, '--sock', l.sock])
        finally:
            l.stop()
        allrows.append({'tool': 'lite', 'run': run, 'start_s': start, 'tasks': rows})
    # ---- agent-browser, only after lite has closed
    for run in range(1, (0 if LITE_ONLY else runs) + 1):
        ramguard()
        base = ['agent-browser', '--session', SESSION]
        t0 = time.time()
        subprocess.run(base + ['open', 'about:blank'], env=AB_ENV, capture_output=True, timeout=120)
        start = round(time.time() - t0, 2)
        try:
            rows = run_tasks('agent-browser', ab_tasks, base)
        finally:
            subprocess.run(base + ['close'], env=AB_ENV, capture_output=True, timeout=60)
        allrows.append({'tool': 'agent-browser', 'run': run, 'start_s': start, 'tasks': rows})

    summary = {}
    for tool in ('lite', 'agent-browser'):
        rs = [r for r in allrows if r['tool'] == tool]
        if not rs:
            summary[tool] = {'ok': 0, 'cmds': 0, 'chars': 0, 'secs': 0, 'start_s_median': 0}
            continue
        per_run = [{'ok': sum(t['ok'] for t in r['tasks']), 'cmds': sum(t['cmds'] for t in r['tasks']),
                    'chars': sum(t['chars'] for t in r['tasks']), 'secs': round(sum(t['secs'] for t in r['tasks']), 2)} for r in rs]
        summary[tool] = {k: median([p[k] for p in per_run]) for k in ('ok', 'cmds', 'chars', 'secs')}
        summary[tool]['start_s_median'] = median([r['start_s'] for r in rs])
    print('T4 summary (medians over runs, totals over 5 tasks):', json.dumps(summary), flush=True)
    lite_s, ab_s = summary['lite'], summary['agent-browser']
    ok = lite_s['ok'] == 5 and lite_s['chars'] < ab_s['chars'] and lite_s['secs'] < ab_s['secs']
    record([{'test': 'B-f', 'metric': 'T4: 5 fixture tasks, lite vs agent-browser (scripted driver, not a model)',
             'pass': ok, 'summary': summary, 'runs': allrows, 'lite_quiet_ms': int(os.environ.get('LITE_QUIET_MS', 300)), 'agent_browser_version': '0.45.0',
             'script': 'bench/t4.py'}])
    return ok


if __name__ == '__main__':
    sys.exit(0 if main(int(sys.argv[1]) if len(sys.argv) > 1 else 3) else 1)
