# game: boards, puzzles and timed targets
1. Read the board once: `litectl snapshot` (controls by name) or `read`. Plan the moves
   before acting; do not look again after every move.
2. Send many moves in one command (up to 20 steps): `litectl steps 'click "B2"' 'click "B3"' 'click "C3"' 'read'`
   Click by name, not ref: the board is redrawn after each move and refs go stale.
3. Hidden information (cards face down): turn over as many as one command allows and
   read once: `litectl steps 'click "Box 1"' 'click "Box 2"' 'click "Box 3"' 'click "Box 4"' 'read'`
   Each step's reply shows what the click revealed (`text_new:`).
4. Targets that appear for a moment: one loop that clicks whatever shows,
   `litectl steps 'click Start' 'until text "Your code": click css:button.mole'`
   (the loop waits up to 3 s for the next target). A turn per target is too slow.
5. A board drawn on a canvas, a map or a picture has no controls. Take a picture and
   press a point of it: `litectl shot /tmp/p.png`, look at it, then
   `litectl click css:canvas --at X,Y` (X,Y: pixels in that picture; do not scroll between).
6. Where things are (which tile is next to the gap): `query '#board button'` lists them in
   page order, row by row.
7. Drag and drop (cards between columns, a piece onto a square): `litectl drag css:#card-3 css:#done`,
   then read: check the page shows the move.
