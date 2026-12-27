# steps: several actions in one command, loops and conditions
1. `litectl steps 'STEP' 'STEP' ...`: up to 20 steps in order. A step is a page command as
   on its own (`open`, `read`, `click`, `fill`, `wait`, `back`, `tab N`, `hover`, `shot`...).
2. `try STEP` (or `try: STEP`; in `look` too): a failure is reported (`failed (try ...)`) and
   the rest still runs.
3. `repeat N: STEP; STEP` (N up to 20) runs N rounds, or fewer when the list ends (`Next`
   greyed out, gone, or changing nothing), and gives what every round read:
   `'repeat 20: read; click "Next page"'` reads them all. It waits up to 4 s for each page's
   rows. `stopped: may not be the end` (exit 1): you have only part of the list.
   `until COND: STEP; STEP` stops when COND is true, after 20 rounds or 60 s, or when nothing
   more shows (`rounds:` says why; COND never true: first line `... stopped unmet`, exit 0).
4. `if COND: STEP; STEP else: STEP` (`else:` optional).
5. COND: `text WORDS` (shown now; `wait` first for late text; quote WORDS that hold `: `),
   `count CSS >= N` (or `>`, `<`, `<=`, `=`), `exists CSS` (shown elements; `count --all CSS`
   every match); `not` negates.
6. It stops at a failed step (not `try`), at a dialog (unless the next step is `dialog
   accept` or `dialog dismiss`), or at a new page if a later step uses a ref.
7. A click name not shown yet is tried again for up to 5 s; a covered target for 2 s.
8. Examples:
   `litectl steps 'open URL' 'if text Accept cookies: click Accept all' 'until text "Page 5": click Next' 'read'`
   `litectl steps 'open URL' 'until text "Your result": click css:li.question:not(.answered) .option' 'read'`
