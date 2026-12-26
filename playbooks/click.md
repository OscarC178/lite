# click: which control a name, number or selector hits; other pointer actions
1. `click NAME`: the one shown control named NAME (case, accents, spacing, invisible
   characters ignored; the exact spelling wins). If none, the one control whose name starts
   with NAME's words (`did:` says `not an exact match`), refused if the rest of its name
   holds a risk word (all, account, order, data...). If no control has the name, the one
   shown element whose whole text is those words.
2. Refused, with `candidates:`: two controls with the same name bar symbols (`Next ›`), or
   one in the page and one in a frame. Pick by ref, or `click css:SELECTOR`.
3. A bare number is a ref: `click 3` = [3]. `click name:3` = the control named 3. If a
   control is named like the ref you typed: refused; say `ref:3` or `name:3`. In `steps`
   and `look`, `click "7"` = the control named 7.
4. `button "Close" (shows "Buy now")`: either name matches; refused if one side holds a
   risk word or another control has the word.
5. `click css:SELECTOR`: the first shown, enabled match (also inside frames). No snapshot
   needed. In an `until` loop it answers a list one item a round.
6. Other pointer actions: `--right` (right button), `--double`, `--hold S` (held S s),
   `--at X,Y` (that point of the picture `shot` gives: canvas, map). `hover TARGET` moves
   the pointer there and leaves it (menus, tooltips). `drag FROM TO` (each a ref, name or
   `css:SEL`) presses on FROM, moves to TO, lets go; then read to check the move.
7. `press KEY [REF|css:SEL]`: without a target the key goes to what has the focus.
8. Refused, doing nothing: stale refs (or a control renamed since), hidden, disabled or
   covered targets (`covered_by:` names the cover; `litectl playbook covered`).
