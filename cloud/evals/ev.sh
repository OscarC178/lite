#!/usr/bin/env bash
# ev.sh start TOOL NAME PORT [GUIDE] | ev.sh end NAME | ev.sh score NAME...
# One eval run, isolated from every other (own page server, port, profile, browser), so
# several can go at once. TOOL: lite | agent-browser | puppeteer. GUIDE (lite only): the
# guide file the runner is told to read (default AGENTS.md). Run names: letters, digits, - _.
set -u
ev="$(cd "$(dirname "$0")" && pwd)"; repo="$(cd "$ev/../.." && pwd)"; race="$repo/cloud/race"
[ "$(uname)" != Darwin ] || export PATH="$repo/cloud/mac/shim:$PATH"
ok_name() { case "$1" in *[!A-Za-z0-9_-]*|"") echo "bad run name: $1" >&2; exit 2;; esac; }
case "${1:-}" in
  start)
    tool=$2; name=$3; port=$4; guide=${5:-$repo/AGENTS.md}; ok_name "$name"
    case "$port" in *[!0-9]*|"") echo "bad port" >&2; exit 2;; esac
    dir="$ev/runs/$name"; tmp="/tmp/evals/$name"
    [ -e "$dir/run.env" ] && "$0" end "$name" >/dev/null
    rm -rf "$dir" "$tmp"; mkdir -p "$dir/bin" "$tmp"
    cat > "$dir/run.env" <<EOF
TOOL=$tool
RUN_DIR=$dir
RACE_LOG=$dir/commands.tsv
PORT=$port
CHROME=/opt/pw-browsers/chromium
CHROME_PROFILE=$tmp/chrome-profile
AB_SESSION=ev-$name
LITE_PROFILE=$tmp/lite-profile
LITE_RUNTIME_DIR=$tmp/lite-rt
EOF
    # the wrapper the runner calls: this run's settings, each call timed
    case "$tool" in
      lite) w=litectl; body='export LITE_SESSION=ev LITE_PROFILE LITE_RUNTIME_DIR
logrun "'"$repo"'/cloud/run-headless.sh" -- "'"$repo"'/target/release/litectl" "$@"' ;;
      agent-browser) w=agent-browser; body='export AGENT_BROWSER_EXECUTABLE_PATH="$CHROME" AGENT_BROWSER_PROFILE="$CHROME_PROFILE" AGENT_BROWSER_SESSION="$AB_SESSION" AGENT_BROWSER_ARGS="--window-size=1280,800"
real="$(npm root -g)/agent-browser/bin/agent-browser.js"; [ -e "$real" ] || real="$(dirname "$(command -v node)")/agent-browser"
first() { "$real" "$@"; rc=$?
  if [ ! -e "$RUN_DIR/viewport-set" ] && "$real" session list 2>/dev/null | grep -q "$AB_SESSION"; then "$real" set viewport 1280 800 >/dev/null 2>&1 && touch "$RUN_DIR/viewport-set"; fi
  return $rc; }
logrun first "$@"' ;;
      puppeteer) w=pp; body='export CHROME CHROME_PROFILE PP_SOCK="$RUN_DIR/pp.sock" PP_LOG="$RUN_DIR/pp-server.log"
logrun node "'"$race"'/pp.js" "$@"' ;;
      *) echo "unknown tool $tool" >&2; exit 2 ;;
    esac
    printf '#!/usr/bin/env bash\n. "%s/run.env"; . "%s/logrun.sh"\nRACE_ARGS=("$@")\n%s\n' "$dir" "$race" "$body" > "$dir/bin/$w"; chmod +x "$dir/bin/$w"
    [ "$tool" = lite ] && "$repo/cloud/run-headless.sh" -- sh -c 'swaymsg -s "$(ls $XDG_RUNTIME_DIR/sway-ipc.*.sock | head -1)" output HEADLESS-1 resolution 1280x800 >/dev/null 2>&1'
    setsid python3 "$ev/tasks${SET:-}.py" "$port" "$dir/server.jsonl" >/dev/null 2>&1 & echo $! > "$dir/server.pid"
    # the runner's instructions: the common text, with this run's tool, wrapper and port
    case "$tool" in
      lite) t="**lite**, driven by \`litectl\`. Always call it by this full path: \`$dir/bin/litectl\` (it starts the browser itself; the window is 1280x800; the session and profile are already set: do not set them). Guide: \`$guide\`." ;;
      agent-browser) t="**agent-browser** (Vercel's CLI, on Chromium). Always call it by this full path: \`$dir/bin/agent-browser\` (it starts the browser itself; the window is 1280x800; the session, profile and browser binary are already set: do not pass \`--session\`, \`--profile\` or \`--executable-path\`). Guide: \`$race/guide-agent-browser.md\`." ;;
      puppeteer) t="**Puppeteer** (on Chromium, headless \"new\" mode), through the small helper \`pp\`. Always call it by this full path: \`$dir/bin/pp\` (it starts the browser itself; the window is 1280x800; the profile and browser binary are already set). Guide: \`$race/guide-puppeteer.md\`." ;;
    esac
    T="$t" P="$port" python3 - "$ev/prompt${SET:-}.md" > "$dir/prompt.md" <<'PY'
import os, sys
print(open(sys.argv[1]).read().replace("{TOOL}", os.environ["T"]).replace("{PORT}", os.environ["P"]))
PY
    echo "started $tool eval $name on port $port: $dir/prompt.md" ;;
  end)
    name=$2; ok_name "$name"; dir="$ev/runs/$name"; [ -e "$dir/run.env" ] || exit 0
    . "$dir/run.env"
    case "$TOOL" in
      lite) LITE_SESSION=ev LITE_PROFILE=$LITE_PROFILE LITE_RUNTIME_DIR=$LITE_RUNTIME_DIR timeout 20 "$repo/cloud/run-headless.sh" -- "$repo/target/release/litectl" quit >/dev/null 2>&1 ;;
      agent-browser) AGENT_BROWSER_SESSION=$AB_SESSION timeout 20 agent-browser close >/dev/null 2>&1 ;;
      puppeteer) PP_SOCK="$dir/pp.sock" timeout 20 node "$race/pp.js" close >/dev/null 2>&1 ;;
    esac
    [ -e "$dir/server.pid" ] && kill "$(cat "$dir/server.pid")" 2>/dev/null
    rm -f "$dir/server.pid" "$dir/pp.sock" "$dir/viewport-set"; echo "ended $name" ;;
  score) shift; python3 "$ev/score.py" "$@" ;;
  *) sed -n 2,5p "$0" ;;
esac
