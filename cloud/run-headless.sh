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
#   LITE_RUNTIME_DIR, LITE_PROFILE   default under a private 0700 per-user dir
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
[ "$(uname)" != Darwin ] || exec "$here/cloud/mac/run.sh" "$@"

# Create or verify a private 0700 directory owned by the current user, never following symlinks (CWE-59).
ensure_private_dir() {
  local d="$1"
  # "link/" names the folder a symlink points at, so -L would say "not a link". Drop
  # trailing separators (keeping a bare "/") before any check.
  while [ "${#d}" -gt 1 ] && [ "${d%/}" != "$d" ]; do d="${d%/}"; done
  if [ -L "$d" ]; then
    echo "run-headless: refusing symlinked directory: $d" >&2
    exit 1
  fi
  mkdir -m 700 -p "$d"
  if [ ! -d "$d" ] || [ -L "$d" ] || [ ! -O "$d" ]; then
    echo "run-headless: unsafe directory (not owned by current user or symlink): $d" >&2
    exit 1
  fi
  chmod 700 "$d"
}

uid="$(id -u)"
tmp_base="${TMPDIR:-/tmp}"

# 1. A private XDG_RUNTIME_DIR (the container has none) and a headless sway in it.
#    wlroots' headless backend with the pixman (software) renderer needs no GPU or seat.
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-$tmp_base/lite-xdg-$uid}"
ensure_private_dir "$XDG_RUNTIME_DIR"
export WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-lite}"
pidfile="$XDG_RUNTIME_DIR/sway.pid"
swaylog="$XDG_RUNTIME_DIR/sway.log"
if [ -L "$pidfile" ] || [ -L "$swaylog" ]; then
  echo "run-headless: refusing symlinked sway state file in $XDG_RUNTIME_DIR" >&2
  exit 1
fi
# Never on a desktop: if this folder holds a Wayland socket and no sway of ours, it is
# someone's own session. Clearing the sockets below would stop new windows opening there.
if [ ! -e "$pidfile" ] && ls "$XDG_RUNTIME_DIR" | grep -qE '^wayland-[0-9]+$'; then
  echo "run-headless: $XDG_RUNTIME_DIR has a Wayland session that is not ours; refusing. Set XDG_RUNTIME_DIR to an empty folder." >&2
  exit 1
fi
old_pid=""
if [ -f "$pidfile" ] && [ -O "$pidfile" ]; then
  raw_pid="$(cat "$pidfile" 2>/dev/null || true)"
  if [[ "$raw_pid" =~ ^[0-9]+$ ]]; then
    old_pid="$raw_pid"
  fi
fi
if ! { [ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ] && [ -n "$old_pid" ] && kill -0 "$old_pid" 2>/dev/null; }; then
  # None yet, or sockets left by a sway that has gone (a container restart): start afresh.
  rm -f "$XDG_RUNTIME_DIR"/wayland-* "$XDG_RUNTIME_DIR"/sway-ipc.* "$swaylog"
  touch "$swaylog"; chmod 600 "$swaylog"
  WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    setsid sway -c /dev/null >"$swaylog" 2>&1 &
  new_pid=$!
  tmp_pid="$(mktemp "$XDG_RUNTIME_DIR/.sway.pid.XXXXXX")"
  chmod 600 "$tmp_pid"
  printf '%s\n' "$new_pid" > "$tmp_pid"
  mv -f "$tmp_pid" "$pidfile"
  sock=""
  for _ in $(seq 50); do
    # sway takes the first free wayland-N name; ours is a link to it.
    sock=$(ls "$XDG_RUNTIME_DIR" | grep -E '^wayland-[0-9]+$' | head -1 || true)
    [ -n "$sock" ] && break
    sleep 0.1
  done
  [ -n "$sock" ] || { echo "run-headless: sway did not start; see $swaylog" >&2; exit 1; }
  ln -sf "$sock" "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
fi

# 2. No systemd here: cloud/shim/systemd-run and systemctl stand in for the calls run.sh
#    and the tests make. The host's cgroup v2 tree has no memory controller (memory is on
#    cgroup v1), so lite is told to go on without it.
export PATH="$here/cloud/shim:$PATH"
export LITE_CG_NOMEM=on
export XDG_SESSION_TYPE=wayland GDK_BACKEND=wayland
cloud_base="$tmp_base/lite-cloud-$uid"
ensure_private_dir "$cloud_base"
export LITE_RUNTIME_DIR="${LITE_RUNTIME_DIR:-$cloud_base/rt}"
export LITE_PROFILE="${LITE_PROFILE:-$cloud_base/profile}"
ensure_private_dir "$LITE_RUNTIME_DIR"
ensure_private_dir "$LITE_PROFILE"

if [ "${1:-}" = "--" ]; then
  shift
  exec "$@"
fi
if [ "${LITE_HEADLESS_DIRECT:-off}" = on ]; then
  # What run.sh would have set, less the unit: GTK's GL renderer (software here).
  export GSK_RENDERER="${GSK_RENDERER:-gl}"
  exec "$here/target/release/lite" "${@:-about:blank}"
fi
exec "$here/run.sh" "${@:-about:blank}"
