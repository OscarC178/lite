#!/bin/bash
# prod9: reruns on the final build after H5 (UI polish) went in. Log in results/final9b.txt.
set -u
OUT=$(cd "$(dirname "$0")" && pwd)
APP=$OUT/../app
P8=$HOME/Work/lite-browser/runs/r9u/prod8/app/target/release
LOG=$OUT/results/final9b.txt
G=$HOME/Work/ai-workstation-lab/bin/ramguard
wait_green() { while $G | grep -q RED; do sleep 20; done; rm -rf "$OUT"/../tmp/run/profile-*; }
h() { echo "lite $(sha256sum $APP/target/release/lite | cut -c1-12) litectl $(sha256sum $APP/target/release/litectl | cut -c1-12)"; }
res() { grep '^{"test"' "$1" | tail -1 | cut -c1-120; }
echo "start $(date +%T) $(h)" > "$LOG"
cd "$OUT"
wait_green; LITE_BIN=$P8/lite LITECTL=$P8/litectl timeout 600 python3 test_prod9_polish.py results/polish9-p8.json > results/polish9-p8.txt 2>&1
echo "test_prod9_polish prod8: $(res results/polish9-p8.txt) $(date +%T)" >> "$LOG"
for t in test_prod9_polish test_prod9_abort test_prod9_small test_prod9_human test_prod8_urls test_prod8_crash test_prod8_restore test_prod8_small; do
  wait_green; timeout 900 python3 $t.py results/finalb-$t.json > results/finalb-$t.txt 2>&1
  echo "$t: $(res results/finalb-$t.txt) $(date +%T)" >> "$LOG"
done
for p in off on; do
  wait_green; LITE_UI_POLISH=$p timeout 600 python3 test_prod6_small.py results/small6-polish-$p.json > results/small6-polish-$p.txt 2>&1
  echo "prod6_small polish=$p: $(res results/small6-polish-$p.txt) $(date +%T)" >> "$LOG"
done
wait_green; timeout 900 python3 traps3.py results/traps3-prod9b > results/traps3-prod9b.txt 2>&1
echo "traps3: $(tail -1 results/traps3-prod9b.txt | cut -c1-200) $(date +%T)" >> "$LOG"
wait_green; timeout 900 python3 test_prod6_sessions.py results/sess3-p9.json > results/sess3-p9.out 2>&1
echo "sessions 3 $(grep -E '^jobs|^refus' results/sess3-p9.out | head -3 | cut -c1-250 | tr '\n' ' ') $(res results/sess3-p9.out) $(date +%T)" >> "$LOG"
wait_green; timeout 900 python3 test_prod6_abort.py results/abort6b-p9.json > results/abort6b-p9.out 2>&1
echo "prod6_abort $(tail -1 results/abort6b-p9.out | cut -c1-200) $(date +%T)" >> "$LOG"
wait_green; timeout 900 python3 test_prod9_mem.py results/finalb-mem9.json 300 > results/finalb-mem9.txt 2>&1
echo "test_prod9_mem 300 s: $(res results/finalb-mem9.txt) $(date +%T)" >> "$LOG"
echo "end $(date +%T) $(h) units: $(systemctl --user list-units 'lite-p9-*' --no-legend | wc -l)" >> "$LOG"
