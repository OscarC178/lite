#!/bin/bash
# prod7 proof chain, one browser at a time. Phase 1 with the REAL screen (off now), phase
# 2 on a headless sway display started and stopped (by its pid) here. Log: results/chain7.txt
set -u
OUT=$(cd "$(dirname "$0")" && pwd)
APP=$OUT/../app
P6=$HOME/Work/lite-browser/runs/r9u/prod6/app
LOG=$OUT/results/chain7.txt
G=$HOME/Work/ai-workstation-lab/bin/ramguard
export LITE_DOWNLOAD_DIR=$OUT/../tmp/dl
wait_green() { while $G | grep -q RED; do sleep 20; done; }
h() { echo "lite $(sha256sum $APP/target/release/lite | cut -c1-12) litectl $(sha256sum $APP/target/release/litectl | cut -c1-12)"; }
dpms() { hyprctl monitors | grep -o 'dpmsStatus: [0-9]'; }
lg() { echo "$* $(date +%T)" >> "$LOG"; }
cd "$OUT"
echo "start $(date +%T) $(h) screen $(dpms)" > "$LOG"
# ---- phase 1: real screen (off)
wait_green; SITES=real timeout 900 python3 switch_bench.py results/swb-off-p7.json > results/swb-off-p7.out 2>&1
lg "swb screen-off prod7 $(tail -1 results/swb-off-p7.out | cut -c1-110) $(dpms)"
wait_green; LITE_BIN=$P6/target/release/lite LITECTL=$P6/target/release/litectl SITES=real timeout 900 python3 switch_bench.py results/swb-off-p6.json > results/swb-off-p6.out 2>&1
lg "swb screen-off prod6 $(tail -1 results/swb-off-p6.out | cut -c1-110) $(dpms)"
wait_green; BIG_BURSTS=50 timeout 1500 python3 burst.py "$APP" 100 2 results/b100-off-p7 > results/b100-off-p7.out 2>&1
lg "burst100 screen-off prod7 rc=$? $(dpms)"
wait_green; BIG_BURSTS=50 timeout 1500 python3 burst.py "$P6" 100 2 results/b100-off-p6 > results/b100-off-p6.out 2>&1
lg "burst100 screen-off prod6 rc=$? $(dpms)"
wait_green; timeout 900 python3 test_prod6_abort.py results/abort-off-p7.json > results/abort-off-p7.out 2>&1
lg "abort screen-off $(tail -1 results/abort-off-p7.out | cut -c1-120) $(dpms)"
wait_green; PATTERN=swap+bursts MIX=1 N_TABS=26 SLOW_MS=4000 STOP_MAX_MS=40 RUN_S=300 ROUNDS=1 timeout 700 python3 test_prod6_abort.py results/soak5-off-p7.json > results/soak5-off-p7.out 2>&1
lg "soak5 screen-off $(tail -1 results/soak5-off-p7.out | cut -c1-120) $(dpms)"
wait_green; timeout 300 python3 hidden_timing.py results/hidden-off-p7.json > results/hidden-off-p7.out 2>&1
lg "hidden timing screen-off prod7 $(tail -1 results/hidden-off-p7.out)"
# ---- phase 2: headless sway
"$OUT/../tmp/sway/start.sh" > /dev/null
export WAYLAND_DISPLAY=$(ls -t /run/user/1000/ | grep -E '^wayland-[0-9]+$' | head -1)
lg "sway pid $(cat $OUT/../tmp/sway/sway.pid) display $WAYLAND_DISPLAY"
wait_green; SITES=real timeout 900 python3 switch_bench.py results/swb-hl-p7.json > results/swb-hl-p7.out 2>&1
lg "swb headless prod7 $(tail -1 results/swb-hl-p7.out | cut -c1-110)"
wait_green; timeout 300 python3 hidden_timing.py results/hidden-hl-p7.json > results/hidden-hl-p7.out 2>&1
lg "hidden timing headless prod7 $(tail -1 results/hidden-hl-p7.out)"
wait_green; LITE_BIN=$P6/target/release/lite LITECTL=$P6/target/release/litectl timeout 300 python3 hidden_timing.py results/hidden-hl-p6.json > results/hidden-hl-p6.out 2>&1
lg "hidden timing headless prod6 $(tail -1 results/hidden-hl-p6.out)"
wait_green; timeout 300 python3 shot_check.py results/shot-hl.json > results/shot-hl.out 2>&1
lg "shot headless $(tail -1 results/shot-hl.out | cut -c1-200)"
for t in test_prod6_sessions test_prod6_small test_prod6_abort test_prod5_pin test_prod5_stale test_prod4_stall test_prod4_mem test_prod1_tab test_prod2_stall; do
  wait_green; timeout 900 python3 $t.py results/hl-$t.json > results/hl-$t.txt 2>&1
  lg "$t $(grep -E '^\{"test"|^jobs' results/hl-$t.txt | tail -2 | tr '\n' ' ' | cut -c1-260)"
done
wait_green; timeout 900 python3 traps3.py results/traps3-p7 > results/traps3-p7.txt 2>&1
lg "traps3 $(tail -1 results/traps3-p7.txt | cut -c1-150)"
wait_green; SEED=1 timeout 260 python3 stress.py 150 > results/stress-1.log 2>&1
lg "stress seed 1 exit $? $(tail -c 300 results/stress-1.log | tr '\n' ' ' | cut -c1-200)"
wait_green; PATTERN=swap+bursts MIX=1 N_TABS=26 SLOW_MS=4000 STOP_MAX_MS=40 RUN_S=300 ROUNDS=1 timeout 700 python3 test_prod6_abort.py results/soak5-hl-p7.json > results/soak5-hl-p7.out 2>&1
lg "soak5 headless $(tail -1 results/soak5-hl-p7.out | cut -c1-120)"
kill "$(cat $OUT/../tmp/sway/sway.pid)"; sleep 2
lg "sway stopped: $(ps -p $(cat $OUT/../tmp/sway/sway.pid) >/dev/null && echo NO || echo yes)"
cd "$APP" && wait_green && $HOME/Work/ai-workstation-lab/bin/agent-run -m 2G -- cargo test --release -j2 --offline > "$OUT/results/cargo-test.txt" 2>&1
lg "cargo test rc=$? $(grep -E '^test result' $OUT/results/cargo-test.txt | cut -c1-40 | tr '\n' ' ')"
echo "end $(date +%T) $(h) units: $(systemctl --user list-units 'lite-p7-*' --no-legend | wc -l)" >> "$LOG"
