# form: a form in several steps
0. What is there to fill? `litectl form URL` alone lists the page's fields and buttons, and presses nothing.
1. One command: `litectl form URL 'Full name=Ada Lee' 'Country=Norway' 'Plan=Team' 'Terms=on' --next Next --submit "Send" --confirm` (`--confirm` only for a button that says it sends, posts, pays or deletes, and only when the person asked for it)
   Each step fills the fields it finds and presses Next; a refused step stops with the
   page's message. Then fix that field and run the command again (it continues from the
   step shown).
2. Values: a slider takes a number (`fill Volume 7.5`); a list that takes several, all at once
   (`fill Days "Saturday, Sunday"`); a date field takes `2026-05-09`; a select takes the option's text; a checkbox
   `on`/`off`; a radio `GROUP=LABEL` (`Plan=Team`).
3. Options that load late (a select showing "Loading…"): `wait "Norway"` first, or
   run the command again.
4. Before the last button, read the review step: it shows what will be sent.
5. After sending: `wait` for the confirmation text; never press the send button twice.
