# list: do the same thing to every item (questions, rows, cards)
1. Find the items and how a finished one is marked: `litectl query 'fieldset' --attrs`
   (or `li`, `[class*=question]`), click one answer, `query` again and compare the classes.
   A page's own mark (`class="... answerSelected"`, `aria-checked=true`, `.done`) is what to
   test; `input:checked` is true only if the page really checks its radios.
2. One command for the whole list:
   `litectl steps 'until not exists ITEM:not(:has(DONE)): click css:ITEM:not(:has(DONE)) OPTION' 'read'`
   The loop ends when no item is left ("all done"), after 20 rounds or 60 s; run it again
   for a longer list.
3. If the reply says `no visible change` and nothing was marked, the option you clicked is
   not the page's control: try the element inside it or around it.
4. Questions that come one at a time work the same: each round the new one is the first
   unfinished item.
5. A step between the last item and the result ("Guess", "Skip", "See results"): `snapshot`
   shows its button.
