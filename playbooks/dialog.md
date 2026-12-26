# dialog: the page asks "Are you sure?" in a browser dialog
A click that opens a dialog replies `dialog:` and every page command is refused until it
is answered (dismissed by itself after 30 s).
1. Known in advance: `litectl steps 'click "Place order"' 'dialog accept' 'wait "confirmed"'`
2. Otherwise: `litectl dialog` shows its text; `dialog accept` or `dialog dismiss`.
3. Accept only what the task asks for. "Delete", "Leave page", "Pay": dismiss unless told.
