#!/bin/bash
# prod6 finishing round: switch_bench.py (real sites) per variant; one browser at a time.
cd "$(dirname "$0")"
RG=$HOME/Work/ai-workstation-lab/bin/ramguard
P5=$HOME/Work/lite-browser/runs/r9u/prod5/app/target/release
for v in "$@"; do
  while $RG | grep -q RED; do sleep 20; done
  case $v in
    p5) e="LITE_BIN=$P5/lite LITECTL=$P5/litectl" ;;
    base) e="" ;;
    *) e="$v=off" ;;
  esac
  env $e SITES=real timeout 900 python3 switch_bench.py results/swb-real${TAG}-$v.json > results/swb-real${TAG}-$v.out 2>&1
  echo "$v $(tail -1 results/swb-real${TAG}-$v.out | cut -c1-160)" >> results/swb-real${TAG}.txt
done
