# tabs: content behind in-page tabs, accordions and "show more"
1. `litectl find "WORDS"` searches hidden text too: if the fact is on the page at all, this
   finds it without opening anything.
2. `matches: 0`: the part is not loaded yet, and it may be two levels down (a tab, then a
   closed section in it). After opening a tab, `snapshot`: closed sections show as
   buttons or `summary` lines; open the one whose name fits before you wait for the fact. Open it: `litectl look URL 'click Delivery' 'click "Returns"'`
   (a tab, then the section inside it), then read.
3. `outline` lists headings; `snapshot` shows a closed menu's `items:`.
4. Tab content that loads on click: `click Delivery --wait "WORD"` or `wait` before reading.
5. A menu that opens only when the pointer is over it (its items show as hidden text):
   `litectl steps 'hover css:#menu-id' 'click "Item name"'` (`query 'nav *' --attrs` finds the id).
6. A link that opens another tab replies `opened: tab N`: `litectl steps 'tab N' 'read'`,
   then `tab` back to the first to go on.
