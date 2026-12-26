#!/usr/bin/env bash
# cloud/mac/checks.sh [FILE...]: checks/test_*.py one after another, passed/total for each.
# Left out: what tests Linux's cgroups and memory caps (cloud/MAC.md says which and why).
# Exit 1 if a check fails that is not in known-failures.txt, or a test ends early.
cd "$(dirname "$0")/../.." || exit 1
. cloud/mac/units.sh
skip=" test_prod4_mem.py test_prod6_abort.py test_prod9_mem.py "
[ "$(uname)" = Darwin ] || skip=""
[ $# -gt 0 ] || set -- checks/test_*.py
mkdir -p tmp/checks
export LITE_LOG_TIME=on
passed=0; total=0; known=0; new=()
# known FILE CHECK: is it in known-failures.txt?
known() {
  local f name
  while IFS='|' read -r f name; do
    case "$f" in '#'*|'') continue ;; esac
    f="${f% }"; name="${name# }"
    if [ "$f" = "$1" ] && [ -n "$name" ] && [ "${2#"$name"}" != "$2" ]; then return 0; fi
  done < cloud/mac/known-failures.txt
  return 1
}
for f in "$@"; do
  n=$(basename "$f")
  case "$skip" in *" $n "*) echo "SKIP  $n (Linux only)"; continue ;; esac
  # The tests serve pages on more than one local address; a new network lease drops them.
  if [ "$(uname)" = Darwin ]; then for ip in 127.0.0.{2..9} 127.1.0.1; do sudo -n ifconfig lo0 alias $ip up; done; fi
  s=$(date +%s); touch tmp/checks/since
  rm -f "tmp/checks/$n.json"
  cloud/run-headless.sh -- timeout "${CHECK_SECS:-600}" python3 "$f" "tmp/checks/$n.json" > "tmp/checks/$n.log" 2>&1; rc=$?
  ok=$(grep -c '^PASS ' "tmp/checks/$n.log"); no=$(grep -c '^FAIL ' "tmp/checks/$n.log")
  passed=$((passed + ok)); total=$((total + ok + no))
  echo "CHECK $n: $ok of $((ok + no)) (exit $rc, $(( $(date +%s) - s )) s)"
  grep -A1 '^FAIL ' "tmp/checks/$n.log" | cut -c1-420
  while IFS= read -r line; do
    if known "$n" "$line"; then known=$((known + 1)); else new+=("$n: $line"); fi
  done < <(sed -n 's/^FAIL //p' "tmp/checks/$n.log")
  # Ended early (time limit, or lite did not start): the end of its output says why.
  if [ ! -s "tmp/checks/$n.json" ]; then
    new+=("$n: ended early (exit $rc)")
    tail -5 "tmp/checks/$n.log" | cut -c1-300 | sed 's/^/  | /'
  elif [ $((ok + no)) -eq 0 ] || { [ "$rc" -ne 0 ] && [ "$no" -eq 0 ]; }; then
    new+=("$n: exit $rc, $ok checks passed")
  fi
  if [ "$(uname)" = Darwin ] && [ "$no" -gt 0 ]; then
    find tmp/run -name '*.log' -newer tmp/checks/since | while read -r g; do echo "  -- $g"; tail -22 "$g" | cut -c1-260 | sed 's/^/  | /'; done
  fi
  # A test cut short leaves its lite running.
  for p in "$units"/*.pid; do [ -e "$p" ] && { kill "$(cat "$p")" 2>/dev/null; rm -f "$p"; }; done
done
echo
echo "MAC CHECKS: $passed/$total, new failures: ${#new[@]} (known failures, listed in known-failures.txt: $known)"
[ ${#new[@]} -eq 0 ] && exit 0
printf '  NEW %s\n' "${new[@]}" | cut -c1-300
exit 1
