# T4 tasks (round 1, B-f)

Five tasks on local fixtures in `tests/fixtures/`. `bench/t4.py` runs each with lite
(`litectl`) and then with agent-browser 0.45 (headless Chromium), after lite has closed.

**What is measured:** success, number of commands, characters the agent reads (all
stdout of every command), and seconds (wall time, tool already started; start-up
measured separately).

**Who drives:** a fixed script, not a model. It follows the shortest sensible path for
each tool, finds refs by reading that tool's own snapshot text, and re-reads the page
if the result is not there yet (lite: `read`; agent-browser: `wait 500` then
`get text body`, as its guide says to wait rather than poll). This makes the counts
repeatable but is not the "same model" test in PLAN.md T4; a model run is still to do.

| # | Fixture | Task | Done when |
|---|---|---|---|
| 1 | login.html | Sign in as `ada` / `analytical` (local fake form, 400 ms delay) | page says "Welcome, ada" |
| 2 | covered.html | Buy the item; a cookie banner covers the button | page says "Bought" |
| 3 | controls.html | Name "Ada", colour Green, tick "I agree", Send | "Sent name=Ada colour=g agree=true" |
| 4 | controls.html | Open "Menu" and choose "Second item" | "Menu Second item" |
| 5 | delayed.html | Press "Step 7" and get its result (1.2 s delay) | "Done 7" |
