#!/bin/bash
# prod6: the main before/after runs (one browser at a time), results in results/.
cd "$(dirname "$0")"
RG=$HOME/Work/ai-workstation-lab/bin/ramguard
P5=$HOME/Work/lite-browser/runs/r9u/prod5/app/target/release
wait_green() { while $RG | grep -q RED; do sleep 20; done; }
p5() { LITE_BIN=$P5/lite LITECTL=$P5/litectl "$@"; }
log() { echo "$(date +%T) $*" >> results/run_p6_main.log; }
wait_green; log sess-p6;  DURATION=300 timeout 1200 python3 test_prod6_sessions.py results/sess-p6.json > results/sess-p6.out 2>&1
wait_green; log sess-p5;  p5 env DURATION=300 timeout 1200 python3 test_prod6_sessions.py results/sess-p5.json > results/sess-p5.out 2>&1
wait_green; log small-p5; p5 timeout 600 python3 test_prod6_small.py results/small-p5.json > results/small-p5.out 2>&1
for b in p5 p6; do
  wait_green; log abort-swap-$b
  if [ $b = p5 ]; then pre=p5; else pre=env; fi
  $pre env PATTERN=swap SLOW_MS=4000 STOP_MAX_MS=40 N_TABS=12 RUN_S=90 ROUNDS=4 timeout 1500 python3 test_prod6_abort.py results/abort-swap4-$b.json > results/abort-swap4-$b.out 2>&1
  wait_green; log abort-defaults-$b
  $pre env DEFAULTS=1 PATTERN=swap+bursts SLOW_MS=0 MIX=1 N_TABS=26 RUN_S=180 ROUNDS=2 timeout 1500 python3 test_prod6_abort.py results/abort-defaults-$b.json > results/abort-defaults-$b.out 2>&1
done
log done
