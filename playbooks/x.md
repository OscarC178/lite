# x: posting text, images or video to X (x.com)

Use these exact commands in order. Add `--confirm` to `Post` only when the person asked to publish.

1. **Open the composer (with media enabled):**
   ```
   litectl look --pictures https://x.com/compose/post
   ```
   Confirm you see `button "Post"` and `textbox "Post text"` (not a sign-in wall).
   - If you get redirected to login while using `LITE_SESSION=...`, X is not signed in inside the agents' store (`signin --list`). Ask the person to sign in via the profile button in their Lite window, then restart `lite-agent quit`.

2. **Write the exact post text to a plain UTF-8 file** (no hidden/dot folder) and fill the composer with `--file`:
   ```
   litectl fill "Post text" --file /tmp/post.txt
   ```
   `--file` preserves line breaks, blank lines, and literal words like `--confirm`. On DraftJS/rich editors, Lite dispatches a clean paste after thoroughly clearing any prior text.

3. **Attach an image or video (auto-targets hidden `<input type="file">`, infers MIME type, up to 50 MB):**
   ```
   litectl upload /full/path/to/video.mp4
   ```
   Or target explicitly: `litectl upload 'css:input[data-testid="fileInput"]' /full/path/to/image.png`.
   Wait for X to attach and finish processing:
   ```
   litectl wait "Remove media" --timeout 15
   litectl net | grep upload.x.com
   ```
   Verify `upload.x.com` returned `2xx` (e.g. `201` on `FINALIZE`, not `400`).

4. **Check visually before publishing:**
   ```
   litectl shot /tmp/xpost-ready.png
   ```
   Confirm the text order, links, attached media preview, and enabled `Post` button.

5. **Publish with `--confirm` and capture the live URL:**
   ```
   litectl click 'css:button[data-testid="tweetButton"]' --confirm
   litectl wait "Your post was sent" --timeout 15
   litectl query 'a[href*="/status/"]' --attrs
   ```
   Grab the `/status/...` URL from the `"View"` link to confirm the live post.
   - To fix a typo within X's edit window, open the post URL, click `More` → `Edit post`, replace text with `fill "Post text" --file /tmp/fixed.txt`, and save with `--confirm`.
