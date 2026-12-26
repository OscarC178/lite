# Audit: speed, bloat, what to cut, the Mac port

Written after 14 web tests. Two parts: what was measured, and what an independent
reviewer found by reading the code (read-only; its rankings come from counting page
calls, not from timings).

## Measured: has lite become slower?

`cloud/evals/bench.py` times each command with no model, on a small local page (about
40 elements) and a large one (about 6,000). Median, milliseconds, two runs each, in an
agent's own tab. "Before" is the build from before the 14 web tests (commit 5dc9943).

| Command | Small, before | Small, after 14 tests | Small, now | Large, before | Large, now |
|---|---|---|---|---|---|
| look | 168 | 168 | 168 | 227 | 229 |
| snapshot | 4 | 4 | 5 | 252-284 | 252 |
| read | 4 | 4 | 4 | 8-11 | 10 |
| query | 4 | 4 | 4 | 10-13 | 14 |
| click | 310 | 310 | **55** | 571-607 | 545 |
| fill | 4 (see note) | 310 | **57** | 1,138-1,301 | 568 |
| steps, 5 clicks | 1,531 | 1,525 | **259** | 2,857-3,035 | 2,721 |

- **The 14 rounds of fixes did not slow lite down.** Every command took the same time
  before and after them, within noise.
- **A fixed 0.3 s on every click and fill was there all along**, and is now gone. After
  an action lite waited for two drawn frames, and an agent's tab draws none, so the wait
  ran to its 0.3 s limit each time (`src/track.js`). The earlier "click wait" fix took
  the reply from 0.99 s to 0.33 s; this is the rest.
- **Large pages: fixed after this table was made.** A click there now takes about 120 ms
  (was 545), `snapshot` 30 ms (was 252), five clicks in one `steps` 590 ms (was 2,720).
  The cause was one call: asking a control for its label made WebKit search the whole
  page, once per control. lite now reads the page's labels once per command.
- Note: "fill, small, before" is 4 ms because that build refused `fill css:`; it is not
  a real timing.
- Both model-free task checks now take 16 s and 15 s (29 s and 25 s before).

## Reviewer's findings

**Per-command cost.** One `click NAME` walks the whole page several times: the list of
controls 4 times, the visible text lines twice, the page's whole text twice. Fixes, in
order: find the name once, not twice; take the "before" text lines only when a wait
needs them; build each control's names once; on a missed name, retry a cheap check and
run the "closest match" search once at the end.

**Fixed waits an ordinary command pays.** The 0.3 s above (fixed). Up to 0.7 s on the
first read of a page in a hidden tab, for the same reason (not fixed). `form` waits 5 s
per step when the Submit button is on a later step. A loop round that changes nothing
waits 0.5 to 2 s.

**What can be cut: about 900 to 1,100 lines.**
- 21 page options that are checked but never sent by lite, so their "off" side is dead.
- The old name matcher, reached only by a switch that brings back unsafe clicks.
- Click-through for banners and ripples, off by default (about 90 lines).
- About 240 `LITE_*` switches, of which the scripts and checks never mention 167. Most
  guard a fix whose "off" side is the old fault.
- `src/bin/spike_a1.rs`, an old experiment still built (172 lines).
- Five separate walkers of shadow roots and three separate "is this shown" rules.

**Refactors, best return first.**
1. One table of commands. The list is kept by hand in about twelve places, and bugs came
   from it: `upload css:` works only inside `steps`; `look` refuses `back`, `tab`,
   `dialog` and `upload` though the guide says it runs page commands.
2. One "page view" per command in `agent.js` (controls, names, visibility, text), shared
   by matching, change detection, wait and snapshot. This removes most of the
   per-element cost.
3. One target finder for refs, names, `css:` and frames.
4. Retire the release switches.
5. Split `agent.js` (3,200 lines) and `tabs.rs` (6,000 lines) into modules.

**The guide.** `AGENTS.md` is 10,650 characters, read on every run. About 6,000 looks
reachable by moving rare click options and the finer loop rules into playbooks and
merging the two command tables.

## Mac (Apple silicon)

**Done since: lite runs on macOS, see `cloud/MAC.md`.** What follows is the plan as written
before the port.

lite is built on WebKitGTK, which is a Linux library. A Mac build needs Apple's WKWebView
behind the same commands.

- **Carries over as is:** `agent.js`, `track.js`, the playbooks, most of `litectl`, the
  site modes. The page script already talks to lite the way WKWebView does.
- **Must be rewritten:** the window (`ui.rs`), and the WebKit calls in `tabs.rs`,
  `drive.rs`, `frames.rs`, `dialog.rs`, `downloads.rs`, `netlog.rs`, `scripts.rs`.
- **Linux-only, needs a Mac equivalent or goes:** cgroups (tab freezing and memory
  caps), `/proc` and zram memory figures, systemd, the socket's peer check.
- **Hardest gaps, to check first:** per-request status and script text; freezing and
  ending one tab's process; the hidden-page settings. None of this has been tried.
- **Order:** do refactors 1 and 4 first, then put the engine behind three interfaces
  (page view, page events, platform). Porting before that means porting the switches.

## Saved logins

- **Cookies are now kept on disk** (`PROFILE/data/cookies.sqlite`). WebKitGTK keeps them
  in memory unless told where to store them, and lite never told it, so every site asked
  for a new sign-in after each start. Tested on a local page over three starts: fresh,
  kept, kept. `LITE_COOKIES=memory` gives the old behaviour.
- **Not tested on a real site**, and the benchmark and test runs use a fresh profile each
  time by design.
- **Passwords are not saved by lite.** `litectl login` fills a login from 1Password and
  is off unless `LITE_OP_BIN` is set. There is no built-in password store.
