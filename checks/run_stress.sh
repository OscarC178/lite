#!/bin/bash
# prod6: three stress seeds (runs/r9t/soak/out/stress.py, copied) against the prod6 build.
cd "$(dirname "$0")"
for s in 1 2 3; do
  $HOME/Work/ai-workstation-lab/bin/ramguard >/dev/null
  SEED=$s timeout 260 python3 stress.py 150 > results/stress-$s.log 2>&1
  echo "stress seed $s exit $? $(tail -c 300 results/stress-$s.log | tr '\n' ' ')"
  n=$(systemctl --user list-units 'lite-*' --no-legend | wc -l); [ "$n" != 0 ] && echo "  units left: $n"
done
