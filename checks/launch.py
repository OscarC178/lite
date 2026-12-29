"""Start Lite as a transient unit for the integration checks.

One launch line that works with both real `systemd-run --user` and the cloud stand-in
(cloud/shim/systemd-run, used through cloud/run-headless.sh):
  - properties are spelled `-p NAME=VALUE` (the shim rejects `--property=`);
  - memory limits are in megabytes (the shim reads `MemoryMax=<n>M` only);
  - `--` comes before the program (the shim needs it to find the command);
  - the launcher is started without waiting: real systemd-run returns at once, the shim
    stays until its child ends, so a blocking call would never reach the socket checks.
"""
import subprocess as sp
import time

# The limits run.sh gives the everyday browser.
CGROUP_PROPS = ("Delegate=yes", "MemoryMax=2048M", "MemorySwapMax=512M")


def start(unit, setenvs, argv, props=()):
    """Start `argv` as unit `unit`. `setenvs` are "--setenv=NAME=VALUE" strings.

    Returns the launcher process; hand it to reap() in a `finally`. Raises
    CalledProcessError when the launcher fails straight away (bad unit, no user manager).
    """
    cmd = ["systemd-run", "--user", "--unit", unit, "--quiet"]
    for p in props:
        cmd += ["-p", p]
    cmd += list(setenvs) + ["--"] + list(argv)
    launcher = sp.Popen(cmd)
    # Real systemd-run exits within a moment; the shim keeps running. Either is fine,
    # an early non-zero exit is not.
    end = time.time() + 1.0
    while time.time() < end:
        rc = launcher.poll()
        if rc is not None:
            if rc != 0:
                raise sp.CalledProcessError(rc, cmd)
            break
        time.sleep(0.05)
    return launcher


def reap(launcher):
    """Stop and collect the launcher. Call after the unit itself has been stopped."""
    if launcher is None:
        return
    if launcher.poll() is None:
        launcher.terminate()
        try:
            launcher.wait(timeout=5)
        except sp.TimeoutExpired:
            launcher.kill()
            launcher.wait()
