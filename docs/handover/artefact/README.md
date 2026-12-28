# Data behind the public progress page

Copied on 28 December 2026 from the artefact "Lite browser progress"
(https://claude.ai/artifact/QrEXzKWgoxQn1To8ghxe36), page version 124.

| File | What |
|---|---|
| `findings.json` | One row per measure: ours, what it is set against, the result (26 and 27 December) |
| `ledger.json` | Every idea or test tried, its verdict and evidence, newest first (to 24 December) |
| `issues.json` | Known faults and missed targets |
| `rounds.json`, `agents.json`, `steps.json`, `totals.json`, `log.json` | The agent rounds: purpose, steps, time and tokens |
| `compare.json`, `final.json`, `memory.json`, `sites.json` | Chromium against Lite, memory by round, one tab over 12 sites |
| `race.json` | Ten AI tasks against Puppeteer (18 December) |
| `cloud.json` | Linux and Mac cloud runs (26 December) |
| `page.html` | The page itself as published |

In `ledger.json` the owner's first name is replaced by "the owner"; `cloud.json` was
retyped from the published copy; in `page.html` the author line has the owner name removed. The other files are byte for byte as published.
