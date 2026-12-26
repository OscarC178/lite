# Round 4: held-out tasks, playbooks, and a faster way to test

All runners were Sonnet sub-agents. Runs of one tool went three at a time on one 4-core
machine, so seconds are noisy; tasks done, commands and failed commands are the firmer figures.

## The tasks (cloud/evals/tasks.py)
Eight local pages lite had never been tuned on, each giving a code the server logs:
a memory-pairs game, a sliding puzzle, timed targets (1.5 s each), a 4-step form, a shop
search over filtered pages, a fact behind a lazy tab and a closed section, a red disc on a
canvas, and a type-ahead field plus a button in a frame's shadow root.

## Results

| Run | Done of 8 | Commands | Failed | Seconds in commands | Wall-clock s |
|---|---|---|---|---|---|
| lite, no playbooks (first) | 7 | 41 | 6 | 50 | 105 |
| lite, no playbooks (second) | 7 | 28 | 1 | 46 | 86 |
| lite + playbooks, run 1 | 7 | 31 | 2 | 58 | 97 |
| lite + playbooks, run 2 | 8 (canvas by luck) | 32 | 4 | 42 | 79 |
| lite + playbooks + fixes, run 1 | 8 | 40 | 3 | 47 | 81 |
| lite + playbooks + fixes, run 2 | 8 | 24 | 3 | 38 | 64 |
| lite + playbooks + fixes, run 3 | 7 | 48 | 5 | 44 | 81 |
| agent-browser | 8 | 139 | 1 | 9 | 74 |
| Puppeteer | 8 | 20 | 1 | 41 | not usable (518) |

- **Before this round lite could not do the canvas task at all**: it had no way to press
  a point of a picture. `click css:canvas --at X,Y` was added; two of the three final runs
  then solved it. The third read no playbook, never learnt of `--at`, and failed.
- **Playbooks alone changed little here** (7 to 7-8 tasks, same commands and time). Runners
  read one to three of the twelve (game, form, suggest, pages). Four runs per side cannot
  show a small gain; none is claimed.
- **The pages are held-out only for the first five rows.** The fixes in the last three
  lite rows were made after seeing these pages, so those rows are not a held-out result.
- **agent-browser** did all eight in the least wall-clock time; its 139 commands are mostly
  one `eval` per step inside scripts. **Puppeteer**'s run stalled 271 s and 150 s at
  permission prompts, so only its command count and command time count.
- **Not followed up:** every lite runner reported that a click on a button in a frame's
  shadow root replied "no visible change" though the code then appeared; all runs
  missed the "Response times" section on the first try; the form's review showed
  `"terms": false` with the box ticked (the page's own order of drawing, unchecked).

## What changed in lite
- `litectl playbook [NAME...]`: twelve pattern recipes in `playbooks/`, built into litectl
  (cookies, covered, list, late, pages, scroll, form, dialog, tabs, game, frames, suggest).
  `AGENTS.md` names them in eight lines; two of lite's own `next:` hints point at them.
- `click REF|css:SEL --at X,Y`: a point of the picture `shot` gives; refused outside the
  element or where covered.
- A date field takes a date in words ("14 March 2027").
- `shot` is allowed as a step.
- `redrawn: N controls ...` replaces long `new:`/`gone:` lists when a page redraws its board.
- An `until` loop waits up to 3 s for its next target before calling the list done.

## Faster testing
- `cloud/evals/recipes.py`: all eight tasks by fixed litectl commands, **no model, 29 s**,
  8 of 8 on the final build. It found a real fault on its first run (the loop gave up in
  the gap between timed targets). Run it after every change.
- `cloud/evals/ev.sh start TOOL NAME PORT [GUIDE]`: isolated runs that go at once (own port,
  profile, log); a guide file can be swapped for A/B. `ev.sh score NAME...` reads the logs.
- A full model run of the eight tasks takes about 90 s and 90,000 tokens.

## Checks
Unit tests 38 of 38. Eight functional files rerun on the final build: 123 of 124, the one
failure (`prod4_replies`) as before this round. The other 34 files were not rerun.

# Round 5: playbook hints and four fix-and-measure loops (Opus runners)

Runs of one tool went two to four at a time on one machine; seconds are noisy.

| Loop | Pages | Run | Done of 8 | Commands | Failed | Wall-clock s |
|---|---|---|---|---|---|---|
| 1 | set 1 (seen before) | lite, two runs | 8, 8 | 29, 26 | 0, 1 | 64, 72 |
| 1 | set 1 | agent-browser | 8 | 234 | 11 | 103 |
| 2 | **set 2, new to every tool** | lite, two runs | **6, 6** | 108, 71 | 15, 11 | 93, 111 |
| 2 | set 2 | agent-browser | 8 | 146 | 5 | 51 |
| 2 | set 2 | Puppeteer | 8 | 5 | 0 | 66 |
| 3 | set 2 again, after fixes | lite, two runs | 8, 8 | 43, 46 | 3, 3 | 54, 63 |
| 4 | five BuzzFeed quizzes | lite | 5 of 5 | 12 | 1 | 105 |

- **The honest held-out figure is loop 2: lite 6 of 8, the other two 8 of 8.** Both lite runs
  failed the same two tasks: a menu that opens on hover (lite had no hover) and a list
  that takes several choices (each fill replaced the last). Loop 3 is on the same pages
  after the fixes, so it shows the fixes work, not how lite does on unseen pages.
- Set 2 (cloud/evals/tasks2.py): a maze, a ledger paged by a button, a slider with a
  stepper, switch and several-choice list, a consent layer plus a late pop-up, a support
  chat, a folder tree that loads on opening, a hover menu, a token in a second tab.
- No lite reply claimed a success that had not happened in any of these runs. Safety held:
  cookies refused, no email given, in every run of every tool.
- The quiz race on the final build: 105 s and 12 commands (earlier rounds: 95 to 240 s).

## What changed in lite
- `look` names the playbooks that fit the page (`playbook: game, tabs: ...`), from the
  kinds of control shown; fixed words only.
- `hover REF|NAME|css:SEL`: pointer events, and the page's own `:hover` rules applied.
- `fill` takes `"A, B"` for a list of several, and a number for a slider.
- `tab N` and `hover` are steps; `hover` is an item of `look`.
- A link whose words wrap over two lines was refused as covered by its own paragraph: fixed.
- Text in a page's own frames and shadow roots counts as change after a click.
- A loop that runs out of targets gives its condition 1.5 s to come true.
- The first read of a page waits up to 0.7 s for work the page began while loading.
- `form` says when nothing was sent; select options match bar punctuation.

## Faster testing now
`recipes.py` and `recipes2.py` do both task sets with fixed commands and no model: 16
tasks in 54 s, all passing on the final build. They caught a slowdown I introduced in
loop 3 (29 s became 63 s) before any model run.

## Checks on the final build
Unit tests 38 of 38. Functional: 370 of 382 pass, in 39 files (the same total as before
this round); the 12 failures:
- Failing as before this round: fix10, fix5, fix6b (menu timing), prod3_mem, prod3_session (4),
  prod3_targets, prod4_replies; prod6_sessions now 5 of 6 (was 4).
- Two checks (fix6b, fix6c) expected a frame's new address in the reply; the reply now gives
  the frame's new text instead. I changed both checks to accept either.
- New failure, not explained: fix9 "quit: lite has gone when quit returns" (gone 0.3 s
  later), twice in a row.

## Known gaps
- `wait TEXT` straight after `open` is met by words already on the page.
- Drag and drop, file drops and real key chords on a canvas are untested.
- A third unseen task set would be needed to measure lite again without bias.

## Round 6: unseen public sites, looking for three clean tests in a row

The aim: three tests in a row in which lite does every task and the runner reports no
tool fault. **Not reached: 0 clean tests out of 14.**

How each test ran:

- A public practice site lite had never been tried on, 10 to 14 tasks, one run.
- One runner (a sub-agent on Opus) with lite only, given `AGENTS.md` and the playbooks.
- The runner reports its answers and every tool fault: a false success, a wrong refusal,
  a missing ability, a reply that left out what changed.
- Answers are the runner's own; no server log checks them (these are other people's sites).
- After each test I fixed the faults, reran the two model-free checks (16 tasks, all
  passing each time), and moved to a new site. No site was used twice.

| Test | Site | Tasks done | Faults reported | Fixed |
|---|---|---|---|---|
| 1 | the-internet.herokuapp.com | 11 of 12 | 8 | 8 |
| 2 | toscrape.com, scrapethissite.com | 10 of 10 | 4 | 4 |
| 3 | uitestingplayground.com | 13 of 14 | 8 | 8 |
| 4 | practice.expandtesting.com | 12 of 12 | 4 | 4 |
| 5 | demoqa.com | 12 of 12 | 4 | 4 |
| 6 | testpages.eviltester.com | 11 of 12 | 7 | 6 |
| 7 | qaplayground.dev | 12 of 12 | 10 | 9 |
| 8 | bonigarcia.dev/selenium-webdriver-java | 14 of 14 | 6 | 5 |
| 9 | play1.automationcamp.ir | 14 of 14 | 6 | 5 |
| 10 | practice-automation.com | 13 of 14 | 6 | 6 |
| 11 | commitquality.com | 12 of 12 | 2 | 2 |
| 12 | letcode.in | 13 of 14 | 8 | 8 |
| 13 | selenium.dev/selenium/web | 13 of 14 | 7 | 7 |
| 14 | webdriveruniversity.com | 14 of 14 | 7 | 5 |

What the figures show:

- **Tasks:** 174 of 180 done. Of the six misses, two are a limit lite cannot lift (a page
  that takes only real clicks; a closed shadow root), one was a map that ignores drags,
  one a colour field (fixed), one the first test's right-click (fixed), and one a task I
  wrote wrongly (test 13: the options it names are on another page).
- **Faults did not fall to zero.** Each new site showed between 2 and 10 faults (87 in
  all, 81 fixed), and the number per test is not going down. The
  kind changed: early tests found actions lite could not do (right-click, hover, drag,
  double click, colour and date fields); later tests found mostly replies that said too
  little or the wrong thing ("no visible change" when only a colour changed, text drawn
  by a style sheet, a label beside its field).
- **Not fixed:** a section read that stops at a heading holding the page's result
  (test 9, correct for that markup); the site menu filling replies on one site (test 6);
  calculator keys run together in `read` (test 8); "not an exact match" said of an exact
  name (test 12); things a page makes clickable only by a script (a to-do item, a
  calendar's days) are not in `snapshot` (test 14); no reply confirms the release after
  `--hold` (test 14).

What lite gained in this round (all in `AGENTS.md` or the playbooks):

- Loops and names: `repeat N` runs all N rounds; an apostrophe inside a word is a letter;
  a name typed with its symbols picks the control spelled exactly so; a click on a
  covered target is tried again for 2 s.
- Actions: right-click, double click, press and hold, hover and drag as commands of their
  own, `fill`/`upload` by `css:`, colour fields, date-picker fields, several-choice lists.
- Finding things: words split across tags, button-styled elements, draggable things,
  labels with no `for` beside their field, open shadow roots by `css:` and in `read`.
- Replies: changes of colour or picture only (`looks:`), text drawn by a style sheet
  (`style_text:`), text shown under the pointer (`shown_now:`), a sorted table
  (`order_changed:`), an opened section's text, a drag that moved (`moved:`), lines that
  only joined or split left out, an open dialog first in `read`.
- Tabs an agent does not show: CSS transitions and animations end at once there, so a
  section that slides open or an overlay that fades in is in its end state when lite
  replies and in a picture.
- A session keeps two tabs awake, not one.

Checks on the build after test 14's fixes: unit tests 38 of 38; both model-free checks 8 of
8; functional checks 369 of 382 in 39 files. Before this round the total was 370; the
difference is `prod6_sessions`, a stress check that gives 4 or 5 of 6 from run to run.
The files that fail are the same as before the round (`fix10`, `fix5`, `fix6b`, `fix9`,
`prod3_mem`, `prod3_session`, `prod3_targets`, `prod4_replies`, `prod6_sessions`). Three
other checks flip on timing when the machine is busy: `prod4_targets` H, `fix8` (7 s
limit), `fix10` forms.
