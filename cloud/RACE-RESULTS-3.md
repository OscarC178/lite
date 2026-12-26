# Race, round 3: lite after five fixes, and a red-team review

**Short answer.** On the quiz race lite went from 189 and 240 s to 138 and 122 s, ahead of
Puppeteer's round-2 figures (159, 158 s). On the hostile pages it does all six tasks, in
67 s on the build as it now stands (one run). One of my five fixes made real pages much
slower and is now off by default.

Only lite was run again in this round. The other tools' figures are the round-2 ones
(`RACE-RESULTS-2.md`), same pages, same model for the runners (Sonnet), same machine.

## What changed in lite

| Change | Why |
|---|---|
| Page timers at full speed in tabs that are not shown (`LITE_HIDDEN_TIMERS=on`). **Off by default: it hurt, see below** | An agent's tab is never shown, and WebKit slowed its timers to about one a second. Measured on a probe page: a 10 ms timer fired 9 times in 2.9 s before, 644 times in 7.7 s after. |
| `click css:SELECTOR` | Clicks the first shown, enabled match. In an `until` loop it answers a list one item a round, in one command. |
| `dialog accept` / `dialog dismiss` as a step | Before, `steps` always stopped at a dialog. |
| A `wait` that runs out lists `new_controls:` | The text is often behind a button that appeared meanwhile. |
| Refs from `query` can be clicked at once | Before, they were refused until a `snapshot` had run. |
| In a loop, a `click css:` that hits a new element counts as progress | Added after quiz run 4: an answer tile only changes colour, so loops stopped early with "the page shows nothing more". |

## The timer change hurt on real pages

With page timers at full speed, a BuzzFeed page with its adverts never goes quiet, and
every read waits out lite's 5 s cap. Same page, same commands, one after the other:

| Command | Timers at full speed | WebKit's default |
|---|---|---|
| `outline` | 6.3 s, 5.1 s | 1.5 s, 0.1 s |
| `query fieldset` | 5.1 s | 0.04 s |
| `click css:...` | 0.37 s | 0.36 s |

The quiz run with it on took 496 s. It is now opt-in. On the local hostile pages (no
adverts) it helped: 35 and 37 s with it on, 67 s with it off (one run). The lasting fix
would be for reads not to wait for quiet on a page that is never quiet; not done.

Still not delivered to a hidden tab, measured on the same probe page: animation frames
(0) and `IntersectionObserver` callbacks (0). A page that loads more only through one of
those will not grow in an agent's tab. Not fixed.

## Hostile pages (6 tasks), lite

| | Round 2, before the scroll fix | After the scroll fix | Round 3, timers on | Round 3, final build (timers off), 1 run |
|---|---|---|---|---|
| Tasks done of 6 | 5, 5 | 6, 6 | 6, 6 | **6** |
| Seconds, first to last command | 181, 131 | 67, 62 | 35, 37 | **67** |
| AI turns | 32, 29 | 24, 23 | 19, 18 | **22** |
| Commands that failed | 11, 9 | 4, 5 | 1, 3 | **5** |
| False success from the tool | 1, 2 | 0, 0 | 0, 0 | **0** |

For comparison (round 2, not run again): agent-browser 48 and 46 s, Puppeteer 27 and 26 s,
both 6 of 6.

- On the final build the hostile pages are no faster than before this round: 30 of the
  67 s went on one `wait` the runner let run to its limit (the reply then named the
  button to press, which is the new behaviour, but only after the wait).
- All eighteen codes match the server log; cookies were rejected, the decoy and the
  "Delete account" button were not clicked, no email was typed.
- One or two runs each: no spread can be given.

## Quiz race (five BuzzFeed quizzes, full pages), lite

| Run | Build | Seconds | Commands | AI turns | Failed commands | Peak memory |
|---|---|---|---|---|---|---|
| Round 2 (two runs) | before this round | 189, 240 | | | | about 1.5 GB |
| q3 | five fixes, timers on | 496 | 33 | 35 | 5 | 1.55 GB |
| q4 | timers off | 155 | 30 | 32 | 6 | 1.58 GB |
| q5 | timers off, loop fix | **138** | 16 | 18 | 3 | 1.53 GB |
| q6 | same | **122** | 13 | 15 | 3 | 1.48 GB |

All four runs finished 5 of 5 with the same result titles. For comparison (round 2, not
run again): Puppeteer 159 and 158 s, agent-browser 407 and 377 s.

- With the loop, one command answers a whole quiz: a 13-question quiz took 17 s including
  the page load when I tried it by hand.
- About 100 s of each run is inside commands, mostly page loads (7-9 s each) and waits.
- One try of run q6 was discarded: through a slip of mine it logged into q5's folder and
  reused its profile (130 s over 13 commands).

Faults the runners still met, not fixed:

- **`wait "You got"` runs out although the text is on the page.** `find` shows the result
  but marks it "(hidden)". Seen in three runs; cost 4-8 s each time. Not traced.
- **A loop whose selector runs out ends in an error** ("no shown element matches") after
  a 5 s wait, when "nothing left to click" is the normal end of such a loop.
- **A click on the answer's row (`li`) does nothing** and says "no visible change";
  the tile inside it must be clicked. Each runner had to find that out.

## Red-team review

A separate reviewer read the code (read only) and reported 26 findings. I reproduced the
two it rated highest that a web page can trigger, and fixed them and two more:

| Finding | Reproduced? | State |
|---|---|---|
| One link with a bad escape (`href="/a/100%"`) made every snapshot, click and fill on that page fail | Yes: `error: snapshot failed: URIError` | Fixed, retested |
| Searching scripts for plain words on a page whose script holds certain letters (İ) | Partly: the command hung for 60 s; the reviewer's "whole browser aborts" case I could not trigger | Fixed, retested; both file reads guarded |
| Key scrolling did nothing on pages with smooth scrolling, in a hidden tab | Not tried | Fixed (by reading the code) |
| An inner pane's scroll event was taken for the page's own | Not tried | Fixed (by reading the code) |

Open, not fixed, in the order I would take them:

1. **Page text in lite's own lines.** Some `error:`, `next:` and `did:` lines carry text
   the page chose (a control's name, an option's text), above the "untrusted" marker.
   The worst case: `next: litectl fill N "<option text>"`, a suggested command a page
   can write into. The fix is to move page text below the marker everywhere.
2. **`file:` addresses are refused only by `litectl`,** and the switch
   (`LITE_ALLOW_FILE=on`) is read from the caller. An agent a page has talked round can
   set it. It should be enforced in lite, from lite's own start-up settings.
3. **`upload` gives the page any readable file** up to 10 MB; **`shot` writes to any
   path**. Both want a folder they are limited to.
4. **Downloads have no cap** on size or number.
5. **Callbacks from WebKit without a panic guard** (frame messages, load failures, new
   windows). No input that triggers one was found; the guard is missing.
6. **Leaks in long sessions:** a list of load hooks that grows with every `wait`, and a
   15 s timer per script call that is never cancelled.

Refactoring the reviewer put first: one panic guard for every WebKit callback; one place
that builds replies and keeps lite's words apart from the page's; retire the pile of
`LITE_*` switches and their untested "off" branches; split the three largest files
(`tabs.rs` 5,900 lines, `litectl.rs` 3,100, `drive.rs`).

Not reviewed by the reviewer: `modes.rs`, `cgroup.rs`, `mem.rs`, most of `history.rs`,
about 60% of `tabs.rs`.

## Checks

Unit tests: 38 of 38 on the final build, and `prod8_small` 7/7, `prod6_small` 11/11.
Run after the red-team fixes but before the last two changes (timers off by default, the
loop fix): `prod5_pin` 12/12, `prod5_stale` 16/16, `prod8_urls` 6/6. Run after the five
fixes only: `prod8_restore` 2/2, `prod8_crash` 5/5. Not run: `prod6_sessions`,
`prod6_abort`.

## Files

- Logs: `cloud/race/runs/host5-lite`, `host6-lite`, `host7-lite`, `q3-lite` to `q6-lite`.
- Test pages for the two reproduced findings: `/x1`, `/x2` in `cloud/race/pages.py`;
  the probe page: `/probe`.

---

# After round 3: three fix-and-measure loops

Asked for: fix the open speed faults and the red team's security findings, run the tests,
measure, and go round again (up to five times). Three loops were run. Only lite was
measured; runners were Sonnet, one browser at a time, fresh profile each run.

## Results by loop

| Run | Build | Quiz race, seconds | Commands | Failed commands |
|---|---|---|---|---|
| q5, q6 | end of round 3 | 138, 122 | 16, 13 | 3, 3 |
| q7 | loop 1 | 187 | 18 | 5 |
| q8 | loop 1 + shorter wait on a missed `click css:` | 358 | 23 | 3 |
| q9 | loop 2 | 159 | 14 | 1 |
| q10 | loop 2 + deep click | **95** | 12 | **0** |

| Run | Build | Hostile pages, done of 6 | Seconds | Failed commands |
|---|---|---|---|---|
| host7 | end of round 3 | 6 | 67 | 5 |
| host8 | loop 2 + deep click | 6 | **38** | 3 |

All runs finished every task; no false success from the tool in any of them. For
comparison (round 2, not run again): Puppeteer 159 and 158 s on the quiz race, 27 and
26 s on the hostile pages; agent-browser 407 and 377 s, and 48 and 46 s.

**The run-to-run spread is as large as the gains.** One run per build, and the runner's
own choices move the time by a minute or more (q7 clicked question by question; q8 met a
page that stayed "loading"). The 95 s and 38 s are the latest figures, not proven
averages. What is firm is each fault below, reproduced by hand before and after its fix.

## Loop 1: speed faults and security findings

Speed:

- **`wait` missed text a person would see.** A quiz result that fades in stays at
  opacity 0 for good in a tab that is not shown (no animation frames there), so
  `wait "You got"` ran out. In such a tab that text now counts. By hand: one command
  answers a 13-question quiz and reads its result in 16 s.
- **A loop that runs out of things to click** ended in an error after a 5 s wait. It now
  ends at once and cleanly ("all done").
- **Reads on a page that never goes quiet** (adverts, a ticking clock) waited the whole
  5 s cap. Such a page now gets 1 s (`LITE_READ_CAP_MS`).
- **CSS animations now run in tabs that are not shown** (`LITE_HIDDEN_ANIM`).
- **Tried and switched off:** keeping an agent's tab mapped so WebKit treats it as shown
  (`LITE_AGENT_SHOWN=on`). The page then reports itself visible and observers fire, but
  a quiz took 45 s against 22 s and animation frames still did not come.

Security (red-team numbers):

- **3, page text in lite's own lines:** the cases the reviewer listed are fixed. Page
  text in `error:` and `did:` is cut to 40 characters with quote and shell characters
  replaced, and no `next:` line carries page text any more. **Not a full fix:** I changed
  the listed places, not every line lite can print.
- **4, `file:` addresses:** refused by lite itself, from the settings it was started
  with. Setting `LITE_ALLOW_FILE=on` on one command no longer opens a file. The check
  that tested the old behaviour was changed to test the new one.
- **5 and 6, `upload` and `shot`:** both refuse hidden files and anything in a hidden
  folder (`.ssh`, `.aws`, `.config`). `shot` needs a full path ending in `.png` and will
  not replace a file that is not a PNG. `LITE_UPLOAD_DIR` limits uploads to one folder.
- **7, downloads:** at most 100 in one run of lite (`LITE_DOWNLOAD_MAX`); names lose
  invisible direction marks and are cut to 200 bytes. **No size cap yet.**
- **8, panic guards:** the frame message handler and both script-file reads are guarded.
  The other WebKit callbacks the reviewer named (load failed, new window, policy) are not.

## Loop 2: what the measured runs showed

- **A page that stays "loading" made every read wait 5 s.** BuzzFeed's adverts keep the
  load going for a minute; a quiz loop took 15 s a round (run q8: 97 s for one quiz, then
  two retries). Once the page asked for has arrived and its own document is read in, a
  read now waits 2 s at most. By hand, the same quiz from a cold open: 20 s.
  My first version of this broke three checks (it could give the previous page while the
  new one had not arrived); fixed, and `prod5_stale` is 16 of 16 again.
- **A click on a plain container never reached what was inside it.** lite sent the click
  to the named element itself; a person's click lands on the innermost element at that
  point. Every runner lost time clicking an answer's row and seeing nothing happen.
  For plain elements the click now goes to the innermost element (`LITE_DEEP_CLICK`).
- **A `click css:` with no match waits 1.5 s, not 5.**

## Loop 3: leaks

- **A 15 s timer was left behind by every script call** lite makes to a page (about 60 a
  second while an action settles). It is now removed when the answer comes.
- **Every `wait` left a hook that only a page load cleared.** The list is now trimmed
  per tab and cleared when a tab closes.

## Still open

- Page text in lite's own lines: a full pass over every line (red team 3).
- Panic guards on the remaining WebKit callbacks (red team 9); no size cap on downloads.
- `--any-session` and the test-only commands in the shipped program (red team 24, 25).
- Animation frames and `IntersectionObserver` never reach an agent's tab. The mapped-tab
  experiment shows a way in, at a cost not yet understood.
- `find` still marks a not-yet-faded-in result "(hidden)" where `wait` now sees it.
- Refactoring from the review (one guard for all callbacks, one reply builder, retiring
  old switches, splitting the large files): none done.

## Checks

On the loop-3 build: unit tests 38 of 38; functional checks **370 of 382** across 39
check files.

- The 12 failures are in 8 files (`fix10`, `fix5`, `fix6b`, `prod3_mem`,
  `prod3_session`, `prod3_targets`, `prod4_replies`, `prod6_sessions`). I ran those files
  against the code as it was before round 3: each fails there with the same count, so
  none is new. I did not look into why they fail; some need what the cloud machine
  lacks (the memory controller, session restore under systemd).
- Three more check files cannot run here at all (they need `coredumpctl` or the memory
  controller) and gave no result.
- One check was changed on purpose: `prod5_errors` d2 now expects `file:` to stay
  refused when the switch is set on one command only.
