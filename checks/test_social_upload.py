#!/usr/bin/env python3
"""Checks for video/hidden uploads, verbatim --file/--literal fill, DraftJS paste/clear,
and the built-in `x` posting playbook.

Runs locally against a stand-in HTTP server (no internet needed).
Uses LITECTL env var (default target/release/litectl next to repo root).
"""
import http.server, json, os, shutil, subprocess as sp, sys, tempfile, threading, time

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LITECTL = os.environ.get("LITECTL", os.path.join(REPO_ROOT, "target/release/litectl"))
UNIT = "lite-social-test"

PAGE = """<!doctype html><meta charset="utf-8"><title>Compose</title>
<body>
<div id="composer" class="public-DraftEditor-content" role="textbox" aria-label="Post text" contenteditable="true"
     style="min-height:80px;border:1px solid #999;padding:8px"></div>
<button id="post-btn" disabled>Post</button>
<div id="strict-draft" class="public-DraftEditor-content" role="textbox" aria-label="Strict Draft" contenteditable="true"
     style="min-height:80px;border:1px solid #999;padding:8px"><div data-contents="true"><div data-block="true"><span data-offset-key="0"><br data-text="true"></span></div></div></div>
<button id="strict-post-btn" disabled>Strict Post</button>
<pre id="strict-out">EMPTY</pre>
<div id="fallback-draft" class="public-DraftEditor-content" role="textbox" aria-label="Fallback Draft" contenteditable="true"
     style="min-height:60px;border:1px solid #999;padding:8px"><div data-contents="true"><div data-block="true"><span data-offset-key="0"><br data-text="true"></span></div></div></div>
<button id="rm-media" aria-label="Remove media" style="display:none">&times;</button>
<input id="plain" type="text" aria-label="Plain" />
<input id="file-in" type="file" data-testid="fileInput" accept="image/jpeg,image/png,image/webp,image/gif,video/mp4,video/quicktime" style="display:none" />
<pre id="upload-out">NONE</pre>
<pre id="composer-out">EMPTY</pre>
<script>
const ed = document.getElementById('composer');
const btn = document.getElementById('post-btn');
const out = document.getElementById('composer-out');
const up = document.getElementById('upload-out');
let draftLines = [];
function render() {
  ed.innerHTML = '';
  for (const line of draftLines) {
    const d = document.createElement('div');
    d.setAttribute('data-block', 'true');
    d.textContent = line === '' ? '\\u200b' : line;
    ed.appendChild(d);
  }
  const joined = draftLines.join('\\n');
  out.textContent = joined === '' ? 'EMPTY' : joined;
  btn.disabled = joined.trim() === '';
}
ed.addEventListener('paste', (e) => {
  const txt = (e.clipboardData && e.clipboardData.getData('text/plain')) || '';
  if (!txt) return;
  e.preventDefault();
  draftLines = txt.replace(/\\r\\n/g, '\\n').split('\\n');
  render();
});
ed.addEventListener('input', () => {
  // Simulate DraftJS mangling multi-line raw insertText when no paste event occurred.
  const raw = ed.innerText.replace(/\\u200b/g, '').replace(/\\n$/, '');
  if (raw === '') {
    draftLines = [];
    out.textContent = 'EMPTY';
    btn.disabled = true;
  } else {
    draftLines = raw.split('\\n');
    out.textContent = draftLines.join('\\n');
    btn.disabled = draftLines.join('').trim() === '';
  }
});
const rmMedia = document.getElementById('rm-media');
document.getElementById('file-in').addEventListener('change', (e) => {
  const f = e.target.files && e.target.files[0];
  up.textContent = f ? JSON.stringify({name: f.name, type: f.type, size: f.size}) : 'NONE';
  rmMedia.style.display = f ? '' : 'none';
});
rmMedia.addEventListener('click', () => {
  rmMedia.style.display = 'none';
  up.textContent = 'NONE';
});

// Strict DraftJS mock: refuses to render if [data-contents="true"] is wiped out.
const strictEl = document.getElementById('strict-draft');
const strictBtn = document.getElementById('strict-post-btn');
const strictOut = document.getElementById('strict-out');
let strictLines = [];
function renderStrict() {
  let root = strictEl.querySelector('[data-contents="true"]');
  if (!root) {
    strictOut.textContent = 'DESYNC';
    strictBtn.disabled = true;
    return;
  }
  root.innerHTML = '';
  for (const line of (strictLines.length ? strictLines : [''])) {
    const d = document.createElement('div');
    d.setAttribute('data-block', 'true');
    const sp = document.createElement('span');
    sp.setAttribute('data-offset-key', '0');
    if (line === '') {
      const br = document.createElement('br');
      br.setAttribute('data-text', 'true');
      sp.appendChild(br);
    } else {
      const inner = document.createElement('span');
      inner.setAttribute('data-text', 'true');
      inner.textContent = line;
      sp.appendChild(inner);
    }
    d.appendChild(sp);
    root.appendChild(d);
  }
  const joined = strictLines.join('\\n');
  strictOut.textContent = joined === '' ? 'EMPTY' : joined;
  strictBtn.disabled = joined.trim() === '';
}
strictEl.addEventListener('paste', (e) => {
  const txt = (e.clipboardData && e.clipboardData.getData('text/plain')) || '';
  if (!txt) return;
  e.preventDefault();
  if (!strictEl.querySelector('[data-contents="true"]')) {
    strictOut.textContent = 'DESYNC';
    strictBtn.disabled = true;
    return;
  }
  // Capture whether the existing text is selected BEFORE the async commit: if the caret is
  // collapsed with existing text present, append instead of replacing so tests catch missing selection.
  const sel = getSelection();
  const hasSelection = !!(sel && !sel.isCollapsed && sel.toString().length > 0);
  const existing = strictLines.join('\\n');
  // Simulate React/DraftJS committing the pasted text asynchronously on the next tick.
  setTimeout(() => {
    const pasted = txt.replace(/\\r\\n/g, '\\n');
    const next = (!existing || hasSelection) ? pasted : (existing + pasted);
    strictLines = next.split('\\n');
    renderStrict();
  }, 25);
});
strictEl.addEventListener('beforeinput', (e) => {
  if (e.inputType === 'deleteContentBackward' && !e.data) {
    const sel = getSelection();
    if (sel && sel.toString().trim() !== '') {
      e.preventDefault();
      strictLines = [];
      renderStrict();
    }
  }
});
strictEl.addEventListener('input', () => {
  if (!strictEl.querySelector('[data-contents="true"]')) {
    strictOut.textContent = 'DESYNC';
    strictBtn.disabled = true;
  }
});

// Unhandled DraftJS mock: does not call preventDefault(), so agent falls back to insertText.
const fbEl = document.getElementById('fallback-draft');
// Noop-accepted DraftJS mock: calls preventDefault() without mutating DOM (must error, never double-insert).
const noopEl = document.createElement('div');
noopEl.id = 'noop-draft';
noopEl.className = 'public-DraftEditor-content';
noopEl.setAttribute('role', 'textbox');
noopEl.setAttribute('aria-label', 'Noop Draft');
noopEl.setAttribute('contenteditable', 'true');
noopEl.innerHTML = '<div data-contents="true"><div data-block="true"><span data-offset-key="0"><br data-text="true"></span></div></div>';
noopEl.addEventListener('paste', (e) => { e.preventDefault(); });
document.body.appendChild(noopEl);
</script>
</body>"""

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        b = PAGE.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

passed = 0
failed = 0

def check(name, ok, detail=""):
    global passed, failed
    if ok:
        passed += 1
        print(f"PASS {name}")
    else:
        failed += 1
        print(f"FAIL {name}: {str(detail)[:300]}")

def stop_unit():
    sp.run(["systemctl", "--user", "stop", f"{UNIT}.service"], stderr=sp.DEVNULL)
    for _ in range(20):
        out = sp.run(["systemctl", "--user", "list-units", f"{UNIT}*", "--no-legend", "--state=running,activating"], capture_output=True, text=True).stdout.strip()
        if not out:
            return
        time.sleep(0.2)

def main():
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    port = srv.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{port}/compose"

    tmp = tempfile.mkdtemp(prefix="lite-social-")
    rt, prof, dl = os.path.join(tmp, "rt"), os.path.join(tmp, "prof"), os.path.join(tmp, "dl")
    for d in (rt, prof, dl):
        os.makedirs(d, exist_ok=True)
    # Test media files (non-hidden path under tmp).
    mp4 = os.path.join(tmp, "clip.mp4")
    webp = os.path.join(tmp, "pic.webp")
    mov = os.path.join(tmp, "clip.mov")
    post_file = os.path.join(tmp, "post.txt")
    open(mp4, "wb").write(b"\x00\x00\x00\x18ftypmp42" + b"A" * 2048)
    open(webp, "wb").write(b"RIFF\x24\x00\x00\x00WEBP" + b"B" * 256)
    open(mov, "wb").write(b"\x00\x00\x00\x14ftypqt  " + b"C" * 512)
    post_text = "Opening line.\n\n> Built-in --confirm gate\n> Second bullet\n\ngithub.com/example/lite"
    open(post_file, "w", encoding="utf-8").write(post_text)

    env = dict(os.environ)
    env.update(LITE_UNIT=UNIT, LITE_RUNTIME_DIR=rt, LITE_PROFILE=prof, LITE_DOWNLOAD_DIR=dl, LITE_HOME="off", LITE_SESSION="socialtest")
    def ctl(*a):
        return sp.run([LITECTL, *a], env=env, capture_output=True, text=True, timeout=30)

    try:
        stop_unit()
        # 1. Playbook `x` exists with required steps
        pb = ctl("playbook", "x")
        pb_out = pb.stdout + pb.stderr
        check("playbook_x", pb.returncode == 0 and all(k in pb_out for k in ("x.com/compose/post", "--file", "upload", "--confirm")), pb_out)

        r = ctl("open", url)
        check("open_compose", r.returncode == 0, r.stdout + r.stderr)
        ctl("wait", "Post", "--timeout", "10")

        # 2. Auto-target hidden input upload (single-arg PATH) + MP4 MIME type
        u1 = ctl("upload", mp4)
        q1 = ctl("query", "#upload-out").stdout
        check("upload_auto_mp4", u1.returncode == 0 and '"type":"video/mp4"' in q1 and f'"size":{os.path.getsize(mp4)}' in q1, u1.stdout + u1.stderr + " | " + q1)

        # 3. CSS hidden input upload + MP4 MIME type
        u2 = ctl("upload", 'css:input[data-testid="fileInput"]', mp4)
        q2 = ctl("query", "#upload-out").stdout
        check("upload_css_hidden_mp4", u2.returncode == 0 and '"type":"video/mp4"' in q2, u2.stdout + u2.stderr + " | " + q2)

        # 4. WebP and MOV MIME detection
        u3 = ctl("upload", webp)
        q3 = ctl("query", "#upload-out").stdout
        u4 = ctl("upload", mov)
        q4 = ctl("query", "#upload-out").stdout
        check("upload_webp_mov", u3.returncode == 0 and '"type":"image/webp"' in q3 and u4.returncode == 0 and '"type":"video/quicktime"' in q4, q3 + " | " + q4)

        # 5. Verbatim multi-line --file fill into DraftJS-like contenteditable
        f1 = ctl("fill", "Post text", "--file", post_file)
        c1 = ctl("query", "#composer-out").stdout
        b1 = ctl("query", "#post-btn", "--attrs").stdout
        check("fill_file_multiline_draftjs", f1.returncode == 0 and "Opening line." in c1 and "--confirm" in c1 and "github.com/example/lite" in c1 and "disabled" not in b1, f1.stdout + f1.stderr + " | " + c1 + " | " + b1)

        # 6. Clear and refill with --literal (no leftover text, --confirm preserved)
        ctl("fill", "Post text", "")
        f2 = ctl("fill", "Post text", "--literal", "Second draft --confirm")
        c2 = ctl("query", "#composer-out").stdout
        check("fill_clear_and_refill_no_dup", f2.returncode == 0 and "Opening line." not in c2 and "Second draft --confirm" in c2, f2.stdout + f2.stderr + " | " + c2)

        # 7. Default fill WITHOUT --literal still strips --confirm
        f3 = ctl("fill", "Plain", "Hello --confirm world")
        v3 = ctl("query", "#plain", "--attrs").stdout
        check("fill_default_still_strips_confirm", f3.returncode == 0 and "--confirm" not in v3 and "Hello world" in v3, f3.stdout + f3.stderr + " | " + v3)

        # 8. Strict DraftJS (async paste commit): keeps [data-contents="true"], NO duplication, renders text, enables button
        fs1 = ctl("fill", "Strict Draft", "--file", post_file)
        cs1 = ctl("query", "#strict-out").stdout
        bs1 = ctl("query", "#strict-post-btn", "--attrs").stdout
        dc1 = ctl("query", '#strict-draft [data-contents="true"]').stdout
        ok1 = ctl("query", '#strict-draft [data-offset-key]').stdout
        check(
            "strict_draftjs_file_fill",
            fs1.returncode == 0
            and "DESYNC" not in cs1
            and cs1.count("Opening line.") == 1
            and "--confirm" in cs1
            and "disabled" not in bs1
            and "count: 1" in dc1
            and "count: 0" not in ok1,
            f"{fs1.stdout}{fs1.stderr} | {cs1} | {bs1} | {dc1} | {ok1}",
        )

        # 9. Strict DraftJS: replacing existing text asynchronously keeps [data-contents="true"], clears old text, NO duplication
        fs2 = ctl("fill", "Strict Draft", "--literal", "Draft v2 --confirm")
        cs2 = ctl("query", "#strict-out").stdout
        dc2 = ctl("query", '#strict-draft [data-contents="true"]').stdout
        dt2_node = ctl("query", '#strict-draft [data-text="true"]').stdout
        check(
            "strict_draftjs_replace_literal",
            fs2.returncode == 0
            and "DESYNC" not in cs2
            and "Opening line." not in cs2
            and cs2.count("Draft v2 --confirm") == 1
            and "count: 1" in dc2
            and "count: 1" in dt2_node,
            f"{fs2.stdout}{fs2.stderr} | {cs2} | {dc2} | {dt2_node}",
        )

        # 10. Unhandled paste triggers insertText fallback; accepted-but-empty paste returns error (never double-inserts)
        ff1 = ctl("fill", "Fallback Draft", "--literal", "Fallback line 1\nFallback line 2")
        fq1 = ctl("query", "#fallback-draft").stdout
        fn1 = ctl("fill", "Noop Draft", "--literal", "Should not double insert")
        fnq = ctl("query", "#noop-draft").stdout
        check(
            "draftjs_paste_unhandled_fallback_and_accepted_noop_error",
            ff1.returncode == 0
            and "Fallback line 1" in fq1
            and "Fallback line 2" in fq1
            and fn1.returncode != 0
            and "Should not double insert" not in fnq,
            f"ff1={ff1.returncode} {fq1} | fn1={fn1.returncode} {fn1.stdout}{fn1.stderr} {fnq}",
        )

        # 11. Accessible-label wait & --gone (aria-label="Remove media" on icon button)
        # Ensure Remove media starts hidden (prior upload tests left it visible).
        ctl("click", "Remove media")
        ctl("wait", "Remove media", "--gone", "--timeout", "3")
        ctl("upload", mp4)
        t0 = time.monotonic()
        w1 = ctl("wait", "Remove media", "--timeout", "3")
        dt1 = time.monotonic() - t0
        ctl("click", "Remove media")
        t1 = time.monotonic()
        w2 = ctl("wait", "Remove media", "--gone", "--timeout", "3")
        dt2 = time.monotonic() - t1
        check("wait_aria_label_and_gone", w1.returncode == 0 and w2.returncode == 0 and dt1 < 1.5 and dt2 < 1.5, f"w1={w1.returncode} ({dt1:.2f}s) {w1.stdout}{w1.stderr} | w2={w2.returncode} ({dt2:.2f}s) {w2.stdout}{w2.stderr}")

    finally:
        ctl("quit")
        time.sleep(0.3)
        stop_unit()
        shutil.rmtree(tmp, ignore_errors=True)
        srv.shutdown()

    print(f"\n{passed} of {passed + failed} passed")
    sys.exit(0 if failed == 0 else 1)

if __name__ == "__main__":
    main()
