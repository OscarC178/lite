# Cloud race: results

Run 2026-12-24 in one Claude Code cloud session (Ubuntu 24.04, x86_64, 4 cores, 15 GB, no
GPU, software rendering, WebKitGTK 2.52). **The absolute numbers will differ from the
owner's laptop; only the comparison between tools means anything.**

## Short answer

All three tools finished all five quizzes in all three runs (45 of 45 results). On
wall-clock time **there is no winner: every gap between tools is inside the run-to-run
spread.** Middle run of three: agent-browser 112 s, lite 136 s, Puppeteer 146 s, but
Puppeteer alone ranged from 72 s to 224 s.

What does differ outside the spread:

- **lite's click replies take about 1 s each** (median 0.99 s, against 0.13 s for
  agent-browser and 0.06 s for Puppeteer) when the click changes nothing visible.
- **lite cost most in AI turns and tokens** (middle 19 turns and 103 k tokens; the other
  two 14 turns, 101 k and 91 k).
- **Only lite and agent-browser had commands that exited with an error**; Puppeteer had
  none, because its errors stay inside the agent's own script.
- **lite gave the same false success in every run**: `press Space REF` on a radio.

## The five quizzes

Same five, same order, for every tool and run. All are in the Personality section and have
text answers.

1. https://www.buzzfeed.com/deliciousorca30/which-character-are-you-most-like-in-arthur-christmas (questions appear one at a time)
2. https://www.buzzfeed.com/blueasteroid36/are-you-more-michael-buble-or-mariah-carey-this-christmas (all questions shown)
3. https://www.buzzfeed.com/hummusapiens/which-member-of-the-family-stone-are-you-brace-yourself-its- (all shown)
4. https://www.buzzfeed.com/henrydansicker/do-you-mog (one at a time)
5. https://www.buzzfeed.com/michelelbird/whats-your-holiday-cheer-percentage (all shown)

Quizzes 1 to 4 put a "Guess Your Result" step (with a Skip button) before the result.

## Before the race: what was blocked

`www.buzzfeed.com` was blocked at first (curl: proxy 403; lite: `Frame load interrupted`).
The owner allowed it on the environment's approval card and the session went on.

These hosts stayed blocked for the whole race. Quiz pages work without them (checked by
finishing quiz 1 in lite before the race), so the race was run; no way round was looked for.

| Host | What it serves |
|---|---|
| `img.buzzfeed.com` | every picture (thumbnails, answer and result pictures) |
| `cdn.cookielaw.org` | the consent banner script |
| `pixiedust.buzzfeed.com`, `mango.buzzfeed.com`, `abeagle-public.buzzfeed.com`, `recsys-api.buzzfeed.com` | BuzzFeed's own event, experiment and recommendation calls |
| `securepubads.g.doubleclick.net`, `pagead2.googlesyndication.com`, `a.teads.tv`, `tagan.adlightning.com` | adverts |
| `sb.scorecardresearch.com`, `o37555.ingest.us.sentry.io`, `cdn-magiclinks.trackonomics.net`, `news.google.com` | measurement and others |

The proxy's notes mentioned three more hosts without naming them.

**What this does to the result:** the pages were lighter than real ones (no pictures, no
adverts), and **no consent banner ever appeared**, so no tool was tested on one. No CAPTCHA
or bot check appeared in any run. Picture-answer quizzes were left out for the same reason.

## Set-up

| | lite | agent-browser | Puppeteer |
|---|---|---|---|
| Version | this branch, release build | 0.45.1 | `puppeteer` from npm, latest on the day |
| Browser | WebKitGTK 2.52.6 | Chrome for Testing 159.0.8154.112 | the same binary |
| Driven by | `litectl`, `LITE_SESSION=race` | `agent-browser` CLI | `cloud/race/pp.js`: one browser kept open, each call runs JavaScript with `page` in scope |
| Guide given | `AGENTS.md` | output of `agent-browser skills get core` | `cloud/race/guide-puppeteer.md` |
| Window | 1280x800 headless sway screen; the page area inside lite's own bars measured 1276x677 | 1280x800 viewport | 1280x800 viewport, headless "new" |

- Chromium was **not installed by me**: the image already has Chrome for Testing at
  `/opt/pw-browsers/chromium`, and both Chrome tools used that one binary.
- Chrome ran with `--no-sandbox` under Puppeteer (it refuses its sandbox as root).
- Each run: a new profile folder, a fresh sub-agent (same model for all nine), the same
  instruction text apart from the tool paragraph (`cloud/race/prompt-common.md`), one browser
  at a time, browser closed between runs.
- Order: lite, agent-browser, Puppeteer; agent-browser, Puppeteer, lite; Puppeteer, lite,
  agent-browser.
- Every tool call went through a wrapper that logged start, end and exit code
  (`cloud/race/runs-first/model-same/*/commands.tsv`). Sub-agents' reports are in `report.md` beside each.
- The first Puppeteer run was interrupted by the owner after 4 calls; it was thrown away
  and run again from a new profile. The figures below are the rerun.

## Results, tool by run

Middle run of three in bold. "Spread" is lowest to highest.

### Wall-clock seconds, first browser command to last

| Tool | Run 1 | Run 2 | Run 3 | Middle | Spread |
|---|---|---|---|---|---|
| lite | 125 | 166 | **136** | 136 | 125-166 |
| agent-browser | **112** | 149 | 106 | 112 | 106-149 |
| Puppeteer | **146** | 72 | 224 | 146 | 72-224 |

All three ranges overlap. The fastest and the slowest single runs are both Puppeteer's.
**No ranking can be drawn from this.**

### Quizzes finished with a result title, of 5

| Tool | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| lite | 5 | 5 | 5 |
| agent-browser | 5 | 5 | 5 |
| Puppeteer | 5 | 5 | 5 |

Titles reported, the same across tools where answers were the same: quiz 1 "You got
Arther!" / "Malcolm Clause!" / "Gwen!" (depends on answers; "Arther" is the page's
spelling), quiz 2 "You got You're Michael Bublé!!", quiz 3 "You got You're Sybil Stone!",
quiz 4 "You got You Mog!", quiz 5 "Your holiday cheer level is 110%". All are plausible
results. I did not check them against the pages myself; I rely on the sub-agents' reading
and on the fact that nine independent runs agree.

### AI turns (sub-agent tool calls, as the harness counts them)

| Tool | Run 1 | Run 2 | Run 3 | Middle |
|---|---|---|---|---|
| lite | **19** | 32 | 19 | 19 |
| agent-browser | **14** | 12 | 17 | 14 |
| Puppeteer | 15 | 8 | **14** | 14 |

Includes one turn to read the guide. lite's lowest run equals the others' highest but one.

### Tokens (harness total per sub-agent; it gives no in/out split)

| Tool | Run 1 | Run 2 | Run 3 | Middle |
|---|---|---|---|---|
| lite | **103,633** | 112,652 | 100,218 | 103,633 |
| agent-browser | 100,001 | 101,872 | **100,805** | 100,805 |
| Puppeteer | **91,165** | 84,766 | 94,402 | 91,165 |

Puppeteer's three are all below the other tools' lowest. lite and agent-browser overlap.
The agent-browser guide is 20 k characters and `AGENTS.md` 9 k, so guide size is part of this.

### Browser commands issued (wrapper log)

| Tool | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| lite | 145 | 35 | 18 |
| agent-browser | 118 | 28 | 139 |
| Puppeteer | 14 | 7 | 19 |

The high counts are shell loops (one click per call) inside a single AI turn.

### Seconds inside browser commands / seconds thinking

| Tool | Run 1 | Run 2 | Run 3 | Middle (inside / thinking) |
|---|---|---|---|---|
| lite | 70 / 55 | 69 / 97 | 78 / 58 | 70 / 58 |
| agent-browser | 49 / 62 | 89 / 61 | 36 / 70 | 49 / 62 |
| Puppeteer | 81 / 65 | 39 / 33 | 103 / 120 | 81 / 65 |

Thinking = wall minus time inside commands (it includes the harness's own overhead per
turn). lite's time inside commands is the steadiest (69-78 s); it is not lower than the
others', although lite's replies to reads are fast, because of the 1 s per click below.

### Peak memory of the browser's process tree, MB

Sum of PSS from `/proc/*/smaps_rollup`, sampled every 2 s. **The cgroup memory figure is not
available here** (no cgroup v2 memory controller; see `cloud/README.md`).

| Tool | Run 1 | Run 2 | Run 3 | Middle |
|---|---|---|---|---|
| lite (lite + WebKit processes) | 1,227 | **802** | 797 | 802 |
| agent-browser (Chrome processes) | 807 | 731 | **765** | 765 |
| Puppeteer (Chrome processes) | 674 | **713** | 719 | 713 |

Not counted in those: the driver that stays running beside Chrome (agent-browser's daemon
71-75 MB, the Node helper for Puppeteer 78-84 MB) and, for lite, the sway screen. `litectl`
leaves nothing running. With drivers added, Chrome's figures are about 750-880 MB.
lite's run 1 peak (1,227 MB) is well above its other two; that run made 145 calls; why it peaked
higher was not looked into. Leaving it aside, the three tools are within about 100 MB, with lite
no lighter than Chrome here.

### Wrong clicks, retries, failed commands, false success

| | lite | agent-browser | Puppeteer |
|---|---|---|---|
| Wrong clicks (runs 1, 2, 3) | 0, 0, 1 | 0, 2, 2 | 0, 0, 1 |
| Retries (agent's count) | 3, 3, 1 | 3, about 7, 3 | 3, 0, about 65 |
| Commands that exited non-zero (log) | 19, 6, 4 | 9, 1, 8 | 0, 0, 0 |
| False success from the tool | 1, 1, 1 | 2, 0, 2 | 0, 0, 0 |

- **lite, wrong click:** a guessed ref hit a "Guess Your Result" button (it passed the step).
- **lite, failed commands:** clicking a radio ref or an answer's exact text is refused as
  `covered by another element` (the radio sits under its tile); refs taken from `query`
  were refused as void until a `snapshot` had been run (15 of run 1's 19); a `steps` call
  over 20 steps; refs past the last question.
- **lite, false success (every run):** `press Space REF` on a radio replied
  `did: Space at [REF]: clicked` and showed it `checked`, but the quiz did not take the answer.
- **lite, the reverse:** tile clicks on all-at-once quizzes replied `nothing: no visible
  change` although the answer had registered. One `snapshot` inside `steps` came back as raw JSON.
- **agent-browser, false success:** `find role button click --name "Skip"` printed `Done`
  twice with no change (run 1); `click` on a CSS selector that matched a dead area printed
  `Done` twice (run 3; the click did land). Its snapshot showed radios `checked` in a way
  that did not match what the quiz had registered.
- **agent-browser, failed commands:** two `eval` loops hit `CDP command timed out` at 30 s
  (runs 1 and 2); the rest were "not found" used as an end-of-quiz signal.
- **Puppeteer:** no command failed and none lied, but the agent's own scripts did: one loop
  clicked the same answer about 60 times (52 s) because it tested `input:checked`, and one
  pass read quiz 1's old page four times as four results before the agent noticed.
- **All three** hit the same trap first: a scripted `.click()` or key press on the radio or
  label ticks the radio but the quiz ignores it; only a real click on the answer tile counts.

## Three small checks (outside the race)

One page, quiz 3, new profile each. Times are from command to reply, process start included.

| Check | lite | agent-browser | Puppeteer |
|---|---|---|---|
| Click speed: median of 20 answer clicks | **0.990 s** (0.49-1.28) | **0.134 s** (0.13-0.21) | **0.056 s** (0.05-0.07) |
| Page read: time, size | `read --all`: 0.08 s, 5,416 characters | `snapshot`: 0.10 s, 24,287; `snapshot -i`: 0.08 s, 18,323; `get text body`: 0.04 s, 5,088 | `document.body.innerText`: 0.03 s, 5,088 |
| Load from cold (browser not running) | `look URL`: 3.47 s (load and read together) | `open URL`: 2.05 s | `goto` until `load`: 1.66 s |

- lite's clicks were 18 of 20 between 0.98 and 1.01 s. That looks like a fixed wait for the
  page to go quiet when nothing visible changes. I did not look into the source for it.
- lite's `open` returned in 0.36 s without waiting for the page, so it is not a load time;
  `look` is the nearest thing and includes the read. The first command of each race run
  agrees: lite 2.9-3.4 s, agent-browser 1.8-2.2 s.
- The page read is one sample per command, not a median.
- agent-browser's default read is 4.5 times the size of lite's for the same page.

## Where each tool lost time

**lite**
- About 1 s per click reply. A 16-question quiz costs 16 s of waiting however it is driven.
- The answer is a tile laid over its radio: radio refs and exact-text clicks are refused as
  covered, and the tile has no ref in `snapshot`. Agents had to find `query '[class*=answerTile]'`.
- `query` refs were void until a `snapshot` had been run. `AGENTS.md` does not say so.
- `press Space` on a radio claimed a click that did not count.
- One-at-a-time quizzes: the next answer's name is unknown until the reply, so one command per question.
- The 20-step limit of `steps`.

**agent-browser**
- `eval` loops with waits ran into the 30 s CDP timeout (twice, 30 s each).
- `Done` after clicks that changed nothing, so the agent redid a whole quiz once.
- Snapshot state (`checked`) that did not match the quiz's own state.
- Many one-click calls from shell loops (118 and 139 calls in two runs), cheap each but many.

**Puppeteer**
- Nothing in the tool; everything in the script the agent wrote. When the script was right
  first time the run took 72 s; when its "answered?" test was wrong it took 224 s.
- No help finding the clickable element: the agent read the DOM itself (7 of 11 commands in run 1 went on quiz 1).
- Waiting for each question to reveal inside one long command.

## What I could not measure

- **Tokens in and out separately:** the harness reports one total per sub-agent.
- **cgroup memory:** not available on this host; PSS sums are given instead.
- **Consent banners and CAPTCHAs:** none appeared (the banner's host was blocked).
- **Real page weight:** pictures and adverts never loaded, for all three tools alike.
- **Whether sub-agents saw only their own tool's guide:** the harness may also have put the
  repository's `AGENTS.md` (lite's guide) into every sub-agent's context as project
  instructions. I could not check; if so, it gave the Chrome agents nothing they could use.
- **Result titles against the page:** taken from the sub-agents' reports, not re-read by me.
- **lite's page area** was 1276x677 inside a 1280x800 window; Chrome's viewport was the
  full 1280x800. Not made equal.
- **Click-speed cause in lite:** measured, not traced.
- Three runs per tool is too few to rank tools whose spreads overlap this much.

## Files

`cloud/race/`: `run.sh` (start and end a run), `bin/` (timed wrappers), `pp.js` and
`guide-puppeteer.md`, `guide-agent-browser.md`, `sampler.py`, `summary.py`,
`prompt-*.md`, `quizzes.txt`, `runs-first/model-same/` (per run: `commands.tsv`, `mem.tsv`, `report.md`).

## After the race: the 1 s click wait, found and fixed

**Cause.** After a click lite asks the page "are you calm?" (`__lite.calm` in
`src/agent.js`), and that question waits on a page timer. WebKit slows page timers to
about one a second in a tab that cannot draw. An agent's session tab is such a tab (it sits
behind the window's own tab), and so is every tab on a headless screen. So each click that
changed nothing visible waited about 1 s for one slowed timer. This is not special to the
cloud: it should apply to `LITE_SESSION` tabs on the laptop too, but that was not measured.

**Fix** (`src/drive.rs`, `smart_tick`): for a tab that cannot draw, lite asks `idle()` itself
every 15 ms on its own timer, which is not slowed. `LITE_HIDDEN_POLL=off` gives the old way.

| 20 answer clicks, quiz 3 | Before | After |
|---|---|---|
| Median reply | 0.990 s | **0.334 s** |
| Range | 0.49-1.28 s | 0.32-0.37 s |

- Still right after the fix: 16 clicks answered the quiz and Skip showed its result; on a
  one-at-a-time quiz the click's reply still carried the next question.
- The remaining 0.33 s is the existing rule that a hidden tab's own pending timers stop
  blocking after 300 ms (`LITE_HIDDEN_FRAMES`). Left as it is: cutting it risks replies that
  miss what the click caused.
- Unit tests 38 of 38; `test_prod6_small` 11/11, `test_prod8_small` 7/7, `test_prod5_pin`
  12/12, `test_prod8_urls` 6/6. The other five checks were not run again.
- **The race was not run again with the fix.** The tables above are from before it. A
  16-question quiz should lose about 10 s of waiting, but that is arithmetic, not a measurement.
