#!/bin/bash
# prod8: before/after runs of the new tests (prod7 binaries, then this build), then the
# regression list on this build (app/target/release), one browser at a time, on the real
# display (the screen is on). Log in results/final8.txt.
set -u
OUT=$(cd "$(dirname "$0")" && pwd)
APP=$OUT/../app
P7=$HOME/Work/lite-browser/runs/r9u/prod7/app/target/release
LOG=$OUT/results/final8.txt
G=$HOME/Work/ai-workstation-lab/bin/ramguard
wait_green() { while $G | grep -q RED; do sleep 20; done; }
h() { echo "lite $(sha256sum $APP/target/release/lite | cut -c1-12) litectl $(sha256sum $APP/target/release/litectl | cut -c1-12)"; }
res() { grep '^{"test"' "$1" | tail -1 | cut -c1-120; }
echo "start $(date +%T) $(h)" > "$LOG"
cd "$OUT"
# 1. new tests: before (prod7) and after (this build)
for t in test_prod8_urls test_prod8_crash test_prod8_restore test_prod8_small; do
  wait_green; LITE_BIN=$P7/lite LITECTL=$P7/litectl timeout 600 python3 $t.py results/$t-p7.json > results/$t-p7.txt 2>&1
  echo "$t prod7: $(res results/$t-p7.txt) $(date +%T)" >> "$LOG"
  wait_green; timeout 600 python3 $t.py results/$t-p8.json > results/$t-p8.txt 2>&1
  echo "$t prod8: $(res results/$t-p8.txt) $(date +%T)" >> "$LOG"
done
# 2. regression list on this build
wait_green; timeout 900 python3 test_prod6_sessions.py results/sess-p8.json > results/sess-p8.out 2>&1
echo "sessions rc=$? $(grep -E '^jobs|^refus' results/sess-p8.out | head -3 | cut -c1-250 | tr '\n' ' ') $(res results/sess-p8.out) $(date +%T)" >> "$LOG"
wait_green; timeout 900 python3 test_prod6_abort.py results/abort-p8.json > results/abort-p8.out 2>&1
echo "abort rc=$? $(tail -1 results/abort-p8.out | cut -c1-200) $(date +%T)" >> "$LOG"
wait_green; timeout 600 python3 test_prod6_small.py results/small6-p8.json > results/small6-p8.txt 2>&1
echo "prod6_small $(res results/small6-p8.txt) $(date +%T)" >> "$LOG"
ONLY="test_prod5_pin test_prod5_stale test_prod4_mem test_prod4_stall test_prod3_session test_prod1_tab test_prod2_stall" ./run_earlier.sh > results/earlier-p8.txt 2>&1
echo "earlier+traps3 done $(date +%T)" >> "$LOG"
wait_green; PATTERN=swap+bursts MIX=1 N_TABS=26 SLOW_MS=4000 STOP_MAX_MS=40 RUN_S=300 ROUNDS=1 timeout 700 python3 test_prod6_abort.py results/soak5-p8.json > results/soak5-p8.out 2>&1
echo "soak5 rc=$? $(tail -1 results/soak5-p8.out | cut -c1-200) $(date +%T)" >> "$LOG"
wait_green; SEED=1 timeout 260 python3 stress_wrap.py 150 > results/stress-1.log 2>&1
echo "stress seed 1 exit $? $(tail -c 300 results/stress-1.log | tr '\n' ' ') $(date +%T)" >> "$LOG"
cd "$APP" && wait_green && $HOME/Work/ai-workstation-lab/bin/agent-run -m 2G -- cargo test --release -j2 --offline > "$OUT/results/cargo-test-p8.txt" 2>&1
echo "cargo test rc=$? $(grep -E '^test result' $OUT/results/cargo-test-p8.txt | tr '\n' ' ') $(date +%T)" >> "$LOG"
echo "end $(date +%T) $(h) units: $(systemctl --user list-units 'lite-p8-*' --no-legend | wc -l)" >> "$LOG"
