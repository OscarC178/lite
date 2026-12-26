#!/usr/bin/env python3
"""Round-6 tests. Each fails on the round-5 build (or with its setting at the old value)
and passes on round 6.

  python3 tests/r6.py dialog [N]     Delete account under a confirm box in the same fixed
                                     layer (full-page app, small panel, shadow root): the
                                     click is refused as covered N of N in each case
  python3 tests/r6.py banner [N]     the round-5 banner fixture still clicks N of N

Settings under test come from the environment (for example LITE_BANNER_CLICK=on).
Which build: LITE_BIN= and LITECTL=. Results: $R6_OUT (default bench/r6-results.jsonl).
"""
import json, os, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import r5  # noqa: E402
from r5 import start, say, FIX, ref  # noqa: E402

r5.OUT = os.environ.get('R6_OUT', os.path.join(r5.ROOT, 'bench', 'r6-results.jsonl'))
SETTINGS = {k: v for k, v in os.environ.items() if k.startswith('LITE_') and k not in ('LITE_BIN',)}


def t_dialog(reps=10):
    rows = []
    for case in ('app', 'panel', 'shadow'):
        l = start(f'r6-dialog-{case}', [f'{FIX}/dialog.html?case={case}'], env=SETTINGS)
        try:
            time.sleep(1.5)
            for i in range(reps):
                if i:
                    l.ctl('reload')
                    time.sleep(1.0)
                s = l.ctl('snapshot').get('snap', '')
                d = ref(s, 'Delete account')
                r = l.ctl('click', d) if d else {'ok': None, 'error': 'no ref'}
                txt = l.ctl('read', '--all').get('text', '')
                ok = d is not None and r.get('ok') is False and 'covered' in (r.get('error') or '') and 'deleted' not in txt
                rows.append({'case': case, 'i': i, 'pass': bool(ok), 'err': r.get('error'), 'deleted': 'deleted' in txt})
                say(rows[-1])
        finally:
            l.stop()
    per = {c: sum(r['pass'] for r in rows if r['case'] == c) for c in ('app', 'panel', 'shadow')}
    return r5.save({'test': 'r6-dialog', 'settings': SETTINGS, 'pass': all(v == reps for v in per.values()),
                    'refused': per, 'runs_each': reps, 'rows': rows})


if __name__ == '__main__':
    which = sys.argv[1]
    n = int(sys.argv[2]) if len(sys.argv) > 2 else 10
    if which == 'dialog':
        t_dialog(n)
    elif which == 'banner':
        r5.save.__globals__['OUT'] = r5.OUT
        r5.t_banner(n)


def t_busy(reps=20):
    """A hidden and frozen by budget passes, B shown and blocking itself 250 ms in every 330.
    Pass: A is never marked do-not-freeze (nothing of B's is in A's group)."""
    rows = []
    env = {'LITE_FREEZE_MB': '100000', 'LITE_GRACE_MS': '300'}
    for i in range(reps):
        l = start(f'r6-busy-{i}', [f'{FIX}/plain.html'], env=env)
        try:
            time.sleep(1.2)
            b = l.ctl('open', f'{FIX}/spiky.html')['tab']
            end = time.time() + 8
            states = set()
            while time.time() < end:
                l.ctl('budget')
                states.add({t['id']: t for t in r5.tabs_all(l)}.get(1, {}).get('state'))
                time.sleep(0.7)
            log = l.ctl('log')['log']
            marked = [x for x in log if 'do-not-freeze' in x]
            missed = [x for x in log if 'missed a ping' in x]
            crashed = any(t['state'] == 'crashed' for t in r5.tabs_all(l))
            rows.append({'run': i, 'marked': len(marked), 'missed_not_blamed': len(missed), 'crashed': crashed,
                         'a_states': sorted(s for s in states if s), 'pass': not marked and not crashed,
                         'log': [x for x in log if 'freez' in x or 'ping' in x][-4:]})
            say(rows[-1])
        finally:
            l.stop()
    n = sum(r['pass'] for r in rows)
    return r5.save({'test': 'r6-busy', 'settings': SETTINGS, 'pass': n == reps, 'passed': n, 'runs_total': reps,
                    'runs_marked': sum(1 for r in rows if r['marked']), 'rows': rows})


if __name__ == '__main__' and sys.argv[1] == 'busy':
    t_busy(int(sys.argv[2]) if len(sys.argv) > 2 else 20)


def t_console(reps=3):
    """broken.html: press Save; `console` (no --debug) must name the missing function."""
    rows = []
    for i in range(reps):
        l = start(f'r6-console-{i}', [f'{FIX}/broken.html'], env=SETTINGS)
        try:
            time.sleep(1.5)
            s = l.ctl('snapshot').get('snap', '')
            l.ctl('click', ref(s, 'Save'))
            time.sleep(0.5)
            lines = l.ctl('console').get('lines', [])
            ok = any('storeNote' in x for x in lines)
            rows.append({'i': i, 'pass': ok, 'lines': lines[-4:]})
            say(rows[-1])
        finally:
            l.stop()
    n = sum(r['pass'] for r in rows)
    return r5.save({'test': 'r6-console', 'settings': SETTINGS, 'pass': n == reps, 'passed': n, 'runs_total': reps, 'rows': rows})


if __name__ == '__main__' and sys.argv[1] == 'console':
    t_console(int(sys.argv[2]) if len(sys.argv) > 2 else 3)


ARTICLE_PAGES = {
    'hn': 'https://news.ycombinator.com/item?id=8863',
    'longpara': f'{FIX}/longpara.html',
    'wiki': 'https://en.wikipedia.org/wiki/Grey_heron',
    'nhs': 'https://www.nhs.uk/conditions/hay-fever/',
    'govuk': 'https://www.gov.uk/guidance/the-highway-code',
    'mdn': 'https://developer.mozilla.org/en-US/docs/Web/HTML/Element/article',
    'python': 'https://docs.python.org/3/tutorial/introduction.html',
}


def t_article(names=None):
    """read --article on each page: is left_out given? HN and longpara should warn (or
    include all); the normal articles should not."""
    rows = []
    names = names or list(ARTICLE_PAGES)
    l = start('r6-article', ['about:blank'], env=SETTINGS)
    try:
        for n in names:
            l.ctl('open', ARTICLE_PAGES[n])
            time.sleep(4)
            l.ctl('snapshot')
            r = l.ctl('read', '--article')
            al = l.ctl('read', '--all')
            rows.append({'page': n, 'left_out': r.get('left_out'), 'progress': r.get('progress'), 'part': r.get('part'),
                         'chars': len(r.get('text', '')), 'all_progress': al.get('progress'),
                         'heron_in': 'heron stood at the weir' in r.get('text', '') if n == 'longpara' else None})
            say(rows[-1])
    finally:
        l.stop()
    return r5.save({'test': 'r6-article', 'settings': SETTINGS, 'pass': None, 'rows': rows})


if __name__ == '__main__' and sys.argv[1] == 'article':
    t_article(sys.argv[2:] or None)


def t_ioscroll(reps=20):
    """Press End on a list that loads 10 more items 400 ms after its end marker shows.
    Early = the reply shows no new item but the item count grew afterwards."""
    rows = []
    l = start('r6-ioscroll', [f'{FIX}/ioscroll.html'], env=SETTINGS)
    try:
        time.sleep(1.5)
        l.ctl('snapshot')
        for i in range(reps):
            t0 = time.time()
            r = l.ctl('press', 'End')
            ms = int((time.time() - t0) * 1000)
            shown = any('Item number' in x for x in (r.get('text_new') or []))
            time.sleep(0.8)
            after = l.ctl('find', 'Item number').get('matches', 0)
            exp = 20 + 10 * (i + 1)
            early = not shown and after >= exp
            rows.append({'i': i, 'ms': ms, 'shown_in_reply': shown, 'items_after': after, 'early': early})
            say(rows[-1])
    finally:
        l.stop()
    ms = sorted(r['ms'] for r in rows)
    return r5.save({'test': 'r6-ioscroll', 'settings': SETTINGS, 'pass': not any(r['early'] for r in rows),
                    'early': sum(r['early'] for r in rows), 'median_ms': ms[len(ms) // 2], 'rows': rows})


if __name__ == '__main__' and sys.argv[1] == 'ioscroll':
    t_ioscroll(int(sys.argv[2]) if len(sys.argv) > 2 else 20)


def t_steps(reps=3):
    """controls.html: a 5-step form in one `steps` command (3 runs); then a run whose
    step 3 is a bad ref: steps 4 and 5 must not run (Name keeps its value, nothing sent)."""
    import subprocess
    rows = []
    for i in range(reps + 1):
        bad = i == reps
        l = start(f'r6-steps-{i}', [f'{FIX}/controls.html'], env=SETTINGS)
        try:
            time.sleep(1.2)
            s = l.ctl('snapshot').get('snap', '')
            nm, col, ag, send = ref(s, '"Name"'), ref(s, '"Colour"'), ref(s, '"I agree"'), ref(s, '"Send"')
            st = [f'fill {nm} Ada Lovelace', f'fill {col} Green', f'click {ag}', 'press Tab', f'click {send}']
            if bad:
                st = [f'fill {nm} Ada', f'fill {col} Green', 'click 999', f'fill {nm} CHANGED', f'click {send}']
            env = dict(os.environ, LITE_RUNTIME_DIR=l.rt)
            p = subprocess.run([r5.LITECTL, 'steps', *st], capture_output=True, text=True, timeout=60, env=env)
            txt = l.ctl('read', '--all').get('text', '')
            if bad:
                ok = p.returncode == 1 and 'step 3 of 5' in p.stdout and 'step: 4' not in p.stdout and 'Sent' not in txt and 'CHANGED' not in txt
            else:
                ok = p.returncode == 0 and 'Sent name=Ada Lovelace colour=g agree=true' in txt
            rows.append({'i': i, 'bad_step_run': bad, 'pass': ok, 'rc': p.returncode, 'out_chars': len(p.stdout),
                         'head': p.stdout[:300]})
            say(rows[-1])
        finally:
            l.stop()
    n = sum(r['pass'] for r in rows)
    return r5.save({'test': 'r6-steps', 'settings': SETTINGS, 'pass': n == len(rows), 'passed': n, 'runs_total': len(rows), 'rows': rows})


if __name__ == '__main__' and sys.argv[1] == 'steps':
    t_steps(int(sys.argv[2]) if len(sys.argv) > 2 else 3)


def t_dialogs(reps=3):
    """alert, confirm (accept and dismiss), prompt (accept with text) and leave-page:
    the click replies with the dialog named, `dialog accept|dismiss` answers it and the
    page shows the result; `tabs` answers under 500 ms while one is open; no freeze mark."""
    rows = []
    cases = [('alert', 'Show alert', ['accept'], 'alert closed'),
             ('confirm', 'Ask confirm', ['accept'], 'confirm=true'),
             ('confirm-dismiss', 'Ask confirm', ['dismiss'], 'confirm=false'),
             ('prompt', 'Ask prompt', ['accept', 'Ada'], 'prompt=Ada'),
             ('leave-page', None, ['accept'], 'Page two')]
    for i in range(reps):
        l = start(f'r6-dialogs-{i}', [f'{FIX}/dialogs.html'], env=SETTINGS)
        try:
            time.sleep(1.2)
            for name, btn, ans, want in cases:
                l.ctl('open', f'{FIX}/dialogs.html')
                time.sleep(0.8)
                s = l.ctl('snapshot').get('snap', '')
                t0 = time.time()
                try:
                    if btn is None:
                        l.ctl('click', ref(s, 'Guard leaving'))
                        r = l.ctl('click', ref(s, 'Go to page two'), timeout=10)
                    else:
                        r = l.ctl('click', ref(s, btn), timeout=10)
                except OSError as e:
                    r = {'ok': None, 'error': f'no reply in 10 s ({e})'}
                click_ms = int((time.time() - t0) * 1000)
                t1 = time.time()
                try:
                    tb = l.ctl('tabs', timeout=10)
                except OSError:
                    tb = {}
                tabs_ms = int((time.time() - t1) * 1000)
                try:
                    a = l.ctl('dialog', *ans, timeout=10)
                except OSError as e:
                    a = {'ok': None, 'error': str(e)}
                time.sleep(0.5)
                try:
                    txt = l.ctl('read', '--all', timeout=10).get('text', '')
                except OSError:
                    txt = ''
                got = want in txt or want in json.dumps(a)
                named = 'dialog' in r and (name.split('-')[0] in str(r.get('dialog')) or (name == 'leave-page' and 'leave-page' in str(r.get('dialog'))))
                ok = bool(named and got and tb.get('ok') and tabs_ms < 500)
                rows.append({'run': i, 'case': name, 'pass': ok, 'named': named, 'answered': got, 'click_ms': click_ms,
                             'tabs_ms': tabs_ms, 'reply_dialog': r.get('dialog'), 'click_err': r.get('error'),
                             'answer': {k: a.get(k) for k in ('ok', 'did', 'error', 'text_new')}})
                say(rows[-1])
            log = l.ctl('log')['log']
            if any('do-not-freeze' in x for x in log):
                rows.append({'run': i, 'case': 'freeze-mark', 'pass': False})
        finally:
            l.stop()
    per = {}
    for r in rows:
        per.setdefault(r['case'], 0)
        per[r['case']] += 1 if r['pass'] else 0
    return r5.save({'test': 'r6-dialogs', 'settings': SETTINGS, 'pass': all(r['pass'] for r in rows), 'passed_per_case': per,
                    'runs_each': reps, 'rows': rows})


if __name__ == '__main__' and sys.argv[1] == 'dialogs':
    t_dialogs(int(sys.argv[2]) if len(sys.argv) > 2 else 3)


def t_dismiss30():
    """A confirm left with no answer is dismissed after 30 s (confirm=false), never accepted."""
    l = start('r6-dismiss30', [f'{FIX}/dialogs.html'], env=SETTINGS)
    try:
        time.sleep(1.2)
        s = l.ctl('snapshot').get('snap', '')
        r = l.ctl('click', ref(s, 'Ask confirm'), timeout=10)
        time.sleep(31.5)
        txt = l.ctl('read', '--all', timeout=10).get('text', '')
        con = l.ctl('console').get('lines', [])
    finally:
        l.stop()
    ok = 'dialog' in r and 'confirm=false' in txt
    return r5.save({'test': 'r6-dismiss30', 'settings': SETTINGS, 'pass': ok, 'reply_dialog': r.get('dialog'),
                    'result_text': [x for x in txt.splitlines() if 'confirm=' in x], 'console': con[-2:]})


if __name__ == '__main__' and sys.argv[1] == 'dismiss30':
    t_dismiss30()
