# lite on macOS (Apple silicon)

lite builds and runs on macOS with the same commands as on Linux. The GTK window and all of
lite's own code are the same; `src/wk.rs` stands in for the `webkit6` crate and drives
Apple's WKWebView. Tested only on GitHub's Mac runners (macOS 15.8.3, virtual Apple M1 with 3
cores or M2 Pro with 5, no graphics chip, GTK 4.24.2), never on a Mac someone sits at.

**Runs on this repository, 26 December.**
- Run 51950861026 (the build before web tests 29 and 30): passed. Build; 35 and 4 unit tests;
  smoke, with upload, download, `shot`, a cookie kept over quit, and nothing left after
  `kill -9`; window; 16 of 16 fixed tasks (22 s and 19 s); timing twice. In 3 s a hidden page
  got "275 ticks 90 frames". This is the first Mac run of the fixes listed under "Changed
  after QA"; of those it exercised `upload`, the `mem` wording and the unit tests only.
- Run 51952461809 (the next build): smoke failed on one line. Two WebKit processes (a page
  one and a network one) were still there 10 s after `kill -9` of lite; 8 were counted as
  lite's, against 3 in the run before, so some may have been left by the earlier `quit`.
  The smoke test now reports the two cases apart. Every other smoke line passed, and the
  fixed tasks passed. The longer checks were cancelled with the failure.
- Run 51954971991 (web tests 31 and 32 in): the checks ran, 371 of 385. Six failures are on
  the list as failing on Linux too. Seven were new. Five of them were one fault: the first
  `look` after a start was answered with a blank page (fix10 three checks, prod3_targets,
  prod5_stale), because WKWebView runs lite's script in about:blank; fixed since, and that
  fix has not run on a Mac yet. fix7c and fix7d are over time limits set on Linux and are
  now on the list as Mac-only. One is open: prod5_pin B2, a tab called asleep while a
  command worked in it. The main job of this run was cancelled before it got a machine.
- Still not shown on a Mac: `login`, the form-resend guard, a parent of litectl dying, the
  crash-report stand-in finding a real report, and the 39 check files on the newest build.

**State.** The last commit seen passing on a Mac is `350d832` (run 51881742804). The commit
after it, `e8543f3`, has **not run on a Mac**: GitHub refused to start its jobs ("recent
account payments have failed or your spending limit needs to be increased"). An independent
review then found faults in the port; their fixes are listed under "Changed after QA, not yet
run on a Mac". All of this type-checks for the Mac and passes its unit tests on Linux.



## Run on the Linux fixes through site test 61, 27 December (`316366c`, run 52075422597)

Everything below ran on GitHub's hosted Apple-silicon Mac; nothing was only type-checked.

- Build, unit tests 35 and 4: passed. `SMOKE: passed`. `QUITS: 8 of 8 rounds left nothing`.
  `WINDOW ok` (6 of 6). Fixed tasks: 8 of 8 in 19 s and 8 of 8 in 18 s.
- Checks: 150 of 151, 94 of 96, 135 of 138 = 379 of 385, no new failure (the second group
  ran on its second attempt: GitHub cancelled the first for lack of a machine).
- Timing, two passes (ms), Linux the same day in brackets: small look 175, 187 (165);
  small click 81, 61 (53); small fill 75, 56 (55); small steps x5 382, 286 (252); big
  look 262, 257 (234); big click 133, 136 (131); big fill 143, 136 (139); big steps x5
  587, 628 (615).
- Not in this run: the Linux fixes of site tests 63 to 66 (lost click on an emptied page,
  clipped range inputs, headings in inner blocks, links in a scrolled menu, a load that
  never ends, shadow-tree transitions, non-ASCII names). No real Mac; no AI driving the
  Mac build on public sites.

## Run on the Linux site-test fixes, 27 December (`83f58d6`, run 52052165856)

The Linux fixes from site tests 37 to 52 were copied onto this branch and run on GitHub's
hosted Apple-silicon Mac. Everything below ran there; nothing was only type-checked.

- Build, unit tests 35 and 4: passed. `SMOKE: passed`. `QUITS: 8 of 8 rounds left nothing`.
  `WINDOW ok`. Fixed tasks: 8 of 8 in 20 s and 8 of 8 in 18 s.
- Checks: 149 of 151, 94 of 96, 135 of 138 = 378 of 385, no new failure. The third group
  needed three attempts: GitHub cancelled the first for lack of a machine; the second
  failed one timing comparison (`test_prod9_polish` P3, tab-switch median 239 ms against
  18 ms with the same build's other setting; the "off" side's own 90th percentile was
  304 ms); the third passed it.
- Timing, two passes (ms), Linux the same night in brackets: small look 189, 180 (166);
  small click 80, 79 (54); small fill 61, 66 (56); small steps x5 378, 362 (256); big
  look 244, 268 (238); big click 151, 167 (135); big fill 132, 130 (151); big steps x5
  735, 630 (664).
- Not in this run: the Linux fixes from site tests 54 to 58 (fill's read-back, the
  size-observer stand-in, slider keys, the 0 s animation end). No real Mac; no AI driving
  the Mac build on public sites.

## Build and run

```
brew install gtk4 pkgconf
cargo build --release
target/release/litectl look https://example.com     # starts lite itself, as on Linux
```
macOS 14 or later. `run.sh` and `cloud/run-headless.sh` hand over to `cloud/mac/run.sh`.
Command works as Ctrl in the window (Command+T, W, L...).

## Test results

Run 51881742804, commit `350d832`, unless said otherwise.

| Test | Result |
|---|---|
| 1. `cargo build --release`, `cargo test --release` | Both succeed; 34 of 34 and 4 of 4 unit tests (35 and 4 since) |
| 2. `recipes.py`, `recipes2.py` | 8 of 8 (18 s) and 8 of 8 (17 s) |
| 3. `bench.py`, twice | Both print their line (table below) |
| 4. `checks/test_*.py` | 376 of 385 in 39 files; 3 more files left out as Linux only |
| 5. example.com; Wikipedia "WebKit" `--for KHTML` | Both give the page's text (0.4 s and 2.5 s) |
| Window, real mouse and keys (`cloud/mac/window.sh`) | Typing in a field, a button, the address bar by keyboard, reload after a crash: 4 of 4 |

### Speed (median ms per command)

| Command | Mac, run 1 | Mac, run 2 |
|---|---|---|
| Small page: look | 182 | 173 |
| snapshot | 8 | 5 |
| read | 7 | 5 |
| find | 7 | 6 |
| query | 7 | 5 |
| click (nothing happens / page changes) | 70 / 65 | 68 / 70 |
| fill | 63 | 69 |
| five clicks in `steps` | 324 | 337 |
| Large page (6,000 elements): look | 245 | 243 |
| snapshot | 22 | 22 |
| read | 10 | 9 |
| find | 7 | 8 |
| query | 11 | 12 |
| click (nothing happens / page changes) | 82 / 82 | 86 / 94 |
| fill | 82 | 94 |
| five clicks in `steps` | 400 | 440 |

Linux figures for the same commit: `cloud/mac/linux-baseline.txt`, from a fresh run (another
job adds the file). The two machines differ, so a comparison is of the products as run, not
of the engines. First command with lite not running: about 2 s.

### Checks, file by file

All pass: fix6 21, fix6c 4, fix7 16, fix7b 5, fix8 17, fix9 16, prod1_history 29,
prod1_tab 6, prod2_stall 11, prod3_mem 4, prod3_replies 13, prod4_replies 25, prod4_site 4,
prod4_stall 4, prod4_targets 14, prod5_abort 7, prod5_errors 9, prod5_hangs 7,
prod5_names 8, prod5_pin 12, prod5_sigterm 4, prod5_stale 16, prod6_small 11,
prod8_crash 5, prod8_restore 2, prod8_small 7, prod8_urls 6, prod9_abort 3, prod9_human 3,
prod9_small 5.

| File | Passed | What fails |
|---|---|---|
| fix5 | 26 of 27 | a shown name held elsewhere: 5.3 s, limit 3 s |
| fix6b | 3 of 4 | closed menu's item: 5.9 s, limit 3 s |
| fix10 | 14 of 15 | `snapshot --ids` as two words |
| prod3_targets | 16 of 17 | `click 3` when "3" is also a name |
| prod3_session | 11 of 12 | `LITE_RESTORE=always` after a clean quit |
| prod6_sessions | 5 of 6 | refusals 5.1 %, limit 5 % |
| fix7c | 3 of 4 | a missing word: 7.5 s, limit 6.3 s |
| fix7d | 2 of 3 | a refused Next: over its 1.6 s limit (2.0 s in run 51880920171) |
| prod9_polish | 2 of 3 | wants `pss_mb` in `mem`, which was missing; added in `e8543f3`, not run |

Which of these fail on Linux too: `cloud/mac/linux-baseline.txt`. The first six are listed in
`cloud/mac/known-failures.txt` as failing there as well, and do not fail the Mac job; check
the list against the baseline when it is there. fix7c and fix7d time the first command after a
start; in the log of fix7d about 0.9 s of it is WebKit starting its first page process. That
this is also the reason for fix7c is a guess.

Also in that run's log:
- **Hidden pages get almost no animation frames**: in 3 s, "217 ticks 1 frames" (a 10 ms timer
  ran 217 times, `requestAnimationFrame` once). A page that draws or loads from its frames
  stands still until its tab is shown.
- `tab 8: no frame drawn 3000 ms after the switch; answering anyway (page may be frozen)`, twice
  in prod9_polish: a switch to a tab can take the full 3 s. Not explained.
- `quit: a process never connected; stopping anyway @3.077` (prod3_session): a quit while a tab
  is still starting takes 3 s.

Left out: prod4_mem and prod9_mem (cgroup memory caps), prod6_abort (stops WebKitGTK's
processes mid-start through `/proc`). To run the rest, the tests got stand-ins for
`systemctl`, `coredumpctl`, `setsid` and `timeout` (`cloud/mac/shim`), and prod8_crash and
prod9_abort find a page's process through `litectl mem`. In the run above the stand-in for
`coredumpctl info` gave nothing, so prod9_abort's "no core of lite itself" could not fail: it
passed there without showing anything.

## Evening of 26 December: branch `mac-first-read` (not merged; main is paused)

Run 51995683349 on `5566762`, GitHub's hosted Mac (virtual Apple M1, 3 cores, macOS 15),
all four jobs got a machine:

| What | Result |
|---|---|
| Build, unit tests | pass (35 + 4) |
| Functional checks, three groups | 150 of 151, 94 of 96, 134 of 138: **378 of 385, no new failure**; the 7 are the listed Linux-only or Mac-timing ones |
| Fixed tasks | 8 of 8 in 21 s and 8 of 8 in 19 s (Linux 17 s, 15 s) |
| Window test (real clicks and keys) | 6 of 6 |
| Smoke | every line but one: a page process and the network process were alive 10 s after `quit` |
| Traced first read (`cloud/mac/first.sh`) | the page, not a blank one, in 3 of 3 |

Timing, ms, two passes, against Linux the same evening (this container, same commit's
source): small look 207, 211 (173); small click 62, 87 (56); small fill 85, 62 (56); small
steps x5 334, 331 (260); big look 315, 276 (233); big click, no change 130, 145 (119); big
click, change 185, 178 (132); big fill 156, 154 (145); big steps x5 846, 1131 (658); reads
8 to 59 (4 to 30). The earlier run on the same branch (`4e1ef01`, run 51985865987) was
quicker: small steps x5 291, 292; big steps x5 722, 831; small click 54 to 64. The hosted
Mac's timings move 20 to 40% between runs, so: clicks and reads on small pages are within
about 10 to 30% of Linux, large-page steps 10 to 70% slower depending on the run.

**The blank first read is fixed on this branch.** The trace showed the cause: on a cold
machine WebKit's page process took over a second to start; until then WebKit said "not
loading" and reported nothing about the load asked for, and lite's read gave up after 1 s
with a blank page or "did not arrive". Three changes, all Mac-only: a load asked for and
not yet reported counts as loading (10 s at most); what WebKit says about a load that a
later `load_uri` replaced is dropped; a blank commit while a web address is awaited is
not taken for its arrival. Check group 1, which failed on this in every earlier run,
passed twice' worth of its files (fix10, prod5_errors, prod3_replies) in this run.

**Still open on the Mac:**

- Processes left after `quit`: 1 run in 4 on this branch (two processes started in lite's
  first second; they are not in the list lite keeps, or the 5 s shell did not end them).
  Cookie survival and "nothing left after kill -9" passed in all four.
- Timing spread on the hosted machine is wide; a real Mac has not been measured.
- No AI has driven the Mac build on public sites.

## Final state of the branch, 26 December 23:10 UTC (`07631d4`)

Every Mac job passes on GitHub's hosted Mac (virtual Apple M1, macOS 15):

| What | Result | Run |
|---|---|---|
| Build, unit tests | pass (35 + 4) | 52021575518 |
| Smoke | every line passes | 52021575518 |
| Quit, eight rounds (`cloud/mac/quits.sh`) | 8 of 8 left nothing; 8 of 8 in the run before too | 52021575518, 52020433463 |
| Window test | 6 of 6 | 52021575518 |
| Fixed tasks | 8 of 8 in 21 s, 8 of 8 in 19 s (Linux 17 s, 15 s) | 52021575518 |
| Functional checks (same `src` as `a3e4c75`) | 150 of 151, 94 of 96, 134 of 138: **378 of 385, no new failure** | 52010189845, 52014583299 |

**"Processes left after quit" was a fault of the test, not of lite.** The test counted
every WebKit process started since it began. macOS's own SoftwareUpdateNotificationManager
starts a set of three (two page processes and a network process) every so often; those
were the ones "left". The tests now ask macOS which program answers for each process and
count only lite's. lite's own list at quit matched its processes in every round.

Timing, ms, two passes (Linux the same evening in brackets): small look 179, 202 (173);
small click 55, 85 (56); small fill 54, 69 (56); small steps x5 265, 377 (260); big look
229, 294 (233); big click, no change 135, 135 (119); big click, change 143, 166 (132); big
fill 123, 143 (145); big steps x5 628, 810 (658). Over the five runs of the evening the
better pass is within 0 to 15% of Linux on every line; the worse pass is up to 45% slower
(the hosted machine shares its three cores).

**Speed verdict: near enough to Linux.** On the steps an agent repeats most (open, click,
fill, five steps in one command) the Mac's better pass is within 5% of Linux and its fixed
tasks take 3 to 4 s longer over a 15 to 17 s run. The worse pass is slower by up to about
50%, which is the hosted machine's own spread, not a Mac fault that was found.

**Linux end state for this work.** Linux site testing ended on 26 December by the owner's
side pausing it, not by reaching its target: 36 public sites tested, the last two at full
page width (bulma.io clean; picocss.com with two faults open: one stale read after a
side-menu click, seen once and not reproduced; a modal's close reply arriving during its
closing animation). The "three clean tests in a row" count stands at 0 of 3. The Linux
check suite is unchanged at 369 to 371 of 382, fixed tasks 16 of 16.

Reviews: a separate QA pass (four defects, fixed in `cb66022`) and a second engineering
pass by another model (fragment loads, whose event ends a wait, list pruning; fixed in
`a3e4c75`). Both read the code only.

Not shown: a real Mac (only the hosted virtual one); an AI driving the Mac build on public
sites; the second pass's untested suspicions (a `look URL#part` of the page already shown;
the 0.65 s late first script answer on a cold start). The branch is not merged into main.

## Late evening, 26 December: after the separate QA pass (`c57bc1c`)

A separate reviewer read the branch's Mac changes and found four defects, all fixed in
`cb66022`: a load was treated as replaced as soon as the next was asked for, though a
refused load, a download or a #fragment leaves the old one running (now replaced only once
the next starts); a load WebKit never reports on was waited for 10 s (now cleared on a
refusal, a download, a stop and a process end); the blank-commit guard could swallow a real
`about:blank` (now only in a new tab's first 5 s); and WebKit processes whose view had gone
by quit were in no list (now every one ever seen is kept and ended at quit).

Run 52003280171 on `c57bc1c`, hosted Mac (virtual Apple M1):

| What | Result |
|---|---|
| Build, unit tests | pass (35 + 4) |
| Functional checks | 149 of 151, 94 of 96, 135 of 138: **378 of 385, no new failure** |
| Smoke | **every line passes**, "nothing of WebKit's is left 10 s after quit" and the cookie included |
| Window test | 6 of 6 |
| Fixed tasks | 8 of 8 in 21 s, 8 of 8 in 18 s (Linux 17 s, 15 s) |

Timing, ms, two passes (Linux the same evening in brackets): small look 181, 181 (173);
small click 65, 82 (56); small fill 57, 64 (56); small steps x5 268, 353 (260); big look
249, 283 (233); big click, no change 133, 142 (119); big click, change 148, 164 (132); big
fill 126, 117 (145); big steps x5 654, 824 (658). The first pass is within 5% of Linux on
all but single clicks (about 15% slower); the second pass is 10 to 35% slower. The hosted
Mac's own spread is that wide.

Not shown: the quit fix passed in this one run; the fault it cures appeared in 1 run of 4
before, so one pass does not prove it. No real Mac has been measured. No AI has driven the
Mac build on public sites. The branch is not merged: main is paused at the owner's side.

## 27 December: the branch with the Linux fixes through site test 96 (`e846aed`)

All on GitHub's hosted Apple-silicon Mac (a shared virtual machine; no real Mac was used).
The branch `mac-first-read` is not merged into main.

| Run | Source | Build, unit, smoke, quits, window, recipes | Checks (three groups) |
|---|---|---|---|
| 52108103966 | `646d3f3` (fixes through test 85) | cancelled by GitHub (no machine) | 149/151, 94/96, 135/138: 378 of 385, no new failure |
| 52111852924 | `2695e05` (through test 88) | passed | group 1: 88/96 with 6 new failures (below); groups 0 and 2 cancelled |
| 52112836430 | `a8e4ab5` (through test 91) | cancelled | group 0: 149/151, no new failure; groups 1 and 2 cancelled |
| 52116517614 | `e846aed` (through test 96) | passed | group 1: 94/96, no new failure; groups 0 and 2 cancelled |

"Passed" for the build job means: unit tests 35 and 4, smoke test, quit test 8 of 8 rounds,
window test 6 of 6, recipes 8 of 8 twice (19 to 20 s and 18 s; Linux 17 s and 15 s).

The 6 new failures of run 52111852924 were all in `test_prod3_replies.py` and had one cause:
the alert that the file's first check opens was still open after `dialog dismiss`, and every
later read was refused. Linux passes that file 13 of 13, the same group passed on the runs
before and after, and it was not seen again. Cause not found: counted as a one-off, not
cleared.

Speed, two passes of `bench.py` in each run, median ms per command (Linux on the same day,
in the cloud container, in the last column):

| Command | 52111852924 | 52116517614 | Linux |
|---|---|---|---|
| small page: look | 190, 196 | 191, 189 | 165 |
| small page: click that changes the page | 61, 59 | 62, 62 | 53 |
| small page: fill | 59, 59 | 85, 64 | not listed here |
| small page: five clicks in one command | 309, 263 | 346, 277 | 255 |
| 6,000-element page: look | 263, 261 | 353, 286 | 255 |
| 6,000-element page: click that changes the page | 164, 156 | 215, 181 | 105 to 140 |
| 6,000-element page: five clicks in one command | 740, 731 | 885, 904 | 535 to 690 |

So the Mac build is 10% to 20% slower than Linux on the small page and up to about 50%
slower on a click on the large page, on a shared virtual machine whose own runs differ by
up to 20%.

Not on a Mac yet: the Linux fixes of site test 97 (hover on an aria-disabled control; the
memory limit per web process is Linux only). No AI has driven the Mac build on public sites.

## Runs of 26 December, afternoon (where the Mac build stands)

All on GitHub's hosted Mac (virtual Apple M1, 3 cores, macOS 15). Several jobs were
cancelled by GitHub for lack of a machine; those are not failures of the build.

| Run | Commit | What ran | Result |
|---|---|---|---|
| 51966647555 | `1ae4b00` | build, unit, smoke, window, fixed tasks, timing | all passed: 35+4 unit tests, every smoke line, window 6 of 6, fixed tasks 8 of 8 (20 s) and 8 of 8 (18 s) |
| 51967696892 | `1ae4b00` | the same, and one check group | smoke failed one line: a page process and the network process alive 10 s after `quit`; check group 2: 135 of 138, no new failure |
| 51970946069 | `9d1a7ba` | build, smoke, check group 1 | quit fix by "responsible process" compiled and did nothing (same line failed); group 1: 92 of 96, 2 new |
| 51973840637 | `54fa75b` | build, smoke, window, fixed tasks, timing, groups 0 and 1 | "nothing left after quit" passed, but "a cookie outlives quit" failed (the network process was ended before it wrote the cookie); window 6 of 6; fixed tasks 16 of 16 (20 s, 19 s); group 0: 149 of 151, 1 new; group 1: 93 of 96, 1 new |
| 51975394153 | `e27fa14` | groups 0 and 1 only (the build job got no machine) | group 0: 149 of 151, no new failure; group 1: 89 of 96, 5 new |

Timing on `54fa75b`, two passes, ms (Linux the same afternoon in brackets): small look 183,
204 (167); small click 61, 71 (54); small steps x5 266, 304 (258); big look 257, 258 (237);
big click, no change 110, 104 (120); big click, change 158, 159 (131); big fill 124, 125
(143); big steps x5 786, 764 (640); reads (snapshot, read, find, query) 8 to 25 (4 to 14).

**Not working on the Mac as of `e27fa14`:**

- **The first read after a start can come back as `about:blank`.** Every "new" failure in
  group 1 across these runs is this one fault in different clothes: fix10's first `look …
  snapshot`, its form that follows, prod5_errors' dead host (a blank page, exit 0, where an
  error is due), prod5_stale's first slow page. It comes and goes from run to run (group 0
  had it once in two runs, group 1 in all three). Two guards in `drive.rs` (a blank page
  answering for a web address is "not arrived" for 3 s) did not cure it. The cause is not
  known. `cloud/mac/first.sh` is a traced first read added to the workflow to find it; it
  has **not run yet** (its job got no machine).
- **Quit.** `e27fa14` ends page and graphics processes at quit and gives the network process
  5 s (a shell that outlives lite ends it then). This version has **not been seen on a
  Mac**: the build job that would run smoke on it was cancelled. `54fa75b` before it is
  known to lose a cookie at quit. If the next Mac smoke run fails either quit line, take
  `note_webkit_helpers` and `end_webkit_helpers` out of `wk.rs` and `tabs.rs`: without them
  (`1ae4b00`) smoke passed once and left two processes behind once.
- prod4_stall's set-up line failed once (run 51970946069) and not in the other runs.
- No separate QA pass has read these last four commits.

So: built and passing its smoke, window and fixed-task tests on `1ae4b00`; clicks and
steps on small pages within about 15% of Linux and large-page steps about 20% slower; not
yet verified on the newest code, with one known intermittent fault (blank first read).

## How it works

- **Same shape as `webkit6`.** `main.rs` makes `webkit6::X` mean `src/wk.rs`'s `X`. The
  other files needed a few `cfg` gates. `src/plat.rs` holds the system calls that differ.
- **The page in the window.** `WebView` is an empty GTK widget. The WKWebView is a subview
  of the window's content view, laid over that widget while it is shown. Otherwise it waits
  in a window that is never opened, where the page runs as a hidden one: timers and CSS
  animations run there, animation frames hardly do (see the log lines above).
- **Main loop.** WebKit calls back inside the NSApplication loop, where GLib does not see
  new timers; every callback wakes GLib when it ends.
- **GTK draws with its plain renderer** (`GSK_RENDERER=cairo`). With OpenGL in software, as
  on the runner, its GL one took 14 s to build shaders at each start.
- **Private WebKit calls.** Used where Apple has no public one, each only if the running WebKit
  has it. They rule out the App Store, and a macOS update could change them; the effect would be
  a missing function, not a failed start. All of them:

  | For | Calls |
  |---|---|
  | Requests for `net` | `_setResourceLoadDelegate:` and its four `webView:resourceLoad:...` callbacks; `resourceLoadID`, `resourceType`, `parentFrame` of `_WKResourceLoadInfo` |
  | Requests the filters stopped | callback `_webView:contentRuleListWithIdentifier:performedAction:forURL:`, `blockedLoad` |
  | Ending a page's process, closing a page | `_killWebContentProcess`, `_close` |
  | Process numbers, for memory | `_webProcessIdentifier`, `_gpuProcessIdentifier`, `_networkProcessIdentifier` |
  | Saved tab history | `_sessionState`, `_restoreSessionState:andNavigate:` |
  | Is this load the Back or Reload lite asked for? | `_mainFrameNavigation` |
  | Sound | `_isPlayingAudio` (also watched), `_setPageMuted:` |
  | "Leave this page?" | callback `_webView:runBeforeUnloadConfirmPanelWithMessage:...` |
  | Error pages | `_loadAlternateHTMLString:baseURL:forUnreachableURL:` |
  | Hidden pages, camera list | `_features` with `key`, `_setEnabled:forFeature:`, `_setPageVisibilityBasedProcessSuppressionEnabled:` |
  | Back/forward cache | `_setUsesPageCache:` |
  | Developer extras (`--debug`) | `_setDeveloperExtrasEnabled:` |
- `LITE_WK_LOG=on` logs what WebKit says and when.

## Gaps against Linux

- **No freezing and no hard memory cap** (no cgroups). Tabs sleep. The 2 GB limit
  (`LITE_MEM_MAX_MB`) is kept only by putting hidden tabs to sleep, so one huge page can
  pass it.
- **Memory figures** are macOS "footprints" of lite and WebKit's processes. No split into
  file, shared and swapped memory; `cg_mb` is empty, `mem` gives `mb` and `pid` per tab. The
  fields `pss_mb` and `pss` hold the footprint too, not a Pss; `figure` says so.
- **If lite is killed** nothing of lite's own cleans up; WebKit's processes should end by
  themselves. Not checked.
- **`net`:** files WebKit already had in memory are not listed. The Accept header is made up
  from from the kind of request (only page, image and style are told apart). Until the fix below,
  images were not known as such and fonts were called images.
- **`scripts` and texts of failed replies** come from a copy of the page WebKit makes. Texts
  of fetch/XHR replies, and of scripts the page has removed, are not in it.
- **`console`** has the page's errors seen by lite's own script, not WebKit's extra lines
  (such as a refused cross-site request). `--debug` does not add `console.log`.
- **Cookies and site data** are kept by macOS under `~/Library/WebKit`, not in the profile
  folder; the profile holds only the store's number (`data/store-id`). Deleting a profile
  leaves that data. `LITE_COOKIES=memory` keeps nothing at all, site storage included.
- **No effect:** `LITE_PROXY`, `LITE_TEST_CERT`, the cache model, smooth scrolling,
  `LITE_GPU`, download overwrite.
- **Dialogs nobody answers** (a person at the window, no agent) use the macOS alert.
- **Boxes over a page:** while lite shows its own box ("This page crashed"), the page is
  hidden, not dimmed; a bar along the top moves the page down.
- **Looks:** the tops of some letters are cut off in the address bar and tab names on the
  runner's 1x screen. Not tried on a Retina screen.

## Not sure of

- Uploads, downloads, `login`, a cookie surviving a restart, what a `shot` shows, and the
  processes left after `kill -9`: never seen to work on a Mac. `cloud/mac/smoke.sh` now tests
  all but `login`; not yet run there.
- A Mac with a graphics chip, a Retina screen, several screens, full screen, other keyboard
  layouts, trackpad gestures, sound, sites that need a sign-in.
- After a click the menu bar still said "Finder" though the keys reached lite; lite is a
  bare program, not an app bundle.
- Intel Macs and macOS 14 were not built or run.

## Changed after QA, not yet run on a Mac

Checked by type-check only, unless said otherwise.

- **`upload`, `login`:** the script now gets its arguments. Before, both always failed. (No other
  caller passes any.)
- **A form is not taken for one sent again** because of an earlier Back, Forward or Reload that
  loaded nothing: the mark belongs to that one load (10 s at most if WebKit cannot say which
  load it is asking about).
- **Script calls at a page change:** the new page is asked which calls run in it; only the others
  are ended. (The wrapper script was tried in Node.)
- **Sleeping or closing a tab:** if the page's process is still there 3 s later, lite's log says
  so and `mem` goes on counting it. The tab is still shown as asleep.
- **A page process that crashes after lite ended one in the same view** is reported again.
- **Private properties** are read only if they exist. No request number: the request is not
  listed. No type: "unknown".
- **Back/forward cache** is off unless `LITE_PAGE_CACHE=on`, as on Linux.
- **Kinds of request:** WebKit's list counts from 0 (`_WKResourceLoadInfo.h`, the same from
  Safari 17.4 to now): 4 is an image, 6 a font, 10 a script, 11 a style sheet. Images were
  looked for under 6.
- **`litectl`** ends early only when its parent has really gone.
- **User agent:** the version of the Safari on this Mac, not a fixed 18.5.
- **Script results:** a NaN or a date inside a list or object is null by itself; the rest is kept.
- **Requests of a page whose process ended** are shown as failed, not as running for ever.
- **Removing a filter** reports its error. **Pipes:** a failed close-on-exec is noticed.
- **Socket folder without `TMPDIR`:** lite and `litectl` both use the user's own temporary folder
  as macOS names it.
- **`mem`** says that its figure is a footprint.
- **Test scripts:** `checks.sh` fails on a new failure and prints `MAC CHECKS: ...`; crash reports
  of lite are found by `coredumpctl info`; `window.sh` fails on the address bar and reads "This
  page crashed" off the picture (`ocr.swift`); `smoke.sh` tests upload, download, picture, cookie
  and what is left after `kill -9`; pid files are in a private folder. (`checks.sh`, the
  `coredumpctl` stand-in, and the upload, download, picture and cookie tests were run on Linux.)

Not changed: after a failed load WebKit reports "finished", and then the error page's own start,
commit and finish. WebKitGTK does the same (`WebKitNavigationClient.cpp`), and `tabs.rs` counts
on the error page's commit.

## The workflow

`.github/workflows/mac.yml` runs on each push that touches `src/`, `Cargo.toml` or
`cloud/mac/`: build, unit tests, smoke test, window test, recipes and bench (2 to 3
minutes). The checks (three jobs, 34 minutes together) run when the commit message has
`[checks]`, or by hand; they fail on any failure not in `cloud/mac/known-failures.txt`, so
fix7c and fix7d will fail them unless they have become faster. This port used about 160 runner minutes.

**To finish:** fix the billing or raise the limit, then run the workflow by hand on `prod9`.

## Commits

`84c3b26` first version · `451d64c` per-tab memory, stand-ins for the checks · `cb1c8ee`
form never sent again, scripts from memory, memory rule · `f794b17` start-up 15 s to 2 s ·
`1972943` left-behind script calls fail at once · `f655f7a` window test · `350d832` boxes
over a page, Command keys · `e8543f3` `pss_mb`, cookie and kill tests.

## Run 52142399544 (27 December; branch `mac-first-read`, commit ba28319: Linux fixes through site test 109)

What ran, all on GitHub's hosted Apple-silicon Mac (a shared virtual machine, no real Mac):

- Build job: passed. Unit tests 35 and 4, smoke test (upload, download, screenshot, cookie
  outlives quit, nothing of WebKit's left 10 s after quit or after kill -9), quit test.
- Checks: 134 of 138, 149 of 151 and 94 of 96 in the three groups: **377 of 385, no new
  failure** (the 8 are the known ones in `known-failures.txt`). The three runs before this
  one each had one new failure in the second group; one of those (an alert that came back
  after it was dismissed) was a real fault and is fixed, the other two (a stall set-up, a
  pinned tab asleep) did not come back here and are not explained.
- Timing, two passes, ms: small page look 185 / 176, click 66 / 86, fill 74 / 70, five steps
  323 / 357; 6,000-element page look 210 / 261, click 128 / 137, fill 124 / 128, five steps
  649 / 629. Linux on the cloud machine at the same source: 166, 54, -, 259; 247, 144, -, 738.

Correction to earlier notes: some Mac runs listed as "cancelled by GitHub" were cancelled by
a later run of this same workflow (it cancels a run in progress). One run at a time now.

Not shown by this run: any real Mac, and an AI driving the Mac build on public sites.

## Runs of 27 December, evening (branch `mac-first-read`)

All on GitHub's hosted Apple-silicon Mac (a shared virtual machine, no real Mac).

| Run | Source | Result |
|---|---|---|
| 52146054829 | Linux fixes through site test 111 | every job passed |
| 52151456710 | through test 112 | one new failure: `test_prod9_polish.py` P3 (tab-switch timing against the same build with a setting off); the machine drew no frame for 3 s during it. Other jobs were cancelled when it failed. |
| 52155409951 | same commit, run again | build job and two check groups passed; one new failure in the third: `test_prod4_stall.py` set-up ("switching back to the stuck tab replies drawn: false") |
| 52158474269 | through test 114 | two check groups passed (150 of 151, 134 of 138, no new failure); GitHub gave the build job and the third group no machine and cancelled them |
| 52161530121 | through test 114, run again | **every job passed**: unit tests 35 and 4, smoke test, quit test 6 rounds, checks 94 of 96, 149 of 151 and 134 of 138 = 377 of 385, no new failure |

Timing in run 52161530121, two passes, ms: small page look 203 / 189, click 62 / 61, fill 56 / 63,
five steps 302 / 394; 6,000-element page look 323 / 312, click 169 / 208, fill 127 / 154, five
steps 794 / 963. Linux on the cloud machine at the same source: 166, 54, 56, 260; 245 to 312,
138 to 146, 149 to 158, 692. This pass was slower than run 52142399544 (176 to 185, 66 to 86;
210 to 261, 128 to 137): the hosted machine varies that much from run to run.

What the failures of the middle runs say: one of the checks that wait for a drawn frame after a
tab switch (stall set-up, pinned tab, polish P3) failed in three of today's seven complete or
part runs, a different one each time, and none in the others on the same code. That fits a
shared virtual machine that sometimes draws late; it is not proved, and only a real Mac can
settle it.

Not shown by any of these: a real Mac, and an AI driving the Mac build on public sites.

## Run 52165206752 (27 December, night; commit 9f038f5: the final Linux source, with the QA fixes)

Every job passed on GitHub's hosted Apple-silicon Mac: build, unit tests, smoke and quit tests,
and checks 149 of 151, 94 of 96 and 135 of 138 = **378 of 385, no new failure**.
Timing, two passes, ms: small page look 182 / 175, click 54 / 66, five steps 242 / 363;
6,000-element page look 287 / 276, click 166 / 171, five steps 682 / 734 (Linux: 166, 54, 260;
245 to 312, 138 to 146, 692).

Still not shown: a real Mac, and an AI driving the Mac build on public sites.
