#!/bin/bash
# prod6 finishing round: the earlier checks that failed on the final build, run on prod5
# under the same headless display; prod3_session again on prod6 (flaky?); the hidden-tab
# timing (item 3). One browser at a time. Log: results/compare7.txt
cd "$(dirname "$0")"
export WAYLAND_DISPLAY=wayland-2
G=$HOME/Work/ai-workstation-lab/bin/ramguard
P5=$HOME/Work/lite-browser/runs/r9u/prod5/app/target/release
LOG=results/compare7.txt
: > $LOG
for t in test_fix5 test_fix6b test_fix7c test_fix10 test_prod3_session; do
  while $G | grep -q RED; do sleep 20; done
  LITE_BIN=$P5/lite LITECTL=$P5/litectl timeout 900 python3 $t.py results/p5hl-$t.json > results/p5hl-$t.txt 2>&1
  echo "prod5 $t: $(grep '^{"test"' results/p5hl-$t.txt | tail -1 | cut -c1-120)" >> $LOG
done
while $G | grep -q RED; do sleep 20; done
timeout 900 python3 test_prod3_session.py results/p6hl-again-prod3_session.json > results/p6hl-again-prod3_session.txt 2>&1
echo "prod6 again test_prod3_session: $(grep '^{"test"' results/p6hl-again-prod3_session.txt | tail -1)" >> $LOG
timeout 600 python3 hidden_timing.py results/hidden-timing.json > results/hidden-timing.out 2>&1
echo "hidden timing: $(tail -1 results/hidden-timing.out)" >> $LOG
HF_OFF=1 timeout 600 python3 hidden_timing.py results/hidden-timing-hfoff.json > results/hidden-timing-hfoff.out 2>&1
echo "hidden timing HIDDEN_FRAMES=off: $(tail -1 results/hidden-timing-hfoff.out)" >> $LOG
echo "end $(date +%T) units: $(systemctl --user list-units 'lite-p7-*' --no-legend | wc -l)" >> $LOG
