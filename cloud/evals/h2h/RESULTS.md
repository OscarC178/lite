# Head-to-head, 26 December: lite, agent-browser, Puppeteer on twelve unseen tasks

Tasks: `prompt-lite.md` (the same list in each tool's file). One Opus runner per run, one
browser at a time, same Linux cloud machine. Figures are per run, in order.

| | lite | agent-browser | Puppeteer |
|---|---|---|---|
| Runs | 3 | 2 | 2 |
| Tasks answered the same, of 12 | 12, 12, 12 | 12, 12 | 12, 12 |
| First command to last, s | 29.4, 32.7, 30.6 | 20.5, 17.3 | 9.7, 15.9 |
| Seconds inside the tool | 15.4, 17.4, 14.1 | 8.3, 7.2 | 4.2, 5.8 |
| Commands | 16, 16, 18 | 52, 49 | 4, 4 |
| Commands that failed | 1, 1, 2 | 0, 0 | 0, 0 |
| Tokens (harness total) | 93,131 / 93,330 / 91,825 | 89,447 / 88,663 | 80,177 / 80,035 |
| Peak memory, MB (summed PSS) | 841, 825, 819 | 910, 890 | 788, 917 |

- Two task labels ("Initial release", "Designed by") are not on the live Wikipedia pages;
  every tool said so and gave the nearest row. Counted as answered the same.
- lite's failed commands: `fill css:.a .b TEXT` (runs 1, 2) and `press KEY css:.a .b` (run 3)
  in `steps` cut the selector at a space. Both fixed after the runs; not rerun.
- lite spends about twice as long inside its commands as agent-browser. Traced with
  `LITE_SETTLE_LOG=1` on the Wikipedia articles, where most of it goes: one `look` took
  1,558 ms, of which 1,246 ms was WebKit loading the page (Chrome's `open` of the same
  article took 500 to 700 ms), 234 ms was lite waiting for the page's own scripts to finish
  and then 150 ms of no change, and 70 ms was reading. Three ways to wait less were tried
  (not counting changes in `<head>`, asking the page instead of WebKit whether it has
  loaded, reading before the last picture) and none gave a gain that held over three runs,
  so none was kept.
- Claude in Chrome was not run: it needs a signed-in desktop Chrome.
- Logs: `cloud/race/runs/h1-*`, `h2-*`, `h3-lite`.
