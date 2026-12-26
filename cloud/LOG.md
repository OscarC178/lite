# Log of the cloud work on `prod9`

One place for what was done, newest first. Each line names the commit; the detail and the
numbers are in the file named. Add a line here with every commit that changes lite.

## Where the detail is

| File | Holds |
|---|---|
| `cloud/RACE-RESULTS.md` | First race: five quizzes, three tools, nine runs |
| `cloud/RACE-RESULTS-2.md` | Second round: quiz rerun, read-and-decide, hostile pages |
| `cloud/RACE-RESULTS-3.md` | Third round: fix loops, red team (security) findings |
| `cloud/RACE-RESULTS-4.md` | Held-out task sets, playbooks, and the 14 web tests (Round 6) |
| `cloud/AUDIT.md` | Speed before and after, what can be cut, the Mac port, saved logins |
| `cloud/MAC.md` | lite on macOS: how it works, test results, gaps |
| `cloud/evals/` | Task pages, model-free checks (`recipes.py`, `recipes2.py`), `bench.py` |

## Log

| Commit | What |
|---|---|
| (cloud session, 26 Dec, last before the pause) | Guide comparison (`cloud/evals/GUIDES.md`): our guide and a variant with Vercel's ideas tie on right answers, tokens and time; the variant only cuts turns. `LITE_QUIET_MS` 50 against 300 (`cloud/QUIET-50.md`). Software drawing does not explain the cloud page-load gap. A stray lite window on the cloud's headless desktop halved every lite page's width from about 12:45 UTC, so that afternoon's lite runs there were at 420 to 640 px; `run.sh start` now warns. Web test 35 (bulma.io) at full width: 13 of 14, no fault. Web test 36 (picocss.com): 14 of 14, two faults, both open (a read after a side-menu click saw the old page once, not reproduced in 20 tries; the reply to closing a modal comes during its closing animation). `litectl`: `look` prints the results of `query` and `find` items, a quoted `css:` selector in `fill`, `until` ends when its condition came true as its step failed. Mac: see `cloud/MAC.md`, "Runs of 26 December, afternoon": blank first read still intermittent, newest quit change not yet seen on a Mac. |
| (next) | Web test 34 (headlessui.com): 14 of 14 tasks (8 of them at the example's own address), one fault, fixed: an example shown in a frame got no animation frames and no end to its transitions in a tab that is not drawn, so its dialog could not be closed and its open lists read as hidden. The tracker script now runs in every frame. Full checks after it: 370 of 382 (fix9 15 of 16, which comes and goes). |
| eaef7da | Mac checks on the newest build (run 51954971991): 7 failures not on the list. Five of them one fault, fixed: the first `look` after a start was answered with a blank page, because WKWebView runs lite's script in about:blank and that answer passed for a loaded page; a blank page now counts as no answer while the asked-for page has not started. fix7c and fix7d (time limits set on Linux) are on the list as Mac-only. |
| 6a6e457 | Web test 33 (element-plus.org): 14 of 14 tasks, one fault, fixed: a query right after a menu opened called its items hidden, because the menu was still see-through. Frames are counted to depth 4 (was 2) and waited for 600 ms in a tab that is not drawn (was 150); a read waits up to 700 ms for a fade under way or about to start. Also `LITE_SETTLE_LOG=1`, which traces a slow read: on the head-to-head's Wikipedia pages most of lite's time is WebKit's page load. |
| bc8aa36 | Web test 32 (mdbootstrap.com): 14 of 14 tasks, one fault, fixed: a control cut off by the edge with a strip still in view was refused as off screen; the strip is clicked now. Second QA pass on the Mac port (ready with gaps): `bench.py` fails when a command fails; the Mac smoke test names what stays after quit apart from what stays after kill -9; window and timing steps run after a smoke failure. Mac run 51952461809 on the newest build failed its smoke test on one line (two WebKit processes still there 10 s after kill -9); every other line passed. |
| ecd40d7 | Web test 31's two faults fixed: the page's `:hover` and `:focus` rules are changed in place, so the mark counts wherever the rule stands (`@layer`, nested rules, `:not()`); in a tab that is not drawn the focused element carries a focus mark (a collapse that opens on focus stayed shut); `hover` reports a tooltip the page draws by style alone. |
| 66be3f2 | Head-to-head on twelve unseen tasks (`cloud/evals/h2h/RESULTS.md`): all three tools 12 of 12; lite the slowest (about 31 s first command to last, agent-browser 19, Puppeteer 13). Fixed from it: `fill css:.a .b TEXT` finds where an unquoted selector ends; `press KEY css:.a .b` keeps the selector whole in steps. Web test 31 (daisyui.com): 12 of 14, two faults open (`:hover` and `:focus` rules inside style layers). Mac: run 51950861026 on the public repository passed (build, unit tests, smoke, window, 16 fixed tasks, timing). |
| 0a13d3c | Web test 30 (getuikit.com): 14 of 14 tasks, three faults, all fixed: `hover` now undoes rules that hold while the pointer is away (`:not(:hover)`, which hid a slideshow's arrows); a line the page hid is `text_gone`, where the reply said "reordered"; `read --section` leaves hidden text out as one line, as `read` does. |
| d9f5e7e | Web test 29 (primevue.org, Vue/Nuxt): 14 of 14 tasks, one fault, fixed: **an action now waits until a server-drawn page's script has taken its controls over** (up to 12 s from the page's start; Vue, Nuxt, React, Next, umi marks). A click right after `open` said it was made and did nothing. Also cures the same fault left open in test 23 (ant.design). Clean count back to 0. |
| e209193 | **Web test 28 (W3C ARIA pattern examples): no fault that blocked or misled; clean (1 of 3).** 11 of 14 tasks done; the other three named items that are not on the pages (my task text), and lite said so correctly. |
| e52e939 | Web test 27 (flowbite.com): void; the site put up a bot check on every page and the runner stopped as told. `look` now says in its own words that a page looks like a bot check and to stop. |
| 7875498 | Web test 26 (chakra-ui.com): 14 of 14 tasks, one fault, fixed: a `fill` step with a css selector that has spaces (quoted it was read as a label, unquoted it was cut at the space). The drawer's Cancel does nothing in Chrome either. Clean count back to 0. |
| 2fb04fa | **Web test 25 (radix-ui.com, React primitives): 14 of 14 tasks, no fault that blocked or misled. First clean test (1 of 3).** One convenience added from its minor notes: with a modal open, a name shared by a control in the dialog and one behind it means the one in the dialog. |
| 1d5cf8c | Web test 24 (semantic-ui.com, jQuery): 14 of 14 tasks, three faults, all fixed. **A page in a tab that is not drawn is now told it has focus** (`document.hasFocus()`, `matches(':focus')`): a live search ignored typed text because its field did not count as focused. A reply waits up to 150 ms for a frame the action asked for (a sidebar shown in the next frame was "no visible change"). Several plain elements with the same words are listed as candidates. |
| d451e6d | Web test 23 (ant.design, React): 14 of 14 tasks, three faults. Fixed: **CSS animations and transitions now end in a tab that is not drawn**, with their end events (a closed modal stayed over the page, waiting for `animationend`); `fill` sets a slider the page builds itself (arrow keys, else a press on its track). Not fixed: on a heavy page, clicks made before the page's own scripts are ready do nothing, and `open` gives no sign of that. |
| 975be89 | Web test 22 (shoelace.style, web components): 9 of 14 tasks done fully; a site pop-up never closed and covered every page. Fixed: **animation frames and script-started animations now run in a tab that is not drawn** (a frame is a 33 ms timer; an animation with an end goes to its end and sends its finish event), so pop-ups, dialogs, drawers and toasts open and close; a component's shell with no box of its own (`display:contents`) counts as shown when its contents are drawn; buttons, switches and fields inside a component are named by the component's own words; replies wait for frames an action starts. |
| a091953 | Web test 21 (mui.com, React components): 14 of 14 tasks, three faults, all fixed. A see-through tick box or radio lying over a drawn switch counts as shown; a hidden radio whose place other labels take is pressed through its own label (star ratings); a click on a switch or tick box says which way it now stands; `fill css:SELECTOR` takes a selector with spaces inside brackets. |
| (next) | Mac, after an independent review, **not run on a Mac**: `upload` and `login` get their arguments; a form is no longer taken for one sent again after a Back that loaded nothing; script calls of a new page are not ended; a page process that does not end is reported; back/forward cache off as on Linux; private calls guarded; request kinds corrected; the Mac checks can now fail. List in `cloud/MAC.md`. |
| f7b61ed | Web test 20 (getbootstrap.com): 13 of 14 tasks, four faults, all fixed. **IntersectionObserver works in a tab that is not drawn** (a stand-in measures targets after a scroll, an action and five times a second), so scroll-driven highlights and lazy parts work; smooth scrolls happen at once there; a reply names an inner box that scrolled (`scrolled_box:`); a `css:` target with spaces and quoted attributes is one target in `steps`. The first site tried for this test put up a bot check after one page; the runner stopped and that run is void. |
| e8543f3 | Mac: `mem` has `pss_mb`; the smoke test covers a cookie kept over a restart and what is left when lite is killed. |
| 350d832 | Mac: lite's own boxes over a page (crashed, form not sent again, stopped drawing) are seen; Command works as Ctrl; `cloud/mac/window.sh` tests the window with a real mouse and keys. |
| 1972943 | Mac: a script call the page can no longer answer fails at once, not after 3 s. |
| f794b17 | Mac: start-up 15 s to under 2 s where there is no graphics chip: GTK draws lite's bars without OpenGL. |
| cb1c8ee | Mac: a form is never sent again by waking or restarting a tab; `scripts` finds a script WebKit had in memory; the memory limit is kept by putting tabs to sleep; `LITE_WK_LOG=on` logs what WebKit says. |
| 451d64c | Mac: memory of each tab's page in `mem`; a process that has ended but is not collected counts as gone; more of the checks can run there. |
| 84c3b26 | **Mac build, first version**: `src/wk.rs` stands in for the `webkit6` crate on macOS (Apple's WKWebView); `src/plat.rs` holds the few system calls that differ; `cloud/mac/` starts and tests it; the Actions workflow builds and runs it on a Mac. Linux code is unchanged behind `cfg` gates. |
| 745dc41 | Web test 19 (tutorialspoint practice): 11 of 14 tasks; the three misses are the site's (no right-click handler, tooltips never set up, the sortable rows need a handle that is not there). One misleading reply fixed: a click that starts a repeating timer (a progress bar) said "no visible change"; it now says a timer is still running. `hover` gives an element's `title` (the browser's own tooltip). |
| 73cc9a8 | **Guide comparison** (Opus, one run each per task set): short guide 8/8 and 8/8 (23 and 42 commands, 52 and 44 s); long guide 8/8 and 8/8 (32 and 26 commands, 59 and 34 s). No clear difference, so the short guide stays (it saves about 1,400 tokens a run). `hover`/`click NAME` match an element's own words when more is hidden inside it (a menu title); a page-built switch takes `fill NAME on`/`off`. |
| d5fdde7 | Web test 18 (ultimateqa): 12 of 12 tasks, one misleading reply: a tab whose words fade in by script was reported before they showed; the reply now waits for such a fade (700 ms at most). Style-sheet text in a shadow root is no longer given as page text. **One list of step commands** in `litectl` (three copies had drifted): `look` now takes `back`, `tab N`, `dialog`, `upload`, `query`, `find` as items. **Guide** 10,650 to 5,170 characters with playbooks `click` and `steps`. |
| 665c597 | Web test 17 (globalsqa, widgets in frames): `hover`, `drag`, right-click, double click and `--at` now reach a frame (they were plain clicks there); a `css:` target not on the page is looked for in frames; what is in a frame that is not displayed no longer counts as shown (names were refused as ambiguous). **Page timers run at full speed in an agent's tab by default** (a download bar: over 30 s to 7 s; advert-heavy page re-measured, no slower). |
| 37f614d | Web test 16 (testautomationpractice.blogspot): `find` and `read` cover open shadow roots, nested ones too; `press KEY css:SEL` works, an unknown press target is refused; `press`/`upload` with `css:` work as commands of their own; a list with the same option twice takes the first. |
| 0abca35 | Web test 15 (qa-practice): a link inside a button of the same name is one control; a click on a control lands on a control inside it. |
| 66124b3 | **Old branches deleted.** The call sites of the retired on/off switches are gone, with the branches they guarded and 30 functions nothing calls any more: about 470 lines removed across 14 Rust files. Switch functions that had become always-true are inlined. |
| f5049a4 | **Large pages 4 to 8 times faster.** A control's label was looked up by a search of the whole page, once per control: click on a 6,000-element page 545 ms to about 120 ms, snapshot 252 ms to 30 ms. **Cuts:** old name matcher, unused click-through code, 21 dead page options, an unused function, the old experiment program (about 330 lines). **Switches:** 194 on/off switches that no check or script sets are no longer read (`src/switches.txt` lists the 51 kept); their old branches are still in the code. |
| 84ee0dd | Clicks in an agent's tab 0.31 s to 0.06 s (a wait for frames that never come). Cookies kept on disk, so sign-ins survive a restart. `cloud/AUDIT.md`. |
| b2ca55d | `cloud/evals/bench.py`: times each command with no model. |
| a55883c | Web test 14 (webdriveruniversity): exact names with symbols, covered-click retry, radios named by the words after them, reason given for a hidden match. |
| 73acfbe | Web test 13 (selenium.dev test pages): `repeat N`, apostrophes in names, shadow roots in `query`, frames in `read`. |
| 59cce58 | Web test 12 (letcode): read-only fields, `click --hold`, order changes, shadow roots in `read`. |
| 0fdc972 | Web test 11 (commitquality): labels after radios; lines that only joined or split. |
| 184e865 | Web test 10 (practice-automation): labels beside fields, draggable things, `hover` and `drag` as commands. |
| b8f7837 | Web test 9 (automationcamp): sleeping tabs, star marks, replies that named the wrong thing. |
| 263e55f | Web test 8 (bonigarcia): date-picker fields, button-styled elements, class-disabled links. |
| 452d9e7 | Web test 7 (qaplayground): look-only changes, style-drawn text, hover reveals, animations in an undrawn tab. |
| 6f9a7f8 | Web test 6 (eviltester): colour fields, double click on Enter, hover and article replies. |
| 80f7038 | Web test 5 (demoqa): opened sections, squeezed-shut text, unlabelled fields. |
| 69acedc | Web test 4 (expandtesting): click by words, drag reports the move, fading tooltips, double click. |
| 0d7a85b | Web test 3 (uitestingplayground): pointer enters before a click, links with handlers, covered mark. |
| a3d5f87 | Web test 2 (toscrape, scrapethissite): `read` on listing pages, unknown `query` options. |
| 16db28e | Web test 1 (the-internet): `drag`, right-click, `css:` targets for `fill` and `upload`. |
| 914f701 | Round 5 loops 2-3: `hover`, several-choice lists, sliders, `tab` as a step, wrapped links. |
| bb9567b | Playbook hints in `look` replies; second held-out task set. |
| e5e8c83 | Held-out task pages, parallel harness, model-free check; the twelve playbooks. |
| 167089a | Reads on pages that stay loading; click reaches what is inside a container; two leaks closed. |
| ba427b3 | Security fixes from the red team (`file:` addresses, `upload`, `shot`, downloads, page text in lite's own lines). |
| bb25cad | A bad link no longer breaks every command; script search safe on odd text. |
| 6cf3092 | `click css:`, `dialog` as a step, `wait` names new controls. |
| b97a59a | lite sends the scroll event in an agent's tab (endless lists now load). |
| 8a95d01 | Click reply 0.99 s to 0.33 s in an agent's tab. |

## Checks on the latest build (f5049a4)

Unit tests 38 of 38. Both model-free checks 8 of 8 (16 s and 15 s). Functional checks 370
of 382 in 39 files: the same total and the same failing files as before the cuts and the
speed work, so the cuts broke nothing the checks cover.

## Open

- The page script still carries the old release constants (`FIX6`, `FIX8`, `FIX9`, `FIX10`, `P4`, `P5S`, `RJ`); lite now always sends them on, so their off sides can go too.
- `DEVELOPING.md` still lists the retired switches.
- The command lists in `tabs.rs` and `drive.rs` are still kept by hand (litectl's are one list now).
- One view of the page per command; one target finder.
- A click sent straight after `open` can land before the page's own script is ready (about 0.3 s on one site) and is ignored.
- First read of a page in an agent's tab can wait up to 0.7 s; `form` waits 5 s per step
  when Submit is on a later step.
- Web tests: 14 run, none clean under the strict rule. From test 15 only faults that block
  or mislead are counted and fixed.
- Security items still open from the red team: see `cloud/RACE-RESULTS-3.md`.
- Mac build: works; the last commit (`e8543f3`) still has to run on a Mac (GitHub billing). Gaps: `cloud/MAC.md`.
