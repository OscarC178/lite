#!/bin/bash
# prod6: after run_p6_main.sh, the new tests again on the final build, then final6.sh.
cd "$(dirname "$0")"
until grep -q " done$" results/run_p6_main.log; do sleep 10; done
RG=$HOME/Work/ai-workstation-lab/bin/ramguard
wait_green() { while $RG | grep -q RED; do sleep 20; done; }
log() { echo "$(date +%T) $*" >> results/run_p6_main.log; }
h=$(sha256sum ../app/target/release/lite ../app/target/release/litectl | cut -c1-12 | tr '\n' ' ')
wait_green; log "sess-p6-final $h"; DURATION=300 timeout 1200 python3 test_prod6_sessions.py results/sess-p6-final.json > results/sess-p6-final.out 2>&1
wait_green; log small-p6-final; timeout 600 python3 test_prod6_small.py results/small-p6-final.json > results/small-p6-final.out 2>&1
log final6; ./final6.sh; log "after done"
