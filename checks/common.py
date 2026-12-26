"""prod6: copied from prod5/out/common.py (port 18861, prod6/tmp, units lite-p8-*). prod5: copied from prod4/out/common.py (port 18851, prod5/tmp, units lite-p5-*). prod4: copied from prod3/out/common.py (port 18841, prod4/tmp). prod3: copied from prod2/out/common.py (port 18831, prod3/tmp). prod2: copied from prod1/out/common.py (port 18821, prod2/tmp). prod1: copied from fix10/out/common.py; port 18821; runtime folders and profiles go under prod2/tmp.

Shared bits for the fix7 tests (copied from fix5/out/common.py; port 18806; ct() decodes UTF-8).

Serves out/pages on http://127.0.0.1:18801 and http://127.0.0.2:18801 (two origins),
starts lite through the app's run.sh (LITE_BIN picks the binary) and gives
ctl() (socket) and ct() (the litectl client named by LITECTL).
"""
import os, sys, json, subprocess, threading, http.server, functools, time
HERE = os.path.dirname(os.path.realpath(__file__))
APP = os.path.join(os.path.dirname(HERE), 'app')  # fix9: out/../app
sys.path.insert(0, os.path.join(APP, 'tests'))
os.environ.setdefault('LITE_TEST_UNIT_PREFIX', 'lite-p9')
# prod9: downloads never go to ~/Downloads, whatever a test forgets to set.
os.environ.setdefault('LITE_DOWNLOAD_DIR', os.path.join(os.path.dirname(HERE), 'tmp', 'dl'))
import lite as T  # noqa: E402
# prod1: runtime folders, logs and profiles under prod2/tmp, not app/run.
T.RUN = os.path.join(os.path.dirname(HERE), 'tmp', 'run')
os.makedirs(T.RUN, exist_ok=True)

PAGES = os.path.join(HERE, 'pages')
PORT = 18861
A = f'http://127.0.0.1:{PORT}'
B = f'http://127.0.0.2:{PORT}'
LITECTL = os.environ.get('LITECTL', os.path.join(APP, 'target/release/litectl'))


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a):
        pass


def serve():
    """Start one server per address (daemon threads; they end with the test)."""
    h = functools.partial(Quiet, directory=PAGES)
    for ip in ('127.0.0.1', '127.0.0.2'):
        s = http.server.ThreadingHTTPServer((ip, PORT), h)
        s.daemon_threads = True
        threading.Thread(target=s.serve_forever, daemon=True).start()


def start(name):
    serve()
    return T.Lite(name, ['about:blank'])


def ct(l, *a, timeout=60, env=None):
    """Run litectl against this lite; returns (exit code, text). prod5: env adds settings."""
    r = subprocess.run([LITECTL, *map(str, a)], env=dict(os.environ, LITE_RUNTIME_DIR=l.rt, LITE_AUTOSTART='off', **(env or {})),
                       capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=timeout)
    return r.returncode, r.stdout + r.stderr


class Checks:
    """Collects named pass/fail results and prints them as JSON at the end."""
    def __init__(self, name):
        self.name, self.rows = name, []

    def check(self, what, ok, got=''):
        self.rows.append({'check': what, 'ok': bool(ok), 'got': str(got)[:600]})
        print(('PASS ' if ok else 'FAIL ') + what, flush=True)
        if not ok:
            print('   got:', str(got)[:600].replace('\n', ' | '), flush=True)

    def done(self):
        n = sum(r['ok'] for r in self.rows)
        out = {'test': self.name, 'bin': os.environ.get('LITE_BIN', 'app default'), 'passed': n, 'total': len(self.rows), 'rows': self.rows}
        print(json.dumps({'test': self.name, 'passed': n, 'total': len(self.rows)}))
        return out
