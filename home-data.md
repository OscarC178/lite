# Home page data format (round 2 draft)

The app hands `home.html` one JSON object. The page never fetches anything and never holds a figure of its own.

## How the app passes it

1. Before the page's scripts run (a WebKit user script at document start, in the page world):
   `window.__LITE_HOME__ = { ... };`
2. Later, at any time: `liteHome.load(object or JSON string)` replaces all data, and
   `liteHome.setMemory({ "mb": n, "tabs": n, "awake": n, "at": "text" })` updates the live figure.
   The app should stop calling `setMemory` while the tab is hidden; if it does call, the page only stores the last value and draws it when shown.

No object, or an empty one: every figure says "not measured yet". A broken object: the banner says "Data could not be read." and nothing else is shown.

## Top level

| Key | Type | Meaning |
|---|---|---|
| `version` | number | `1` |
| `sample` | boolean | `true` shows the "Sample data" banner. Any round title or summary, log title, or row note or script containing the word `SAMPLE` also shows it. |
| `generated` | string | When the object was made |
| `rows` | array | Results, one per metric, browser and round (below) |
| `metrics` | array | Optional. Extra metrics, or new labels or direction for built-in ones |
| `rounds` | array | Optional. `{ round, date, title, summary }` |
| `log` | array | What worked and what failed (below) |
| `memory` | object | Optional. `{ mb, tabs, awake, at }` for this session |
| `topSites` | array | Optional. `{ url, title, count }` from the app; merged with the sites the page stores itself |

## `rows`: same fields as a row in SCORECARD.md

| Field | Type | Notes |
|---|---|---|
| `metric` | string | Metric id, e.g. `memory.tabs15` (list below). Letters, digits, `.` `_` `-` only. |
| `browser` | string | `chromium`, `webkit` or `lite`. Anything else (e.g. `agent-browser`) is ignored for now. |
| `round` | integer | Round number |
| `median` | number | Missing or not a number: shown as "not measured yet" |
| `worst` | number | Worst run |
| `runs` | integer | Fewer than 3 is flagged on the page |
| `unit` | string | e.g. `MB`, `ms`, `%`, `score`. Two browsers with different units are not compared. |
| `date` | string | When measured |
| `script` | string | Script that made it |
| `note` | string | Optional, short |

Lite figures come only from the round chosen. Chromium and plain WebKit may come from the latest earlier round, and the page then says "from round N".

## Metric ids (built in; labels and direction only)

| Area | ids | Better |
|---|---|---|
| Memory | `memory.tabs1`, `memory.tabs5`, `memory.tabs15`, `memory.peak`, `memory.idle10` | lower |
| Start | `start.cold`, `start.warm`, `start.firstpaint` | lower |
| Page speed | `page.lcp`, `page.cls`, `page.load`, `page.click` | lower |
| Engine speed | `engine.speedometer` | higher |
| Smoothness | `smooth.median`, `smooth.p95`, `smooth.over33` | lower |
| Tabs | `tabs.awake`, `tabs.frozen`, `tabs.asleep` | lower |
| Stability | `stability.crashes`, `stability.orphans` | lower |
| Compatibility | `compat.sites` | higher |
| Power | `power.cpu` | lower |
| Privacy | `privacy.idle`, `privacy.thirdparty` | lower |
| AI use | `ai.success` (higher), `ai.chars` (lower), `ai.seconds` (lower) | mixed area |
| Adoption | `adoption.reopened` (lower), `adoption.days` (higher) | |

`metrics` entries: `{ "id", "area", "label", "better": "lower" | "higher" | "mixed", "unit" }`. A `mixed` metric shows figures but no better/worse verdict.

## `log`

`{ "round": 2, "outcome": "kept" | "optional" | "dropped" | "failed", "title": "...", "detail": "..." }`
`kept` and `optional` (per-site setting) go under "What worked"; `dropped` and `failed` under "What failed".

## Limits and safety

- All text is shown as plain text (`textContent`), never as HTML. Text is cut at a few hundred characters.
- Only `http` and `https` addresses become links. Others are dropped.
- At most 5000 rows, 500 log lines, 200 rounds, 24 sites are read.
- Keys `__proto__`, `constructor`, `prototype` are refused as metric ids.

## Gap to close

`bench/results.json` today does not use this row shape (it has `test`, `pass`, `detail`, `power_profile` and no `median`/`worst`/`runs`). The app, or a small converter, must map it to these rows; the page will not guess.
