#!/bin/bash
# prod9: regression list on the final build (app/target/release), one browser at a time.
# Log in results/final9.txt. Before/after runs of the test_prod9_* tests were done by hand
# (see diary.md); here they run once more on the final build.
set -u
OUT=$(cd "$(dirname "$0")" && pwd)
APP=$OUT/../app
LOG=$OUT/results/final9.txt
G=$HOME/Work/ai-workstation-lab/bin/ramguard
wait_green() { while $G | grep -q RED; do sleep 20; done; rm -rf "$OUT"/../tmp/run/profile-*; }
h() { echo "lite $(sha256sum $APP/target/release/lite | cut -c1-12) litectl $(sha256sum $APP/target/release/litectl | cut -c1-12)"; }
res() { grep '^{"test"' "$1" | tail -1 | cut -c1-120; }
echo "start $(date +%T) $(h)" > "$LOG"
cd "$OUT"
for t in test_prod9_abort test_prod9_small test_prod9_human test_prod8_urls test_prod8_crash test_prod8_restore test_prod8_small; do
  wait_green; timeout 900 python3 $t.py results/final-$t.json > results/final-$t.txt 2>&1
  echo "$t: $(res results/final-$t.txt) $(date +%T)" >> "$LOG"
done
for k in 1 2; do
  wait_green; timeout 900 python3 test_prod6_sessions.py results/sess$k-p9.json > results/sess$k-p9.out 2>&1
  echo "sessions $k rc=$? $(grep -E '^jobs|^refus' results/sess$k-p9.out | head -3 | cut -c1-250 | tr '\n' ' ') $(res results/sess$k-p9.out) $(date +%T)" >> "$LOG"
done
wait_green; timeout 900 python3 test_prod6_abort.py results/abort6-p9.json > results/abort6-p9.out 2>&1
echo "prod6_abort rc=$? $(tail -1 results/abort6-p9.out | cut -c1-200) $(date +%T)" >> "$LOG"
wait_green; timeout 600 python3 test_prod6_small.py results/small6-p9.json > results/small6-p9.txt 2>&1
echo "prod6_small $(res results/small6-p9.txt) $(date +%T)" >> "$LOG"
wait_green; ONLY="test_prod5_pin test_prod5_stale" ./run_earlier.sh > results/earlier-p9.txt 2>&1
echo "prod5_pin, prod5_stale, traps3: $(tr '\n' ' ' < results/earlier-p9.txt | cut -c1-400) $(date +%T)" >> "$LOG"
cd "$APP" && wait_green && $HOME/Work/ai-workstation-lab/bin/agent-run -m 2G -- cargo test --release -j2 --offline > "$OUT/results/cargo-test-p9.txt" 2>&1
echo "cargo test rc=$? $(grep -E '^test result' $OUT/results/cargo-test-p9.txt | tr '\n' ' ') $(date +%T)" >> "$LOG"
cd "$OUT"; wait_green; timeout 1200 python3 test_prod9_mem.py results/final-mem9.json 600 > results/final-mem9.txt 2>&1
echo "test_prod9_mem 600 s: $(res results/final-mem9.txt) $(date +%T)" >> "$LOG"
echo "end $(date +%T) $(h) units: $(systemctl --user list-units 'lite-p9-*' --no-legend | wc -l)" >> "$LOG"
