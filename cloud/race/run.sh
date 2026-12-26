#!/usr/bin/env bash
# run.sh start TOOL NAME | run.sh end : set up one race run (fresh profile, log, memory
# sampler) and close it (browser shut, sampler stopped). TOOL: lite | agent-browser | puppeteer
set -u
race="$(cd "$(dirname "$0")" && pwd)"; repo="$(cd "$race/../.." && pwd)"
close_all() {
  [ -e "$race/current.env" ] || return 0
  . "$race/current.env"
  case "$TOOL" in
    lite) LITE_SESSION=race LITE_PROFILE=$LITE_PROFILE LITE_RUNTIME_DIR=$LITE_RUNTIME_DIR timeout 20 "$repo/cloud/run-headless.sh" -- "$repo/target/release/litectl" quit >/dev/null 2>&1; sleep 1; pkill -f 'target/release/lite$' ; pkill -f '^/usr/lib[^ ]*WebKit' ;;
    agent-browser) AGENT_BROWSER_SESSION=$AB_SESSION timeout 20 agent-browser close --all >/dev/null 2>&1 ;;
    puppeteer) PP_SOCK="$RACE_DIR/pp.sock" timeout 20 node "$race/pp.js" close >/dev/null 2>&1 ;;
  esac
  [ -e /tmp/race/pages.pid ] && kill "$(cat /tmp/race/pages.pid)" 2>/dev/null; sleep 1; pkill -f '^/opt/pw-browsers[^ ]*chrome'; [ -e "$RACE_DIR/sampler.pid" ] && kill "$(cat "$RACE_DIR/sampler.pid")" 2>/dev/null
  true
}
case "${1:-}" in
  start)
    tool=$2; name=$3; dir="$race/runs/$name"; tmp="/tmp/race/$name"
    close_all; rm -rf "$dir" "$tmp"; mkdir -p "$dir" "$tmp"
    cat > "$race/current.env" <<E
TOOL=$tool
RACE_DIR=$dir
RACE_LOG=$dir/commands.tsv
CHROME=/opt/pw-browsers/chromium
CHROME_PROFILE=$tmp/chrome-profile
AB_SESSION=race-$(echo "$name" | tr -c 'a-zA-Z0-9\n' '-')
LITE_PROFILE=$tmp/lite-profile
LITE_RUNTIME_DIR=$tmp/lite-rt
E
    # the headless screen is 1280x800 for lite (sway stays up between runs; it is not the browser)
    "$repo/cloud/run-headless.sh" -- sh -c 'swaymsg -s "$(ls $XDG_RUNTIME_DIR/sway-ipc.*.sock | head -1)" output HEADLESS-1 resolution 1280x800 >/dev/null 2>&1'
    # Other lite windows on the shared headless desktop are tiled beside this one and make
    # its pages narrower (a stray one halved every page for three hours on 26 December).
    n=$("$repo/cloud/run-headless.sh" -- sh -c 'swaymsg -s "$(ls $XDG_RUNTIME_DIR/sway-ipc.*.sock | head -1)" -t get_tree' 2>/dev/null | grep -c '"app_id": "lite"\|"name": "lite"' || true)
    [ "${n:-0}" -gt 0 ] && echo "WARNING: $n lite window(s) already on the headless desktop; this run's pages will be narrower than 1280. pgrep -af release/lite"
    setsid python3 "$race/pages.py" 8765 "$dir/server.jsonl" >/dev/null 2>&1 & echo $! > /tmp/race/pages.pid
    kind=chrome; [ "$tool" = lite ] && kind=lite
    setsid python3 "$race/sampler.py" $kind "$dir/mem.tsv" >/dev/null 2>&1 & echo $! > "$dir/sampler.pid"
    echo "started $tool run $name" ;;
  end) close_all; echo ended ;;
esac
