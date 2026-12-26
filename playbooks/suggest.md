# suggest: a field that offers choices as you type
Typing the whole text is not enough: the page records the choice only when a suggestion
is clicked.
1. `litectl steps 'fill "City" Lis' 'wait "Lisbon"' 'click "Lisbon, Portugal"' 'read'`
   Type a few letters, wait for the list, click the exact suggestion.
2. No suggestion shows: type one more letter, or `press ArrowDown` then `press Enter` in
   the field.
3. Check that the page shows the choice (a "Chosen: …" line, a tag) before going on.
