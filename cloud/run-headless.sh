#!/usr/bin/env bash
# cloud/run-headless.sh - a headless Wayland screen and the settings lite needs in a cloud
# container (Ubuntu 24.04, root, no systemd, no GPU). See cloud/README.md.
#
#   cloud/run-headless.sh                    start lite (through run.sh) and stay in front
#   cloud/run-headless.sh URL...             the same, opening URL
#   cloud/run-headless.sh -- CMD ARGS...     run CMD with the screen and settings ready, e.g.
#       cloud/run-headless.sh -- python3 checks/test_prod8_urls.py /tmp/urls.json
#       cloud/run-headless.sh -- target/release/litectl look https://example.org
#
# Settings (all optional):
#   LITE_HEADLESS_DIRECT=on  start target/release/lite itself, with no run.sh and no cgroup:
#                            tabs sleep but never freeze, no memory cap, no orphan clean-up
#   LITE_RUNTIME_DIR, LITE_PROFILE   default /tmp/lite-cloud/rt and /tmp/lite-cloud/profile
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
[ "$(uname)" != Darwin ] || exec "$here/cloud/mac/run.sh" "$@"

# 1. A private XDG_RUNTIME_DIR (the container has none) and a headless sway in it.
#    wlroots' headless backend with the pixman (software) renderer needs no GPU or seat.
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/tmp/lite-xdg}"
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-lite}"
pidfile="$XDG_RUNTIME_DIR/sway.pid"
# Never on a desktop: if this folder holds a Wayland socket and no sway of ours, it is
# someone's own session. Clearing the sockets below would stop new windows opening there.
if [ ! -e "$pidfile" ] && ls "$XDG_RUNTIME_DIR" | grep -qE '^wayland-[0-9]+$'; then
  echo "run-headless: $XDG_RUNTIME_DIR has a Wayland session that is not ours; refusing. Set XDG_RUNTIME_DIR to an empty folder." >&2
  exit 1
fi
if ! { [ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ] && kill -0 "$(cat "$pidfile" 2>/dev/null)" 2>/dev/null; }; then
  # None yet, or sockets left by a sway that has gone (a container restart): start afresh.
  rm -f "$XDG_RUNTIME_DIR"/wayland-* "$XDG_RUNTIME_DIR"/sway-ipc.*
  WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    setsid sway -c /dev/null >"$XDG_RUNTIME_DIR/sway.log" 2>&1 &
  echo $! > "$pidfile"
  sock=""
  for _ in $(seq 50); do
    # sway takes the first free wayland-N name; ours is a link to it.
    sock=$(ls "$XDG_RUNTIME_DIR" | grep -E '^wayland-[0-9]+$' | head -1 || true)
    [ -n "$sock" ] && break
    sleep 0.1
  done
  [ -n "$sock" ] || { echo "run-headless: sway did not start; see $XDG_RUNTIME_DIR/sway.log" >&2; exit 1; }
  ln -sf "$sock" "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
fi

# 2. No systemd here: cloud/shim/systemd-run and systemctl stand in for the calls run.sh
#    and the tests make. The host's cgroup v2 tree has no memory controller (memory is on
#    cgroup v1), so lite is told to go on without it.
export PATH="$here/cloud/shim:$PATH"
export LITE_CG_NOMEM=on
export XDG_SESSION_TYPE=wayland GDK_BACKEND=wayland
export LITE_RUNTIME_DIR="${LITE_RUNTIME_DIR:-/tmp/lite-cloud/rt}"
export LITE_PROFILE="${LITE_PROFILE:-/tmp/lite-cloud/profile}"

if [ "${1:-}" = "--" ]; then
  shift
  exec "$@"
fi
mkdir -p "$LITE_RUNTIME_DIR"
if [ "${LITE_HEADLESS_DIRECT:-off}" = on ]; then
  # What run.sh would have set, less the unit: GTK's GL renderer (software here).
  export GSK_RENDERER="${GSK_RENDERER:-gl}"
  exec "$here/target/release/lite" "${@:-about:blank}"
fi
exec "$here/run.sh" "${@:-about:blank}"
