#!/usr/bin/env bash
# run.sh - start lite in its own transient systemd user *service* (A2).
#
# Why a service and not a scope: when lite's main process dies, systemd stops the
# whole unit and KillMode=control-group kills every process left in it, including
# frozen web processes in the tab cgroups below it. That is the orphan guarantee (T5).
#
#   ./run.sh [lite args...]           e.g. ./run.sh --debug https://example.org
#
# Environment it passes through:
#   LITE_UNIT         unit name (default lite-<time>); tests set it so they can stop it
#   LITE_RUNTIME_DIR  control socket folder (default $XDG_RUNTIME_DIR/lite)
#   LITE_PROFILE      profile folder (default ~/.local/share/lite)
#   LITE_GPU=off      turn GPU compositing off (tests only)
#   LITE_BIN          binary to start (default target/release/lite)
#   LITE_FREEZE_MB, LITE_GRACE_MS  tab budget knobs (see src/tabs.rs); LITE_PAGE_CACHE=on (idea 19);
#                     LITE_BUDGET=off keeps every tab awake (experiments only)
#   LITE_QUIET_MS     DOM quiet time before an action replies (default 300; experiments)
#   Round-2 on/off settings (default on unless said): LITE_SAFE_CLOSE, LITE_POST_GUARD,
#   LITE_POPUP_GUARD, LITE_FRAME_WATCH, LITE_MEM=pss|full, LITE_FAST_ACT (default off),
#   LITE_JS=off (page JavaScript off everywhere; tests)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
[ "$(uname)" != Darwin ] || exec "$here/cloud/mac/run.sh" "$@"
bin="${LITE_BIN:-$here/target/release/lite}"
unit="${LITE_UNIT:-lite-$(date +%s%N | cut -c1-13)}"
envs=()
# The unit's own name, so lite knows this group is its own even when LITE_UNIT does not
# start with "lite" (before: tab groups, and the clean-up of old page processes, were off).
envs+=("--setenv=LITE_CG_UNIT=$unit")
# Every LITE_* setting is passed through (except the two run.sh itself uses), so new
# on/off settings need no change here.
lite_vars=$(compgen -e | grep '^LITE_' | grep -v -e '^LITE_UNIT$' -e '^LITE_BIN$' -e '^LITE_CG_UNIT$' || true)
# Round 4: WebKit's own JSC_* and WEBKIT_* settings are passed through too, so engine
# settings (for example JSC_useFTLJIT=false) reach the page processes when set.
engine_vars=$(compgen -e | grep -e '^JSC_' -e '^WEBKIT_' || true)
for v in WAYLAND_DISPLAY DISPLAY XDG_RUNTIME_DIR XDG_SESSION_TYPE XDG_CURRENT_DESKTOP \
         $lite_vars $engine_vars GDK_BACKEND RUST_BACKTRACE; do
  if [ -n "${!v:-}" ]; then envs+=("--setenv=$v=${!v}"); fi
done
# prod4 (fault 1c): GTK draws the window (tab strip, address bar, and the page images
# WebKit hands it) with its own renderer. The default on this machine is Vulkan, and the
# one whole-browser crash (core 337260) was a SIGSEGV in the Asahi Vulkan driver under
# gsk_renderer_render after "VK_ERROR_OUT_OF_DEVICE_MEMORY ... Could not create
# swapchain". Unless the owner set GSK_RENDERER, lite now uses GTK's GL renderer (gl; GTK 4.24 warns that the old name ngl is now gl),
# which has no swapchain to lose. LITE_GSK_DEFAULT picks another default; `off` keeps
# GTK's own choice (Vulkan here). LITE_PROD4=off keeps it too.
if [ -z "${GSK_RENDERER:-}" ] && [ "${LITE_PROD4:-on}" != off ] && [ "${LITE_GSK_DEFAULT:-gl}" != off ]; then
  envs+=("--setenv=GSK_RENDERER=${LITE_GSK_DEFAULT:-gl}")
elif [ -n "${GSK_RENDERER:-}" ]; then
  envs+=("--setenv=GSK_RENDERER=$GSK_RENDERER")
fi
# prod4 (fault 1d): the unit's hard memory cap, in MB (default 2048, as before).
mem_max="${LITE_MEM_MAX_MB:-2048}"
case "$mem_max" in ''|*[!0-9]*) echo "run.sh: LITE_MEM_MAX_MB must be a number of MB" >&2; exit 2;; esac
mem_props=(-p "MemoryMax=${mem_max}M")
# prod4 (fault 1b): LITE_MEM_HIGH_PCT=N (off by default; see DEVELOPING.md) also sets
# MemoryHigh at N % of the cap: above it the kernel reclaims and slows the unit's
# allocations before the cap's out-of-memory kill.
if [ -n "${LITE_MEM_HIGH_PCT:-}" ] && [ "${LITE_MEM_HIGH_PCT}" != off ]; then
  mem_props+=(-p "MemoryHigh=$(( mem_max * LITE_MEM_HIGH_PCT / 100 ))M")
fi
# prod9 (tester 6 item 2): a cap on the unit's swap, in MB (LITE_SWAP_MAX_MB, default
# 512; off = no cap, as before). Without it MemoryMax capped only RAM: the unit pushed
# 5.1 GB into swap on a 7.5 GB machine while "capped" at 2 GB. With both caps full the
# kernel kills inside the unit; lite raises its page processes' oom_score_adj (500 over
# the unit's 200) so a page process is chosen, not the UI process.
swap_max="${LITE_SWAP_MAX_MB:-512}"
if [ "$swap_max" != off ] && [ "${LITE_PROD9:-on}" != off ]; then
  case "$swap_max" in ''|*[!0-9]*) echo "run.sh: LITE_SWAP_MAX_MB must be a number of MB or off" >&2; exit 2;; esac
  mem_props+=(-p "MemorySwapMax=${swap_max}M")
fi
# Tests only (round 7): LITE_TEST_PATH replaces lite's PATH (decoy-program tests).
if [ -n "${LITE_TEST_PATH:-}" ]; then envs+=("--setenv=PATH=$LITE_TEST_PATH"); fi
exec systemd-run --user --quiet --collect --wait --pipe --same-dir \
  --unit "$unit" \
  -p Delegate=yes "${mem_props[@]}" -p KillMode=control-group -p TimeoutStopSec=3 \
  "${envs[@]}" -- "$bin" "$@"
