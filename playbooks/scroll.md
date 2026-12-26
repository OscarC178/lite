# scroll: a list that loads more as you scroll
1. `litectl look URL --for "AB-1234" --scroll` scrolls until the words are found or the
   page stops growing (`loads:` says how often it grew).
2. `find "TEXT" --scroll` the same for one search; `matches: 0` after it means not there.
3. A "Load more" button: `litectl steps 'until text "AB-1234": click "Load more"' 'find AB-1234'`
