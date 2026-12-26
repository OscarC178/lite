# covered: a click was refused, `covered_by:` names what is on top
Something lies over the control (a newsletter box, a chat bubble, a sticky bar).
1. Read `covered_by:`. Close that layer with its own button: `click "No thanks"`, `click Close`,
   `click "×"`, or `press Escape`. Never fill the layer in (no email) to get past it.
2. Then repeat the click. One command: `litectl steps 'try click "No thanks"' 'click Continue'`
3. Two controls with the same name (an advert's "Continue" and the page's): `snapshot`
   lists both with refs; click the one in the page's own form by ref, or `click css:#form-id button`.
4. A radio or checkbox under its own styled label: click the label's text, not the box.
