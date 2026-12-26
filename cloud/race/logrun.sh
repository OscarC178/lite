# sourced by the wrappers: logrun CMD ARGS... runs it and appends one line to $RACE_LOG:
# start_epoch<TAB>end_epoch<TAB>exit<TAB>the agent's own arguments
logrun() {
  local t0 t1 rc
  t0=$(date +%s.%N)
  "$@"; rc=$?
  t1=$(date +%s.%N)
  printf '%s\t%s\t%s\t%s\n' "$t0" "$t1" "$rc" "$(printf '%q ' "${RACE_ARGS[@]}" | tr '\n\t' '  ' | cut -c1-600)" >> "$RACE_LOG"
  return $rc
}
