#!/usr/bin/env bash
# cloud/mac/quits.sh [N]: does lite take WebKit's processes with it at quit, every time?
# N rounds (8): start, three pages (two sites, so a second page process), one tab closed,
# quit; 10 s later nothing that started in the round may still run. Prints one QUITS line
# a round and a total. Exit 0 only if every round left nothing.
cd "$(dirname "$0")/../.." || exit 1
export LITE_SESSION=quits LITE_RUNTIME_DIR=/tmp/quits/rt LITE_PROFILE=/tmp/quits/pf
rm -rf /tmp/quits; mkdir -p $LITE_RUNTIME_DIR /tmp/quits/www
echo '<title>Q</title><h1>Quit page</h1><a href="http://localhost:8878/b.html" target=_blank>Other</a>' > /tmp/quits/www/a.html
echo '<title>B</title><h1>Second</h1>' > /tmp/quits/www/b.html
python3 -m http.server 8878 -d /tmp/quits/www >/dev/null 2>&1 & srv=$!; trap 'kill $srv 2>/dev/null' EXIT; sleep 1
webkit() { pgrep -f 'com\.apple\.WebKit' | sort; }
resp() { python3 -c 'import ctypes,sys
f=ctypes.CDLL(None).responsibility_get_pid_responsible_for_pid; f.restype=ctypes.c_int
print(f(ctypes.c_int(int(sys.argv[1]))))' "$1" 2>/dev/null; }
L() { cloud/run-headless.sh -- timeout 60 target/release/litectl "$@" >/dev/null 2>&1; }
n=${1:-8}; left=0
for i in $(seq $n); do
  before=$(webkit)
  L look http://127.0.0.1:8878/a.html; L look http://localhost:8878/b.html
  L steps 'open http://127.0.0.1:8878/a.html' 'click Other'; L close 2
  [ $((i % 2)) = 0 ] && L look https://example.com
  # Only what answers to the same program as lite is lite's: the machine's other programs
  # start WebKit too (run 52014583299, round 3: a whole second set with its own network
  # process, none of it in lite's list).
  litepid=$(pgrep -x lite | head -1); lr=$(resp "$litepid"); lites=$(pgrep -x lite | tr '\n' ' ')
  mine=""; other=""
  for p in $(webkit | grep -vxF "${before:-none}"); do
    r=$(resp $p); if [ "$r" = "$lr" ] || [ "$r" = "$litepid" ]; then mine="$mine $p"; else other="$other $p($r:$(ps -o comm= -p "$r" 2>/dev/null | sed 's|.*/||'))"; fi
  done
  [ -n "$other" ] && echo "QUITS note: round $i, not lite's:$other"
  L quit
  for _ in $(seq 20); do
    stale=""; for p in $mine; do kill -0 "$p" 2>/dev/null && stale="$stale $p"; done
    [ -z "$stale" ] && break; sleep 0.5
  done
  if [ -z "$stale" ]; then echo "QUITS ok: round $i, $(echo $mine | wc -w | tr -d ' ') ran, none left"
  else left=$((left + 1)); echo "QUITS no: round $i (lite was $lites, answers to $lr), still running lite: $(pgrep -x lite | tr '\n' ' '), left:"; ps -o pid,lstart,comm -p $(echo $stale | tr ' ' ,) | cut -c1-180; grep -a "quit helpers" $LITE_RUNTIME_DIR/lite.log | tail -10; kill -9 $stale 2>/dev/null; fi
done
echo "QUITS: $((n - left)) of $n rounds left nothing"
[ $left = 0 ]
