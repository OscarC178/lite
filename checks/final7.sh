#!/bin/bash
# prod6 finishing round: everything on ONE build (app/target/release), one browser at a
# time, all with the headless sway display (tmp/sway, WAYLAND_DISPLAY=wayland-2) because
# the laptop's screen is off (no frames there; see DEVELOPING.md "Finishing round").
# Log in results/final7.txt.
set -u
OUT=$(cd "$(dirname "$0")" && pwd)
APP=$OUT/../app
LOG=$OUT/results/final7.txt
G=$HOME/Work/ai-workstation-lab/bin/ramguard
export WAYLAND_DISPLAY=wayland-2
wait_green() { while $G | grep -q RED; do sleep 20; done; }
h() { echo "lite $(sha256sum $APP/target/release/lite | cut -c1-12) litectl $(sha256sum $APP/target/release/litectl | cut -c1-12)"; }
echo "start $(date +%T) $(h)" > "$LOG"
cd "$OUT"
# 1. the switch sample (real sites) with the fix
wait_green; SITES=real timeout 900 python3 switch_bench.py results/swb-real-hl-final.json > results/swb-real-hl-final.out 2>&1
echo "swb final $(tail -1 results/swb-real-hl-final.out | cut -c1-120) $(date +%T)" >> "$LOG"
# 2. sessions, 5 minutes
wait_green; timeout 900 python3 test_prod6_sessions.py results/sess-p6-fin.json > results/sess-p6-fin.out 2>&1
echo "sessions rc=$? $(grep -E '^jobs' results/sess-p6-fin.out | cut -c1-250) $(date +%T)" >> "$LOG"
# 3. abort test (its defaults), then a 10-minute burst soak
wait_green; timeout 900 python3 test_prod6_abort.py results/abort-p6-fin.json > results/abort-p6-fin.out 2>&1
echo "abort rc=$? $(tail -1 results/abort-p6-fin.out | cut -c1-200) $(date +%T)" >> "$LOG"
wait_green; PATTERN=swap+bursts MIX=1 N_TABS=26 SLOW_MS=4000 STOP_MAX_MS=40 RUN_S=600 ROUNDS=1 timeout 1000 python3 test_prod6_abort.py results/soak10-p6.json > results/soak10-p6.out 2>&1
echo "soak10 rc=$? $(tail -1 results/soak10-p6.out | cut -c1-200) $(date +%T)" >> "$LOG"
# 4. new prod6 tests, earlier suites, traps3
for t in test_prod6_small; do wait_green; timeout 900 python3 $t.py results/fin-$t.json > results/fin-$t.txt 2>&1; echo "$t $(tail -1 results/fin-$t.txt | cut -c1-150)" >> "$LOG"; done
./run_earlier.sh > results/earlier-fin.txt 2>&1; echo "earlier $(date +%T)" >> "$LOG"
# 5. the 300-round mixed run
wait_green; BIG_BURSTS=100,200 timeout 3000 python3 burst.py "$APP" 300 2 results/run-p6-s2-fin > results/run-p6-s2-fin.out 2>&1
echo "burst p6 300 rc=$? $(date +%T)" >> "$LOG"
./run_stress.sh > results/stress-fin.txt 2>&1; echo "stress $(date +%T)" >> "$LOG"
cd "$APP" && wait_green && $HOME/Work/ai-workstation-lab/bin/agent-run -m 2G -- cargo test --release -j2 --offline > "$OUT/results/cargo-test-fin.txt" 2>&1
echo "cargo test rc=$? $(grep -E '^test result' $OUT/results/cargo-test-fin.txt | tr '\n' ' ') $(date +%T)" >> "$LOG"
echo "end $(date +%T) $(h) units: $(systemctl --user list-units 'lite-p7-*' --no-legend | wc -l)" >> "$LOG"
