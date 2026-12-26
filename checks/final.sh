#!/bin/bash
# prod5 final chain, one browser at a time, all on the build in app/target/release:
# cargo test, the 300-round mixed run (two big switch bursts), a prod4 150-round run
# for the drawn:false "before" count, the new tests, every earlier test, stress seeds.
set -u
OUT=$(cd "$(dirname "$0")" && pwd)
APP=$OUT/../app
LOG=$OUT/results/final${FINAL_TAG:-}.txt
G=$HOME/Work/ai-workstation-lab/bin/ramguard
mkdir -p "$OUT/results"
echo "start $(date +%T) lite $(sha256sum $APP/target/release/lite | cut -c1-12) litectl $(sha256sum $APP/target/release/litectl | cut -c1-12)" > "$LOG"
cd "$APP" && $G >/dev/null && $HOME/Work/ai-workstation-lab/bin/agent-run -m 2G -- cargo test --release -j2 --offline > "$OUT/results/cargo-test.txt" 2>&1
echo "cargo test rc=$? $(grep -E '^test result' $OUT/results/cargo-test.txt | tr '\n' ' ') $(date +%T)" >> "$LOG"
cd "$OUT"
$G >/dev/null; BIG_BURSTS=100,200 timeout 3000 python3 burst.py "$APP" 300 2 results/run-p5-s2${FINAL_TAG:-} > results/run-p5-s2${FINAL_TAG:-}.out 2>&1
echo "burst p5 300 rc=$? $(date +%T)" >> "$LOG"
[ -z "${SKIP_P4:-}" ] && $G >/dev/null && BIG_BURSTS=100 timeout 1800 python3 burst.py $HOME/Work/lite-browser/runs/r9u/prod4/app 150 2 results/run-p4-s2-150 > results/run-p4-s2-150.out 2>&1
echo "burst p4 150 rc=$? $(date +%T)" >> "$LOG"
./run_p5_new.sh p5; echo "new tests $(date +%T)" >> "$LOG"; cat results/new-p5.txt >> "$LOG"
./run_earlier.sh > results/earlier-all.txt 2>&1; echo "earlier $(date +%T)" >> "$LOG"
./run_stress.sh > results/stress-all.txt 2>&1; echo "stress $(date +%T)" >> "$LOG"
echo "end lite $(sha256sum $APP/target/release/lite | cut -c1-12) litectl $(sha256sum $APP/target/release/litectl | cut -c1-12) units: $(systemctl --user list-units 'lite-*' --no-legend | wc -l)" >> "$LOG"
