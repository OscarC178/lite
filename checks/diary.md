# prod9 diary (builder)

Brief: coordinator message (tester 6, prod8 lite d7abd78b6c45). Unit prefix lite-p9.
Real-profile listings saved: tmp/realprof-before.txt (~/.local/share/lite), tmp/realprof2-before.txt (lite-agents).

## 23 Dec 17:51-18:20 (cut off by a network drop)
- Item 1: crash stack (coredumpctl 606867): panic_cannot_unwind in the evaluate_javascript
  trampoline of App::ping, done = recheck closure (freeze_checked chain). The panic message
  was not kept (tester's rt/ is empty), so the exact line is unknown. Inner frames are
  unwound before the abort, so the stack cannot show it.
  - prod5's `catch` covered only the inbox handler; no WebKit/GLib callback closure was
    guarded ("guard" was only mentioned in a comment, never written).
  - Change: control::{g0, gm, gjs, gs} wrap every timer/idle closure, every JS result
    callback (70 sites, done by tmp/wrapcb.py) and the bodies of 8 unit signal handlers
    (load-changed, web-process-terminated, notify, script messages; tmp/wrapsig.py).
    LITE_CB_GUARD=off.
  - ping: `f(answered.borrow().clone())` held a RefCell borrow for the whole of `done`;
    now released first, and try_borrow is used. Most likely candidate for the panic (not
    proven).
  - New test test_prod9_abort.py (switch tabs = freeze with ping check, SIGKILL other tabs'
    web processes 0-0.9 s later, reload crashed tabs). On prod8: no abort, but lite FROZE
    ITSELF (every thread in do_freezer_trap): a frozen tab whose process died was reloaded
    and the UI process entered the still-frozen cgroup to place the new process. Fix:
    cgroup.rs enter() thaws first (LITE_ENTER_THAW). prod9 build: 150 rounds, 152 kills, ok.
- Item 2: unit had OOMPolicy=continue, memory.oom.group 0, MemorySwapMax=infinity, every
  process oom_score_adj 200 (UI 200, score 806). Raising a web process's adj works without
  privilege (tested 200->210 on my unit). Changes: run.sh MemorySwapMax=LITE_SWAP_MAX_MB
  (512); lite raises web processes to oom_score_adj 500 (LITE_WEB_OOM_ADJ) at placement
  and every 5 s.
- Item 3: the loop is the pressure rule picking the same tab every pass while its sleep is
  deferred by the end gate (sleep() returns without sleeping). And victims ordered by
  last_visible: agent tabs are never shown, so the oldest session's tab always first.
  Change (LITE_SLEEP_FAIR): skip tabs with a pending sleep or a running command; order by
  last used (shown or used by session); tabs used in the last 10 s (LITE_SLEEP_RECENT_S)
  last, only at the hard figure.
- Item 6 started: agent.js fieldInfo returns value/set.
- Before run results/heavy4-p8 (prod8, 10 min, 4 sessions + heavy): INVALID for heavy
  sites, DNS failed for most real loads (network drop). Memory figures from local pages only.

## 24 Dec 16:21 resumed
- Source ahead of binary (run.sh, agent.js, tabs.rs newer than lite 58129611d016): rebuilding.
- 16:24 before run heavy4b-p8 (prod8 binaries, LITE_SWAP_MAX_MB=off = prod8 run.sh behaviour), network checked ok
- 16:25-16:35 code (prod9 binary, not yet tested):
  - item 6 litectl fill_held() before the step after a `fill REF` in look (LITE_FILL_HELD)
  - item 5 run_form page 1: wait up to 15 s for fields; never press Next on page 1 with 0 asked fields filled; "still loading" when no fields (LITE_FORM_LOADING)
  - item 7 default cap also keeps tabs with litectl-typed text (agent_edit) (LITE_CAP_AGENT_TEXT)
  - item 8 restart note asks `tabs --all` (LITE_RESTORED_ALL); reload note dropped when the page moved to another address within 10 s of the action (LITE_RELOAD_NOTE_SAME)
- 16:33 heavy4b-p8 (before): stopped by the 3 GB machine-swap rule after 65 s: unit swap peak 2771 MB, RAM median 1992 MB, 50.8% of samples at cap, sleep-loop lines 101, leftovers peak 18, 0 aborts
- 16:34 heavy4b-p9 (first prod9 try): UI SIGKILLed at 66 s (16:34:07); no kernel OOM line, no systemd-oomd entry, swap at its 512 MB cap. Hypothesis: cgroup.kill on a group holding lite (cgroup.kill logs nothing). Added /proc/self/cgroup check in Cg::kill (LITE_KILL_SELF_CHECK). Rerun.
- 16:44 heavy4c-p9: UI SIGKILLed again at 85 s; no "kill of" line (so not lite's cgroup.kill), no kernel OOM line, app.slice oom_kill still 2 (both from 23 Dec), oom events 8. The owner launched the release Lite at 16:44:38 (1 s before); the first death had no such launch. Next: same run with LITE_SWAP_MAX_MB=off to see whether the swap cap is the trigger.
- 16:5x no-cap prod9 run (heavy4d): alive, unit swap to 2710 MB, stopped by the machine-swap rule at 106 s. mem10 fixed: stop now ends the run (was sleeping RUN_S). Now capped run heavy4e + deathwatch.py (200 ms sampling of the unit).
- 17:04 repick guard (LITE_SLEEP_REPICK_S 5, in_use tabs excluded) after heavy4e showed tab 3 picked 5 times in a row while deferred; heavy4e-p9 (cap 512): alive 600 s, 0 UI aborts, swap peak 512, 67 kernel OOM kills all WebKitWebProcess, crash notes 39. Disk now 26 GB free.
- 17:10 item 1 proofs: test_prod9_abort prod8 2/3 (hang at round 11, self-freeze), prod9 3/3 (150 rounds, 152 kills). Forced panic in ping's callback (LITE_TEST_CB_PANIC=ping): guard off = SIGABRT core (pid 1139963) after 1 round; guard on = 20 rounds, 48 caught, alive.
- 17:2x test_prod9_mem on prod8 (300 s, no swap cap, prod8 binaries): 1 ok-ish (alive; a WebKitWebProcess core), 2 FAIL swap 2767 MB + stopped for machine swap, 3 FAIL 348 repeat picks (309 lines), 4 FAIL 3 cut. Check 3 now counts repeat picks of a tab not placed since.
- 17:3x H1/H2/H3 code added (ui.rs shown_addr, click_selects_all, wheel_setup; hooks ui-addr, ui-addr-click, ui-wheel). test_prod9_mem on prod9 600 s started.
- 17:30 test_prod9_mem prod9 (600 s, fb97839a8839): 4/4. RAM median 1759 (p8 1974), at cap 23.7% (p8 45.3%), unit swap peak 512 (p8 2767), machine swap peak 892 (p8 3131, stopped), 73 kernel OOM kills all page processes, 0 UI aborts, repeat picks 0 (p8 348), cut mid-command 1 (p8 3), false successes 0 (p8 4), crash notes 39. Cost: 20 of 163 heavy looks failed (12 "tab N crashed", 8 "no usable answer"); p8 0 of 69 (but swapping 2.7 GB).
- 17:4x test_prod9_human: prod8 0/3 (hooks missing), prod9 with H switches off: H1 FAIL (bar shows "about:blank"), H2 FAIL (selection lost); prod9 3/3 (one notch = 119 px via ui-wheel; real wheel not injectable: no wlrctl/ydotool, hyprctl/wtype have no wheel).
- test_prod9_small: prod8 1/5 (5: Next pressed with Thing skipped, s=5 and 7 s; 6, 7, 8a fail; 8b passes on prod8 too = not reproduced), prod9 5/5 (after form page-1 wait made 15 s whenever page 1 shows no field; a queued tab is not "loading").
- 17:4x code frozen; final9.sh regression started
- 17:5x H3ext/H4/H5 arrived. H4 research: WebKitGTK 2.54 exposes no rubber-band feature (feature list: only OverscrollBehavior CSS, MomentumScrollingAnimator, ScrollAnimator); WebPage_SetEnable*RubberBanding exists only as internal IPC (Cocoa API). Chromium source: kElasticOverscroll disabled by default on all non-Android, non-Apple builds, so system Chromium on Linux does not bounce. No uinput access (/dev/uinput root 0600), so real wheel injection impossible; Chromium per-notch not measured.
- H5 code written (POLISH_CSS, loading line, ui-shot hook) and parked in tmp/h5/ (source reverted) so cargo test inside final9.sh builds the frozen source.
- 18:10 traps3 in final9 served 404s: prod9/out had no pages/ dir (copy gap); copied prod8/out/pages; rerun traps3 after.
- 18:2x H5 built (lite eb62d6a806c7, litectl e5e6c4ae6e33 unchanged); polish test 2/3 then P3 fixed (container_mb absent, PSS used); final9b.sh started
- 18:45 final9b done on lite eb62d6a806c7 / litectl e5e6c4ae6e33: all pass (sessions 6/6, refusals 4.2%). Real profile ~/.local/share/lite changed (last write 24 Dec 17:02:24: history, cache, LocalStorage, site-modes.json); cause not proven; 0 lite units now. Test profiles deleted. Handing back.
