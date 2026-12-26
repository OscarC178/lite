# Scorecard: what a Chrome product manager would ask

Three browsers, same machine, same pages, same order of pages, clean profiles, one browser open at a time:
**Chromium** (before), **plain WebKit** (engine only, research/wk.py style), **Lite** (after).
At least 3 runs; report median and worst. Say where Lite loses. A missing number is shown as "not measured", never guessed.

| Area | Metric | Better |
|---|---|---|
| Memory | 1, 5 and 15 tabs settled (Pss + compressed swap, all processes); peak while loading; after 10 min idle | lower |
| Start | Cold and warm start to usable window; to first page painted | lower |
| Page speed | LCP, CLS and time to load on fixed pages; click-to-response (INP where supported, else event-to-next-frame) | lower |
| Engine speed | Speedometer 3.1 score (JIT settings as shipped) | higher |
| Smoothness | Scroll frame time: median, p95, share of frames over 33 ms | lower |
| Tabs | Switch to awake, frozen and asleep tab | lower |
| Stability | Page crashes per 100 page loads; orphan processes | lower |
| Compatibility | Share of a fixed 30-site list that loads and looks usable; list each failure | higher |
| Power | CPU seconds over 5 min idle with 15 tabs | lower |
| Privacy | Connections made in 5 min idle on a blank page; third-party hosts contacted per page | lower |
| AI use | Success rate, output characters and seconds for the fixed AI tasks, against agent-browser | mixed |
| Adoption (local only) | Pages the owner had to reopen in Chromium; days used. Counted on this machine, never sent | lower / higher |

Results live in `bench/results.json`: one row per metric, browser and round, with median, worst, runs, unit, date and the script that made it.

## Home page
- Opens on start and on a new tab. Shows before (Chromium) and after (Lite) with plain WebKit as a third view, plus live memory for this session.
- Reads `bench/results.json`. No number may be typed into the page. Show losses as clearly as wins.
- Also: address box, top sites stored locally, round-by-round progress, what worked and what failed from the log.
- Plain words, short lines, colour, gentle motion that respects reduced-motion. Use the `ui` skill.
- It must practise what it preaches: one local file, no network requests, no framework, under 15 MB more than a blank tab, no work when hidden.

## 15-tab rule (from round 2)
With one tab awake, the total depends mostly on which page is in front. So always take it three ways, with the same 15 sites loaded: a light page in front (Wikipedia), a news page (BBC) and a heavy page (IMDb). Load the 15 sites once, then bring each of the three to the front in turn and take the figure after 25 s and 60 s. The pass mark applies to each case separately. Never report one without the others.
