#!/bin/bash
# prod6: run every earlier test (fix5..fix10, prod1..prod5, traps3) against the prod6
# build (app/target/release), one browser at a time. Results in results/.
cd "$(dirname "$0")"
for t in ${ONLY:-test_fix5 test_fix6 test_fix6b test_fix6c test_fix7 test_fix7b test_fix7c test_fix7d test_fix8 test_fix9 test_fix10 \
         test_prod1_history test_prod1_tab test_prod2_stall test_prod3_mem test_prod3_replies test_prod3_session test_prod3_targets \
         test_prod4_targets test_prod4_replies test_prod4_site test_prod4_mem test_prod4_stall \
         test_prod5_abort test_prod5_pin test_prod5_stale test_prod5_hangs test_prod5_errors test_prod5_names test_prod5_sigterm}; do
  $HOME/Work/ai-workstation-lab/bin/ramguard >/dev/null
  timeout 900 python3 $t.py results/earlier-$t.json > results/earlier-$t.txt 2>&1
  echo "$t: $(grep "^{\"test\"" results/earlier-$t.txt | tail -1 | cut -c1-200)"
  n=$(systemctl --user list-units 'lite-*' --no-legend | wc -l); [ "$n" != 0 ] && echo "  units left: $n"
done
$HOME/Work/ai-workstation-lab/bin/ramguard >/dev/null
timeout 900 python3 traps3.py results/traps3-prod9 > results/traps3-prod9.txt 2>&1
echo "traps3: $(tail -1 results/traps3-prod9.txt | cut -c1-200)"
