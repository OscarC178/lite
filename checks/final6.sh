#!/bin/bash
# prod6 final chain, one browser at a time, all on the build in app/target/release:
# the 20-minute burst soak, the 300-round mixed run, every earlier test (fix5..prod5,
# traps3), three stress seeds, cargo test. Log in results/final6.txt.
set -u
OUT=$(cd "$(dirname "$0")" && pwd)
APP=$OUT/../app
LOG=$OUT/results/final6.txt
G=$HOME/Work/ai-workstation-lab/bin/ramguard
wait_green() { while $G | grep -q RED; do sleep 20; done; }
h() { echo "lite $(sha256sum $APP/target/release/lite | cut -c1-12) litectl $(sha256sum $APP/target/release/litectl | cut -c1-12)"; }
echo "start $(date +%T) $(h)" > "$LOG"
cd "$OUT"
wait_green; PATTERN=swap+bursts MIX=1 N_TABS=26 SLOW_MS=4000 STOP_MAX_MS=40 RUN_S=1200 ROUNDS=1 timeout 1500 python3 test_prod6_abort.py results/soak-p6.json > results/soak-p6.out 2>&1
echo "soak rc=$? $(tail -1 results/soak-p6.out | cut -c1-200) $(date +%T)" >> "$LOG"
wait_green; BIG_BURSTS=100,200 timeout 3000 python3 burst.py "$APP" 300 2 results/run-p6-s2-final > results/run-p6-s2-final.out 2>&1
echo "burst p6 300 rc=$? $(date +%T)" >> "$LOG"
./run_earlier.sh > results/earlier-all.txt 2>&1; echo "earlier $(date +%T)" >> "$LOG"
./run_stress.sh > results/stress-all.txt 2>&1; echo "stress $(date +%T)" >> "$LOG"
cd "$APP" && wait_green && $HOME/Work/ai-workstation-lab/bin/agent-run -m 2G -- cargo test --release -j2 --offline > "$OUT/results/cargo-test.txt" 2>&1
echo "cargo test rc=$? $(grep -E '^test result' $OUT/results/cargo-test.txt | tr '\n' ' ') $(date +%T)" >> "$LOG"
echo "end $(date +%T) $(h) units: $(systemctl --user list-units 'lite-*' --no-legend | wc -l)" >> "$LOG"
