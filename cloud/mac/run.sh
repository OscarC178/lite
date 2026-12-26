#!/usr/bin/env bash
# cloud/mac/run.sh - the Mac counterpart of run.sh and of cloud/run-headless.sh (both hand
# over to it on macOS). No systemd and no cgroups here: lite runs as a plain process, tabs
# sleep but never freeze, and there is no memory cap. macOS ends WebKit's page processes
# itself when lite ends.
#
#   cloud/mac/run.sh [URL...]          start lite and stay in front
#   cloud/mac/run.sh -- CMD ARGS...    run CMD with the settings the tests need
#
# LITE_UNIT, LITE_BIN, LITE_RUNTIME_DIR, LITE_PROFILE: as for run.sh.
# Kept to bash 3.2, which macOS has.
set -euo pipefail
here="$(cd "$(dirname "$0")/../.." && pwd)"
if [ "${1:-}" = "--" ]; then
  shift
  export PATH="$here/cloud/mac/shim:$PATH"
  export LITE_RUNTIME_DIR="${LITE_RUNTIME_DIR:-/tmp/lite-cloud/rt}"
  export LITE_PROFILE="${LITE_PROFILE:-/tmp/lite-cloud/profile}"
  exec "$@"
fi
# The process number, for cloud/mac/shim (tests stop lite by its unit name).
if [ -n "${LITE_UNIT:-}" ]; then
  . "$here/cloud/mac/units.sh"
  mkdir -p "$units"; chmod 700 "$units"
  echo $$ > "$units/$LITE_UNIT.pid"
  echo "$$ $LITE_UNIT" >> "$units/started"
fi
if [ -n "${LITE_TEST_PATH:-}" ]; then export PATH="$LITE_TEST_PATH"; fi
if [ $# -eq 0 ]; then exec "${LITE_BIN:-$here/target/release/lite}"; fi
exec "${LITE_BIN:-$here/target/release/lite}" "$@"
