# Guides compared: lite's `AGENTS.md` and agent-browser's `skills get core`

agent-browser 0.45.1, `agent-browser skills get core`: 3,012 words. lite `AGENTS.md`: 842
words, plus playbooks read on demand. Variant under test: `guide-vercel-ideas.md`, 1,117
words (ours, plus the Vercel ideas that have a lite equivalent). `AGENTS.md` is the control.

## What each teaches that the other does not

| agent-browser's guide has, ours does not | lite equivalent | In the variant |
|---|---|---|
| A numbered core loop (open, snapshot, act, snapshot again) | `look`, act by name, read the reply, `steps` | yes, "The loop" |
| "Agents fail more often from bad waits than from bad selectors": wait for what you expect after every page-changing action | `wait TEXT`, `--wait TEXT`; lite also waits by itself for the page to go quiet | yes, two lines in Waiting |
| `--observe` and `snapshot --delta`: ask for the change, not the whole tree | every action reply already is the change (`new:`, `text_new:`, `gone:`) | said in the loop |
| A troubleshooting list keyed by the error text | each error carries `next:`; playbooks | yes, "When a command fails", from the failures our runners made |
| The session name on every command, because a harness may run each command in a new shell | `LITE_SESSION=NAME` before each command | yes, one clause |
| Screenshot only when asked or for a canvas | `shot` | yes, one line |
| Scoped reads (`snapshot -s`, `read --filter`, `get text @e1`) | `look --for`, `read --section`, `query` | already ours |
| `eval` to pull data out | none for agents (`query --attrs`) | no |
| Login vault, `--restore`, proxies, recording, WebMCP, saved flows, other skills | `login`; the rest has no equivalent | no |
| A "load more when you need it" table | the playbook list | already ours |

| Ours has, agent-browser's does not |
|---|
| One command per turn: `look URL 'click X'`, `steps` with `if`, `until`, `repeat`, `form` |
| Acting by visible name, with a refusal and `candidates:` when two controls share it |
| "Never summarise a page, or say something is not on it, until you have read or searched all of it", and the `progress:` / `cut:` marks that say a reply was cut |
| What a refusal means: hidden, disabled, covered or stale targets are refused and nothing is done |
| The reply fields (`did:`, `nothing:`, `failed:`, `page: new`) |
| Playbooks by kind of page (cookies, pop-up, list, endless scroll, many-step form, game) |
| A held page dialog; a POST never sent twice; a killed command may have acted |
| "Do not try to pass a bot check" |

## Is agent-browser's guide tuned for current Claude models?

Nothing in its text names a model. It is written for agent harnesses in general and is in
the skill format Claude Code reads (`allowed-tools` front matter). It does show knowledge of
how such harnesses behave: a new shell per command, context compaction, token cost of
screenshots. Whether it holds up on the newest model is a measurement: see the results below.

## Results (26 December)

All runs in the Linux cloud container (software drawing, no graphics chip), build `1ae4b00`
(page-read wait 300 ms), one fresh browser and profile per run, runners on the same larger
model unless said. "Turns" is the runner's tool calls as the harness counts them, which
includes reading the prompt and the guide (2 of them). Time figures come from each run's
`commands.tsv` (`gstat.py`); tokens are the runner's total. Set up with `gc.sh`.

**Page width in these runs.** A stray lite window shared the headless desktop all through
these runs, and runs started side by side share it too, so lite's pages were 420 to 640 px
wide, not 1280 (found afterwards, in site test 35). Both guides ran under the same
condition, so the comparison between them stands; lite's times against agent-browser
(which had its full 1280) do not compare like with like, and the canvas pictures runners
called narrow were this.

### lite: our guide against the variant

Twelve public-site tasks (`h2h`), three runs each, in run order:

| | Our guide (`AGENTS.md`) | Variant (`guide-vercel-ideas.md`) |
|---|---|---|
| Tasks right, of 12 | 12, 12, 12 | 12, 12, 12 |
| Turns | 9, 9, 11 | 6, 9, 6 |
| Commands | 15, 15, 14 | 23, 15, 13 |
| Failed commands | 1, 1, 1 | 1, 2, 0 |
| Seconds inside the tool | 20.2, 19.1, 18.0 | 17.9, 18.5, 14.5 |
| First command to last, s | 35.1, 32.8, 31.7 | 32.4, 31.4, 23.8 |
| Runner's whole time, s | 46.3, 48.8, 44.2 | 49.2, 48.5, 38.6 |
| Tokens, thousands | 86.7, 88.4, 88.3 | 91.5, 88.3, 89.0 |

Eight fixed local tasks (`prompt.md`: two games, a reflex test, a wizard, a shop, a tabbed
page, a canvas, a type-ahead), three runs each:

| | Our guide | Variant |
|---|---|---|
| Tasks done, of 8 | 8, 8, 8 | 8, 8, 8 |
| Turns | 12, 20, 12 | 11, 10, 10 |
| Commands | 25, 41, 33 | 31, 35, 45 |
| Failed commands | 1, 3, 0 | 3, 1, 1 |
| Seconds inside the tool | 28.8, 41.0, 24.2 | 38.7, 21.9, 31.6 |
| First command to last, s | 60.3, 69.4, 46.9 | 64.2, 41.6, 55.6 |
| Runner's whole time, s | 72.0, 80.8, 57.1 | 77.3, 53.2, 68.8 |
| Tokens, thousands | 91.5, 88.8, 88.9 | 90.2, 88.7, 89.6 |

Reading it:

- **Right answers: no difference.** 36 of 36 and 24 of 24 under both guides.
- **Tokens: no difference** (means 88.8 against 89.5 thousand; the variant is 275 words
  longer and that is about all that shows).
- **Turns: the variant is lower** in 4 of 6 pairs and level or lower in all six (means
  12.2 against 8.7). This is the one figure where the ranges barely overlap on the fixed
  set (12 to 20 against 10 to 11). It comes from the line that says to put independent
  `litectl` commands in one shell call: runners under the variant did.
- **Time: inside the spread.** Means favour the variant by 1 to 3 s, but single runs under
  one guide differ by 10 to 25 s on the fixed set, more than the guides differ.

Verdict by the rule asked for (right answers, then tokens, then time): a tie on all three
within run-to-run spread. Our guide is not the weak part on these tasks. The one idea worth
taking is the batching line, for fewer turns; the rest of the variant (numbered loop,
wait-first lines, error list) showed no effect that six runs can separate from noise. The
variant is kept here as a file, not swapped in for `AGENTS.md`.

### agent-browser with its own guide, two model tiers

Twelve public-site tasks, two runs per tier:

| | Larger model | Smaller model |
|---|---|---|
| Tasks right, of 12 | 12, 12 | 12, 12 |
| Turns | 6, 7 | 21, 18 |
| Commands | 49, 56 | 58, 62 |
| Failed commands | 0, 0 | 4, 5 |
| Seconds inside the tool | 7.7, 6.8 | 7.6, 7.7 |
| First command to last, s | 17.8, 16.3 | 36.4, 34.2 |
| Runner's whole time, s | 29.3, 29.4 | 48.1, 48.3 |
| Tokens, thousands | 83.9, 85.1 | 95.1, 90.1 |

Same answers on both tiers. The smaller model took three times the turns, failed 4 to 5
commands a run (an unsupported `find … dblclick`, a refused click on a time field's inner
part, guessed selectors) and used more tokens, so Vercel's guide does not carry a smaller
model as well as a larger one. Nothing in it is specific to a model.

Against lite on the same tasks and larger model: agent-browser 16 to 18 s first to last and
7 to 8 s inside the tool; lite 24 to 35 s and 15 to 20 s. Half of lite's in-tool time is
`look` (6 to 12 s a run over about eight page loads); see the page-load note below.

### Faults in lite that these runs turned up (not fixed during the comparison)

- `look URL 'query …' 'find …'` runs the query and the search and prints neither result.
- In `steps`, `fill "css:.new-todo" "Buy milk"` with a quoted selector is read as a label.
- `until text X: click Y` does not look at its condition again when `Y` has gone, and
  reports an error although the condition is met.
- A click that only redraws the same content gets no `nothing:` line.
- `look URL 'click TAB'` can return while the panel still says "Loading…".
- `shot` straight after `open` can be blank; pictures were about 420 px wide, not 1280.
- `steps` replies are long (every redraw listed); runners cut them with `tail` and lost
  results. `query` has no `--limit`. `reload` is refused inside `steps`.

### Page-load time: cloud against a laptop, and software drawing

On the owner's laptop the same Wikipedia read was 759 ms for lite against 716 ms for
agent-browser (median of 5, warm). In the cloud container WebKit's load is about 1.0 to
1.2 s against Chrome's 0.5 to 0.7 s. Six `look`s of one Wikipedia article in a row, ms,
first is cold:

| Setting | ms |
|---|---|
| default | 2145, 1194, 675, 1033, 1029, 1268 |
| `GSK_RENDERER=cairo` | 1881, 1169, 683, 625, 1014, 1007 |
| `WEBKIT_DISABLE_COMPOSITING_MODE=1` | 1888, 1190, 1066, 623, 641, 1022 |
| `WEBKIT_DISABLE_DMABUF_RENDERER=1` | 1877, 1198, 663, 661, 1024, 1019 |

None of the three settings changes it: every row has the same two clusters, about 650 ms
and about 1,020 to 1,200 ms. So the drawing path does not explain the cloud gap. The fast
cluster is at the laptop's figure; what puts a load in the slow cluster was not found (the
same address, seconds apart, lands in either).
