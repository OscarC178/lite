# LITE_QUIET_MS=50 against 300, on Linux (26 December)

A test of the setting, not of a default: the default went back to 300 in `1ae4b00` after a
snapshot straight after opening a GitHub repository page had no controls in 1 of 6 opens at
50 on the laptop. Build tested here: `b912a5a` (default 50 then), with `LITE_QUIET_MS=300`
for the other pass. Linux cloud container, software drawing, one run of each.

| | 50 ms | 300 ms |
|---|---|---|
| Functional checks, 39 files | 370 of 382 | 369 of 382 |
| `recipes.py` | 8 of 8 in 16 s | 8 of 8 in 17 s |
| `recipes2.py` | 8 of 8 in 14 s | 8 of 8 in 15 s |

No check passed at 300 and failed at 50. The one difference is prod6_sessions "refusal rate
under 5 %", 5 of 6 at 50 and 4 of 6 at 300; it comes and goes at 300 in earlier runs too.
The other failures are the same eight at both settings (fix10, fix5, fix6b, fix9, prod3_mem,
prod3_session 4, prod3_targets, prod4_replies), all on the Linux list.

`bench.py`, median ms, two passes each:

| | 50 ms | 300 ms |
|---|---|---|
| small look | 73, 72 | 167, 168 |
| big look (6,000 elements) | 200, 201 | 235, 239 |
| small snapshot / read / find / query | 4 / 4 / 4 / 3 | 5 / 4 / 4 / 4 |
| small click, no change / change | 54 / 54 | 54 / 55 |
| small fill | 56 | 56 |
| small steps x5 | 259, 257 | 258, 258 |
| big snapshot / read / find / query | 33 / 12 / 5 / 15 | 32 / 10 / 5 / 12 |
| big click, no change / change | 118 / 130 | 119 / 130 |
| big fill | 140 | 143 |
| big steps x5 | 656, 642 | 629, 654 |

So the setting only moves `look` on a page that is quiet at once: about 95 ms off a small
local page and 35 ms off a large one. Actions do not use it. These checks are local pages
that load at once; none of them is a page that fills itself in late with no timer or request
pending, which is where the laptop found the miss. The checks cannot show that 50 is safe.

Not rerun: the twelve-task race for lite (dropped when the default went back).
