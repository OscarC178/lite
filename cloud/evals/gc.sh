#!/usr/bin/env bash
# gc.sh SET TOOL NAME PORT [GUIDE]: one isolated run for the guide comparison (GUIDES.md).
# SET: fixed (the eight local tasks of prompt.md) or h2h (the twelve public-site tasks).
# Prints the prompt file the runner is given. End it with: ev.sh end NAME
ev="$(cd "$(dirname "$0")" && pwd)"; repo="$(cd "$ev/../.." && pwd)"
set=$1; tool=$2; name=$3; port=$4; guide=${5:-$repo/AGENTS.md}
"$ev/ev.sh" start "$tool" "$name" "$port" "$guide" >/dev/null || exit 1
dir="$ev/runs/$name"
if [ "$set" = h2h ]; then
  case "$tool" in lite) w=litectl; g="$guide" ;; agent-browser) w=agent-browser; g="$repo/cloud/race/guide-agent-browser.md" ;; esac
  W="$dir/bin/$w" G="$g" python3 - "$ev/h2h/prompt-$tool.md" > "$dir/prompt.md" <<'PY'
import os, re, sys
s = open(sys.argv[1]).read()
s = re.sub(r"`[^`\n]*/cloud/race/bin/[a-z-]+`", "`" + os.environ["W"] + "`", s)
s = re.sub(r"Guide: `[^`\n]*`", "Guide: `" + os.environ["G"] + "`", s)
print(s)
PY
fi
echo "$dir/prompt.md"
