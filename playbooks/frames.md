# frames: controls inside a frame or a shadow root
1. Frame text sits between `(frame SITE/PATH)` and `(frame end)`; its controls have 6-digit
   refs in `snapshot`. `click NAME` and `click REF` work there as on the page.
2. A name that is on the page and in a frame is refused: use the ref.
3. Frames from another site that could not be read are listed (`unsearched:`); open the
   frame's own address with `look` if you need its text.
