# lite on Ubuntu in a cloud session: what works

Measured 2026-12-24 in one Claude Code cloud session. Short answer: lite builds with no
source change for Ubuntu, and all nine named checks pass here once two small stand-in
scripts replace systemd. What cannot be tested here is anything that reads memory figures
from lite's cgroup.

```
cloud/setup.sh                                    # packages, build, unit tests (idempotent)
cloud/run-headless.sh -- target/release/litectl look https://example.org
cloud/run-headless.sh -- python3 checks/test_prod8_urls.py /tmp/urls.json
cloud/run-headless.sh                             # lite in front, through run.sh
```

## Environment (brief step 1)

| Fact | Found |
|---|---|
| Distro | Ubuntu 24.04.5 LTS (noble) |
| CPU / cores / RAM | x86_64, 4 cores, 15 GB, no swap (so no zram) |
| Free disk | 60 GB |
| Root | yes (uid 0) |
| apt install | works (archive.ubuntu.com reachable) |
| crates.io | reachable; Rust already installed (rustup, cargo 1.97.0 stable) |
| systemd | none. PID 1 is `process_api`; `systemctl --user` and `systemd-run --user`: `Failed to connect to bus: No medium found` |
| cgroup v2 | mixed setup: v1 controllers under `/sys/fs/cgroup/*`, v2 at `/sys/fs/cgroup/unified`. v2 is writable (mkdir, `cgroup.procs`, `cgroup.freeze`, `cgroup.kill`) but its `cgroup.controllers` holds only `hugetlb`: **no memory controller in v2**. Memory is on v1, in use by the session's own sandbox, so it cannot be moved |
| Headless Wayland | sway 1.9, weston 13.0.0 and cage 0.1.5 all start headless (`WLR_BACKENDS=headless WLR_RENDERER=pixman`; `weston --backend=headless`). sway is used |
| GPU | none (`/dev/dri` missing); GTK's GL renderer runs in software (Mesa warnings in the log are harmless) |
| WebKitGTK 6.0 | `libwebkitgtk-6.0-dev` 2.52.6-0ubuntu0.24.04.2; GTK `libgtk-4-dev` 4.14.5 |
| Network | through a proxy with an allowlist of hosts. `example.org` was blocked (HTTP 403 from the proxy) until the owner allowed it on the environment; other sites need the same. WebKit uses the proxy and its certificate with no extra setting |
| D-Bus | no session bus (GTK and a11y warnings only; nothing failed for lack of it) |

## Build (step 2)

- Packages installed: `libgtk-4-dev libwebkitgtk-6.0-dev sway` with
  `--no-install-recommends` (about 250 packages with dependencies, 15 s);
  `pkg-config` and `build-essential` were already in the image. `weston`, `cage` and
  `dbus-user-session` were installed only to try them; setup.sh leaves them out.
- `cargo build --release`: clean build **1 min 39 s** (user 3 min 55 s). `cargo test`:
  1 min 7 s more, **38 passed, 0 failed** (34 + 4).
- Source changes needed to compile on Ubuntu: **none**. Ubuntu's WebKitGTK (2.52) and GTK
  (4.14) meet the `v2_50` and `v4_14` features in Cargo.toml.

## Run (step 3)

Smallest way, no systemd at all (`LITE_HEADLESS_DIRECT=on cloud/run-headless.sh`): a
headless sway, then `target/release/lite` with `XDG_RUNTIME_DIR`, `WAYLAND_DISPLAY`,
`LITE_RUNTIME_DIR`, `LITE_PROFILE` and `GSK_RENDERER=gl` set. lite says `no delegated
cgroup ... tabs will sleep but never freeze`. Lost that way: the memory cap, tab cgroups
(so freezing, per-tab memory, leftover clean-up, the container memory figure and the
budget that depends on it), and the guarantee that nothing outlives lite. `litectl` works.

Better way, used for the checks (the default of `cloud/run-headless.sh`): `cloud/shim/`
holds a `systemd-run` and a `systemctl` that do just what `run.sh` and the tests ask for.
`run.sh` is unchanged. Each unit gets a cgroup v2 folder (`/sys/fs/cgroup/unified/<unit>.service`),
lite runs in a private mount namespace where v2 sits at `/sys/fs/cgroup`, and
`LITE_CG_NOMEM=on` lets lite go on without the v2 memory controller.

| Feature | With the stand-ins |
|---|---|
| Tab cgroups (`main/`, `t1/`...), web process placed in its tab's group | works |
| Killing a tab's group, leftovers, everything dies with lite, `systemctl --user stop` | works |
| Hard memory cap (`MemoryMax`) | enforced by a cgroup v1 memory group (a 300 MB allocation under a 100 MB cap was killed). lite cannot see it: no `memory.events`, so no "out of memory" wording in crash notes |
| lite's container memory figure, `memory.reclaim`, `MemoryHigh`, fast pressure rule | **not available** (`mem` shows `mb: 0.0`; `pss_mb` is right) |
| Tab freezing | **not seen**. `cgroup.freeze` exists, but with the container figure at 0 the budget never asks; with `LITE_MEM_ONE=off LITE_FREEZE_MB=1` hidden tabs went to sleep, none froze. Not looked into further |
| Sleep, wake, session restore, agents' sessions, dialogs, forms | work |
| Screenshots (`shot`) | work (software drawing) |
| Compressed swap figures | no swap here |

`litectl look https://example.org` with a private `LITE_RUNTIME_DIR` and `LITE_PROFILE`
under /tmp: works (started lite by itself, whole page in 3.9 s). Also read:
`pypi.org/project/requests/` and `github.com/rust-lang/rust` (text fine; GitHub drew
unstyled because its asset host is not on the allowlist).

## Checks (step 4)

All run as `cloud/run-headless.sh -- python3 checks/test_X.py OUT.json`.

| Script | Passed | Time |
|---|---|---|
| test_prod8_urls | 6 / 6 | 38 s |
| test_prod8_small | 7 / 7 | 22 s |
| test_prod8_restore | 2 / 2 | 28 s |
| test_prod8_crash | 5 / 5 | 19 s |
| test_prod6_small | 11 / 11 | 23 s |
| test_prod5_pin | 12 / 12 | 27 s |
| test_prod5_stale | 16 / 16 | 104 s |
| test_prod6_sessions | 6 / 6 (first run 3 / 6, see below) | 311 s |
| test_prod6_abort | 3 / 3 (2,682 burst commands, 297 slow starts, no abort) | 216 s |

No failure came from the environment. One came from the code:

- **test_prod6_sessions, first run 3 / 6: lite aborted.** `thread 'main' panicked at
  .../slice/sort/shared/smallsort.rs:854: user-provided comparison function does not
  correctly implement a total order`, inside the ping callback, right after a sweep had
  ended seven web processes. Cause: `all.sort_by_key(|p| start_time(*p))` in
  `src/tabs.rs` reads `/proc/PID/stat` on every comparison; a process ending during the
  sort changes its key to `u64::MAX`, and current Rust panics on that. It can happen on
  any machine. Fixed (below); the rerun passed 6 / 6. The seven scripts above it ran
  before this fix and were not run again; test_prod6_abort ran after it.

Absolute paths: none of the nine scripts has one. `tests/lite.py` (which they all use)
called `~/Work/ai-workstation-lab/bin/ramguard`, a program outside this
repository; it is now skipped when missing. `test_prod6_sessions` reads `memory.current`
only for a peak figure and ignores its absence. Test output goes to `tmp/run/` (ignored
by git).

## Source changes

| File | Change | Why |
|---|---|---|
| `src/cgroup.rs` | `LITE_CG_NOMEM=on` (off by default): go on when `+memory` cannot be turned on for the tab groups | this host's cgroup v2 has no memory controller; without it lite gave up all cgroup use |
| `src/tabs.rs` | two `sort_by_key` -> `sort_by_cached_key` | the abort above; a bug fix, not an Ubuntu matter |
| `tests/lite.py` | `LITE_RAMGUARD` names the ramguard program; skipped when the file is missing | laptop-only path |

Nothing was removed and `run.sh` is untouched.

## Can this kind of test move to the cloud?

| Kind | Answer | Note |
|---|---|---|
| Build | **yes** | 1 min 39 s clean, no changes; x86_64 here, aarch64 on the laptop |
| Unit tests | **yes** | 38 / 38 |
| Functional checks | **yes** | all nine pass through the stand-ins; local test pages need no network |
| Several agents sharing | **yes** | test_prod6_sessions 6 / 6 (3 agents, a disruptor and a person, 5 minutes) |
| Crash bursts | **yes** | test_prod8_crash 5 / 5, test_prod6_abort 3 / 3; and the faster machine found a new abort |
| Memory-cap tests | **partly** | the hard cap kills as it should, but lite's own figures, budget, freezing under pressure, `memory.reclaim`, `MemoryHigh` and compressed swap cannot be tested: no v2 memory controller, no swap. Keep these on the laptop |
| Real-site loads | **partly** | pages load and read, but each host (and each host its pages pull from) must be on the environment's allowlist, there is no GPU, and clicks are untrusted as everywhere |

## For the next session

- Run `cloud/setup.sh` first (a new container has none of the packages; about 3 minutes with tests).
- After a container restart the sway process is gone; `run-headless.sh` notices and starts a new one.
- `/sys/fs/cgroup/unified` layout and the missing memory controller are facts of this
  host, not of Ubuntu: on an Ubuntu machine with real systemd, plain `./run.sh` should do.
  That was not tested.
