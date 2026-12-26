# late: text or controls that come after the page has loaded
1. `litectl wait "TEXT" --timeout 10` replies as soon as the words show. Start with a short
   timeout (5 s): a wait that runs out lists `new_controls:`, and the text is often
   behind one of them ("Reveal", "Show more", "Load"): click it with `--wait "TEXT"`.
2. After an action: `click NAME --wait "TEXT"` in one command.
3. `look` gave less than you expect: `wait` for a word of the missing part, then `read`.
4. A page that keeps redrawing its controls makes refs stale: act by name
   (`click "Get key"`, `fill "Licence" on`) or `click css:#id`, not by ref.
5. A page that fills itself in after loading (an empty list, "Loading…" on the first `look`):
   `litectl steps 'open URL' 'wait "A WORD YOU EXPECT"' 'read'`, or `look` once more.
6. A chat or assistant: after sending, `wait` for a word of the answer you expect, not a
   word of your own message; it may ask you something first.
