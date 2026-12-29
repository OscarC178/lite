#!/usr/bin/env bash
# Fast syntax, lint, and public-repo hygiene checks for lite.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

echo "=== 1. Shell syntax (bash -n) ==="
SHELL_FILES=(
  run.sh
  cloud/run-headless.sh
  cloud/setup.sh
  cloud/shim/systemctl
  cloud/shim/systemd-run
)
for f in "${SHELL_FILES[@]}"; do
  bash -n "$f"
  echo "PASS bash -n $f"
done

echo "=== 2. JavaScript syntax (node --check) ==="
JS_FILES=(
  src/agent.js
  src/listed.js
  src/onepass_inline.js
  src/stills.js
  src/track.js
  src/plugins/antislop/content.js
  src/plugins/antislop/signals.js
  src/plugins/antislop/sites.js
)
for f in "${JS_FILES[@]}"; do
  node --check "$f"
  echo "PASS node --check $f"
done

# Extract inline <script> blocks from src/home.html and verify JS syntax.
TMP_JS="$(mktemp --suffix=.js)"
trap 'rm -f "$TMP_JS"' EXIT
python3 -c 'import re,sys; h=open("src/home.html",encoding="utf-8").read(); b=re.findall(r"<script[^>]*>(.*?)</script>",h,flags=re.S|re.I); assert b,"No script block"; open(sys.argv[1],"w",encoding="utf-8").write("\n;\n".join(b))' "$TMP_JS"
node --check "$TMP_JS"
echo "PASS node --check src/home.html <script>"

echo "=== 3. Python syntax (py_compile) ==="
PY_FILES=(
  checks/test_security_audit.py
  checks/test_onepass.py
  checks/test_ui_upgrades.py
  checks/test_incognito_and_shields.py
  checks/test_plugins.py
  checks/test_local_files.py
  checks/test_social_upload.py
  checks/test_popup.py
)
for f in "${PY_FILES[@]}"; do
  python3 -m py_compile "$f"
  echo "PASS py_compile $f"
done

echo "=== 4. Rust clippy (correctness + suspicious) ==="
cargo clippy --release -j1 -- -A clippy::all -D clippy::correctness -D clippy::suspicious
echo "PASS cargo clippy"

echo "=== 5. Public-repo hygiene check ==="
# Every /home/<name> is checked on its own (one allowed path on a line does not excuse
# another). Allowed: the placeholder names user, username and x, and /home/ inside the
# path of a web address, and a literal "/home/..." in help text. file:///home/<name> is a real home path and is reported.
HOME_HITS="$(git grep -noE "(https?://[^[:space:]\"'<>)]*)?/home/[a-zA-Z0-9._-]+" -- ':!checks/lint.sh' || true)"
BAD_HOME="$(printf '%s\n' "$HOME_HITS" | grep -vE '^[^:]+:[0-9]+:https?://' | grep -vE '/home/((user|username|x)\.*|\.+)$' | grep -v '^$' || true)"
BAD_COAUTH="$(git grep -niE 'co-authored-by:' -- ':!checks/lint.sh' || true)"
if [[ -n "$BAD_HOME" || -n "$BAD_COAUTH" ]]; then
  echo "FAIL hygiene check:"
  [[ -n "$BAD_HOME" ]] && echo "$BAD_HOME"
  [[ -n "$BAD_COAUTH" ]] && echo "$BAD_COAUTH"
  exit 1
fi
echo "PASS hygiene check (no hardcoded /home/<user> or Co-Authored-By trailers)"

echo "ALL LINT CHECKS PASSED"
