# Sourced by run.sh, checks.sh and shim/systemctl; read by shim/coredumpctl. $units: where
# run.sh notes which process is which test unit (UNIT.pid, and "PID UNIT" lines in
# `started`). Inside the user's own temporary folder, which no other user can open.
if [ -z "${LITE_UNITS_DIR:-}" ]; then
  LITE_UNITS_DIR="$(getconf DARWIN_USER_TEMP_DIR 2>/dev/null || true)"
  [ -d "$LITE_UNITS_DIR" ] || LITE_UNITS_DIR="${XDG_RUNTIME_DIR:-$HOME/.cache}"
  LITE_UNITS_DIR="${LITE_UNITS_DIR%/}/lite-units"
fi
export LITE_UNITS_DIR
units="$LITE_UNITS_DIR"
