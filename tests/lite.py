"""Shared helpers for lite's acceptance tests and benchmarks.

Every launch goes through ./run.sh with our own unit name, a runtime folder and a
profile inside the project's run/ folder, so tests never touch the owner's own lite.
Clean-up is by our own unit name only (systemctl --user stop <unit>), never by
process name.
"""
import json, os, socket, subprocess, sys, time, datetime

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RUN = os.path.join(ROOT, 'run')
FIX = 'file://' + os.path.join(ROOT, 'tests', 'fixtures')
# LITE_RESULTS moves the results file (keep results out of the app folder for blind testers).
RESULTS = os.environ.get('LITE_RESULTS', os.path.join(ROOT, 'bench', 'results.json'))
# cloud: LITE_RAMGUARD names the program; where there is none (it lives outside this
# repository, on the owner's laptop) the check is skipped.
RAMGUARD = os.environ.get('LITE_RAMGUARD', os.path.expanduser('~/Work/ai-workstation-lab/bin/ramguard'))


def ramguard():
    """Stop the test if the machine is short of memory (RED)."""
    if not os.path.exists(RAMGUARD):
        print('ramguard: not installed; skipped', flush=True)
        return
    r = subprocess.run([RAMGUARD], capture_output=True, text=True)
    line = (r.stdout + r.stderr).strip().splitlines()[-1] if (r.stdout + r.stderr).strip() else ''
    print('ramguard:', line, flush=True)
    if line.startswith('RED'):
        time.sleep(30)
        r = subprocess.run([RAMGUARD], capture_output=True, text=True)
        if r.stdout.strip().startswith('RED'):
            sys.exit('ramguard RED twice; stopping')


def power_profile():
    try:
        return subprocess.run(['powerprofilesctl', 'get'], capture_output=True, text=True, timeout=5).stdout.strip()
    except Exception:
        return 'unknown'


def unit_state(unit):
    return subprocess.run(['systemctl', '--user', 'show', '-p', 'ActiveState', '--value', unit],
                          capture_output=True, text=True).stdout.strip()


class Lite:
    """One running lite, in its own transient service."""

    def __init__(self, name, args=(), env=None, profile=None, gpu=None):
        ramguard()
        # prod5: unit prefix from LITE_TEST_UNIT_PREFIX (out/common.py sets lite-p5).
        self.unit = f"{os.environ.get('LITE_TEST_UNIT_PREFIX', 'lite-test')}-{name}-{int(time.time())}"
        self.rt = os.path.join(RUN, f'rt-{name}')
        os.makedirs(self.rt, exist_ok=True)
        self.profile = profile or os.path.join(RUN, f'profile-{name}-{int(time.time())}')
        # The fixtures are local files, which lite refuses unless told otherwise.
        e = dict(os.environ, LITE_ALLOW_FILE='on', LITE_UNIT=self.unit, LITE_RUNTIME_DIR=self.rt, LITE_PROFILE=self.profile)
        if gpu == 'off':
            e['LITE_GPU'] = 'off'
        e.update(env or {})
        self.log = open(os.path.join(RUN, f'{name}.log'), 'w')
        self.proc = subprocess.Popen([os.path.join(ROOT, 'run.sh'), *args], env=e, cwd=ROOT,
                                     stdout=self.log, stderr=subprocess.STDOUT)
        self.sock = os.path.join(self.rt, 'ctl.sock')
        end = time.time() + 20
        while time.time() < end:
            try:
                if self.ctl('tabs').get('ok'):
                    break
            except OSError:
                pass
            time.sleep(0.2)
        else:
            self.stop()
            raise RuntimeError('lite did not start; see run/' + name + '.log')
        self.pid = int(subprocess.run(['systemctl', '--user', 'show', '-p', 'MainPID', '--value', self.unit],
                                      capture_output=True, text=True).stdout.strip() or 0)
        self.cgroup = '/sys/fs/cgroup' + subprocess.run(
            ['systemctl', '--user', 'show', '-p', 'ControlGroup', '--value', self.unit],
            capture_output=True, text=True).stdout.strip()

    def ctl(self, cmd, *args, timeout=70):
        if cmd == 'tabs' and '--long' not in args:
            args += ('--long',)  # the tests read each tab's address and marks
        s = socket.socket(socket.AF_UNIX)
        s.settimeout(timeout)
        s.connect(self.sock)
        s.sendall((json.dumps({'cmd': cmd, 'args': [str(a) for a in args]}) + '\n').encode())
        buf = b''
        while not buf.endswith(b'\n'):
            d = s.recv(65536)
            if not d:
                break
            buf += d
        s.close()
        return json.loads(buf)

    def all_pids(self):
        """Every process still in the unit's cgroup tree."""
        out = []
        for d, _, _ in os.walk(self.cgroup):
            try:
                out += [int(x) for x in open(d + '/cgroup.procs').read().split()]
            except OSError:
                pass
        return out

    def page_pids(self, tab):
        """Mac (no cgroups): the process of tab `tab`'s page, as lite reports it."""
        return [t['pid'] for t in self.ctl('mem').get('tabs', []) if t['id'] == tab and t.get('pid')]

    def stop(self):
        try:
            self.ctl('quit', timeout=5)
        except Exception:
            pass
        for _ in range(30):
            if self.proc.poll() is not None:
                break
            time.sleep(0.2)
        if unit_state(self.unit) in ('active', 'activating', 'deactivating'):
            subprocess.run(['systemctl', '--user', 'stop', self.unit])
        try:
            self.proc.wait(10)
        except subprocess.TimeoutExpired:
            self.proc.kill()  # the systemd-run client we started, by its PID
        self.log.close()


def tab_cpu_usec(cg_dir):
    for l in open(cg_dir + '/cpu.stat'):
        if l.startswith('usage_usec'):
            return int(l.split()[1])
    return 0


def record(rows):
    """Append result rows to bench/results.json (a JSON list)."""
    try:
        data = json.load(open(RESULTS))
    except (OSError, ValueError):
        data = []
    today = str(datetime.date.today())
    for r in rows:
        r.setdefault('date', today)
        r.setdefault('round', 1)
        r.setdefault('browser', 'lite')
        r.setdefault('power_profile', power_profile())
        data.append(r)
    with open(RESULTS, 'w') as f:
        json.dump(data, f, indent=1)


def median(v):
    v = sorted(v)
    n = len(v)
    return None if n == 0 else (v[n // 2] if n % 2 else (v[n // 2 - 1] + v[n // 2]) / 2)


def pct(v, p):
    v = sorted(v)
    return None if not v else v[min(len(v) - 1, int(round(p / 100 * (len(v) - 1))))]
