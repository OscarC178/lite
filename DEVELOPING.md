# lite: working on lite itself

(Moved out of AGENTS.md in round 5 to keep that guide short.)

Code map: `src/tabs.rs` (tabs, states, command entry), `src/drive.rs` (agent commands,
settle), `src/agent.js` (snapshot, refs, actions, page index; isolated world),
`src/track.js` (page-world tracker, `LITE_SMART_WAIT` only), `src/dialog.rs` (page dialogs), `src/control.rs`
(socket), `src/bin/litectl.rs` (client and text output).
Tests: `python3 tests/run.py part-a`, `part-b`, `a-d`..`a-f`, `b-f` (T4, `bench/t4.py`),
`i23`. Results go to `bench/results.json`. Fixtures: `tests/fixtures/`.
Safety tests: `python3 tests/r2.py close|post|popup|marker|wait|all`,
`python3 tests/r3.py home|split|marks|light|dialog|reuse|all` (`R3_OUT=`), and
`python3 tests/r4.py crash|lone` (`R4_OUT=`), and
`python3 tests/r5.py map|freeze [N] [control]|tabs|mem|renum|smart|read` (`R5_OUT=`), and
`python3 tests/r6.py dialog|busy|console|article|ioscroll|steps|dialogs|dismiss30 [N]` (`R6_OUT=`;
settings under test from the environment), and
`python3 tests/r7.py reftab|stepsq|console|dialogtab|closerace|newtab|login [N]` (`R7_OUT=`), and
`python3 tests/r9.py shield|waits|leftovers|loginport|daily|ai [N]` (`R9_OUT=`; round 9; fixtures
`shield.html`, `signup.html`, `seeds.html`, `download.html`, `upload.html`, `sound.html`), and
`python3 tests/r8.py ripple|video|names|reclaim` (`R8_OUT=`; fixtures `ripple.html`, `names.html`, `video.html` with `clip.mp4`, served over http by the test). `ui-tab N` is a test-only
socket command that does what clicking tab N in the window does; `hosts [--clear]` (test-only) lists
the hosts the shown tab requested. `bench/r7trackers.py on|off OUT.json` compares `LITE_TRACKERS` on 10 sites.
(`tests/srv.py` is their local web server). `LITE_BIN=` / `LITECTL=` pick the build;
`R2_OUT=` / `LITE_RESULTS=` / `T4W_OUT=` send results to a file outside the app folder.
Also: `tests/r2mem.py` (memory figure against the cgroup), `tests/r2freeze.py` (how often
tabs freeze), `tests/r2home.py DATA SAMPLE` (home page checks), `bench/t4w.py` (AI tasks
with waits, lite against agent-browser), `bench/scorecard.py` (home page data), `bench/r3modes.py` (real sites in each mode),
`bench/r3peak.py` (memory every 250 ms while 15 sites load).
Home page source: `src/home.html` (data format: `home-data.md`), code in `src/home.rs`.

Settings (environment variables, passed through by `run.sh`; each change can be turned
off to compare). `run.sh` also passes WebKit's own `JSC_*` and `WEBKIT_*` variables;
check `/proc/PID/environ` of a page process (`WebKitWebProcess`) to confirm one arrived:
| Setting | Default | Off |
|---|---|---|
| `LITE_SAFE_CLOSE` | on: close/sleep wait for a starting web process to connect | `off` |
| `LITE_POST_GUARD` | on: form answers are not sent again | `off` |
| `LITE_POPUP_GUARD` | on: pop-up address check, agent pop-ups open behind | `off` |
| `LITE_POPUP_OPENER` | on (Linux): a page's new window in a person's tab is a real pop-up, a new tab in front whose page has `window.opener`, `postMessage` and `window.close()` (pop-up sign-in needs them). It shares its opener's web process, so neither sleeps nor freezes while both are open; if the opener is closed first, the pop-up lives on. `target=_blank` without `rel=opener`, middle and Ctrl clicks, and tabs of a `LITE_SESSION` get a plain tab. In the sign-in window a pop-up to a block-listed address is refused | `off`: every new window is a plain tab with no opener |
| `LITE_FRAME_WATCH` | on: trusted typing in all frames keeps the tab | `off` |
| `LITE_MEM` | full: Pss + compressed swap + shared memory charged to lite that no process maps | `pss`: leaves the last part out |
| `LITE_FREEZE_MB` | 650 (450 with `LITE_MEM=pss`): above this total, hidden tabs freeze | a number |
| `LITE_MARK_RULE` | on: untouched tabs opened by address ignore marks the page set itself | `off` |
| `LITE_MODES` | on: per-site Full / Light / No scripts | `off`: every site Full, no saved file |
| `LITE_FREEZE_FIRST` | off | `on`: opening a tab in front freezes the shown tab first (not if playing, edited or agent-attached) |
| `LITE_KILL_LEFTOVERS` | on: sleeping a tab also ends processes left in its cgroup | `off` |
| `LITE_LEFTOVER_CHECK` | on: before ending leftovers (on sleep, close or crash), lite checks no other awake tab uses them; used ones move to that tab's cgroup | `off`: end them at once |
| `LITE_TABS_PAGES` | on: `tabs` in pages with `more:` | `off`: one list (cut at 4,000 characters) |
| `LITE_TABS_SHORT` | on: `tabs` gives one short line per tab; unknown `--from` is an error | `off`: full records (round 4) |
| `LITE_MEM_ONE` | on: one figure, the container's, shown and budgeted | `off`: both figures (round 4, then `LITE_MEM_BOTH` and `LITE_MEM_BUDGET` apply) |
| `LITE_MEM_BOTH` | on (only with `LITE_MEM_ONE=off`): window and `mem` show lite's figure and the container's | `off`: lite's figure only |
| `LITE_MEM_BUDGET` | `higher` (only with `LITE_MEM_ONE=off`): the budget uses the higher of the two figures | `lite`: lite's figure only |
| `LITE_FREEZE_PING` | on: before freezing a tab, lite asks the other awake tabs to answer, and again 300 ms after; if one stops, the tab is thawed at once, never frozen again and its cgroup never killed | `off` (round 4) |
| `LITE_BANNER_CLICK` | off (round 6): any covered control is refused | `on`: a control under a cover is clicked only if its nearest fixed or sticky layer covers under half the window, the cover is inside that layer, nothing from the cover up to the layer holds a control, and the cover is not in a dialog; `loose`: the round-5 rule (any cover inside the same layer or dialog) |
| `LITE_FREEZE_RECHECK` | on: a tab that missed a ping while another was frozen is blamed only if, once thawed, it answers twice running and the frozen group holds a process that is not its own (or one the silent tab uses); the do-not-freeze mark ends at that tab's next page load; the same recheck runs before leftovers are moved (not blamed: kept in main/, never killed) | `off` (round 5) |
| `LITE_ARTICLE_WARN` | on: `read --article` adds `left_out:` when comment blocks, a long paragraph or much prose were left out | `off` |
| `LITE_CONSOLE_PIPE` | off (round 7; a page can fake lines for another tab, and an unread output can hang lite). `on`: WebKit writes console messages to standard error/output; lite reads them back through a pipe and adds error lines to `console` as `(engine) ...` (all lines with `--debug`); every page console message also reaches lite's own output | (`on` for tests only) |
| `LITE_DIALOGS` | on: once an agent sends a page command, page dialogs are held for `litectl dialog` (see AGENTS.md); dismissed after 30 s | `off`: WebKit's own dialogs |
| `LITE_STEPS` | on (read by `litectl`): `litectl steps` | `off`: `steps` is sent to lite as an unknown command |
| `LITE_REF_TAB` | on (round 7): refs belong to the tab they were last given for; `click`/`fill`/`press` with a ref refuse on another shown tab; `TAB:REF` names the tab | `off` (round 6) |
| `LITE_DIALOG_TAB` | on (round 7, only with `LITE_DIALOGS`): dialogs are held only in tabs an agent sent a page command to; `tab N` with a held dialog replies at once naming it and restarts the 30 s | `off` (round 6) |
| `LITE_STEPS_RAWFILL` | on (round 7, read by `litectl`): a `fill` step's text is everything after the ref as written, minus one outer pair of quotes | `off` (round 6: split into words, quotes dropped) |
| `LITE_SCROLL_NOTE` | on (round 7): action replies add `scrolled:` when the page moved | `off` (round 6: a scroll alone replied `no visible change`) |
| `LITE_LEFTOVER_WEB` | on (round 7): clearing a tab's leftovers ends only WebKit web processes; other processes in its cgroup (sandbox helpers `bwrap`, `xdg-dbus-proxy`) move to main/ | `off` (round 6: all ended; closing a tab while it starts could end lite) |
| `LITE_START_GUARD` | on (round 7): while another tab is starting, clearing leftovers keeps web processes not placed for the cleared tab (moved to main/) | `off` (round 6) |
| `LITE_TRACKERS` | not set: advert and tracker hosts are blocked in agents' tabs, and in a person's own only when they tick "Block trackers" in the window's Full / Light menu (kept in the profile folder's `block-trackers.json`; as it comes only frames from those hosts are refused there). `on` or `off` decides it for every tab, whatever the menu says. A tab whose page ran out of memory with blocking on may be loaded again without it (`LITE_SITE_NOTES`, `LITE_RUNAWAY_GUARD`). Blocked: all request types, third-party only (`TRACKERS` in `src/modes.rs`: lite's own list, made from a survey of 104 public sites described there; no outside list is copied). Not covered: adverts a site serves from its own address or a content network, smaller and regional advert firms, video adverts (YouTube), cookie banners, empty advert boxes. Sign-in, payment and human-check hosts stay allowed. `LITE_TRACKERS_OFF=site,site` leaves those sites alone. The first page of a run may start before the filter is built (about 20 ms); `on`, said outright, makes it wait | `off`: only frames from those hosts are blocked |
| `LITE_LEAN` | on (agent mode, `src/lean.rs`): a tab owned by a `LITE_SESSION` leaves out pictures, web fonts, video and sound. It loads in full for `--pictures` and `shot`, and by itself when the page is empty, mostly a picture, map or canvas, worked by picture-only controls, or asks for pictures or scripts. `look` says `mode: lean` or `mode: full, because ...` | `off` (as it comes on Mac, where pictures cannot be held back yet): agents' tabs load everything |
| `LITE_SITE_NOTES` | on: `site-notes.json` in the profile folder keeps, for each site, which way of loading worked last, and (`blocking_off`) the sites whose page ran out of memory with trackers blocked, which agents' tabs then open with blocking off (30 days, 500 sites). Advice only; safe to delete; never changes the block list | `off` |
| `LITE_RUNAWAY_GUARD` | off (as it comes): only the kernel ends a page that runs away with memory. `on`: a page process that grew by 1000 MB or more within 3 s, while lite is at 92% of its cap or more, and that is still climbing on a second look 150 ms later, is ended by lite just before the kernel does it. Under a cap too small for that (`LITE_MEM_MAX_MB` below about 1090) the guard does nothing and the kernel ends the page. With either: any page that runs out of memory is loaded again by itself once (never twice in 60 s, never again at the same address in that tab, never a sent form, not a person's hidden tab); in an agent's tab that one time is with tracker blocking off if it was on. Then the tab stays crashed: its page says why, with "Reload" and, if trackers were blocked, "Reload without tracker blocking"; `tabs` says it in the tab's line. `net`, `console` and `scripts` still answer there from what was recorded. `net` marks refused requests `blocked tracker`: page elements (scripts, pictures, styles, frames), not a page's own fetch, XHR or beacon, which WebKit reports to nobody | `off` |
| `LITE_ANIM_MB` | 400: an animated PNG or AVIF whose frames x width x height x 4 is over this many MB shows its first frame and a play mark; a click plays it. WebKitGTK 2.54.3 keeps every frame of these two kinds (`src/stills.rs`; `src/bigpic.c`, built by `build.rs` with `cc`, is loaded into the page processes with `LD_PRELOAD`) | `0`: off, as WebKit comes |
| `LITE_CACHE_SWAP` | off (as it comes): the `Blobs` folder of the disk cache is kept empty and read-only, so WebKit keeps bodies inside its cache records and never swaps a loaded picture's data for the file. With the swap, an animated picture keeps every frame it has shown (WebKitGTK 2.54.3; `src/diskcache.rs`) | `on`: as WebKit comes |
| `LITE_SIGNED_PROFILE` | the signed-in store's folder (`~/.local/share/lite-signed-in`), see `src/signed.rs`. A person signs in with `litectl signin SITE`; agents then use that site signed in | |
| `LITE_SIGNIN_PROVIDERS` | extra OAuth sign-in provider hosts allowed inside a sign-in tab (comma-separated `host` or `host=wipe_domain`; ignored under `LITE_AGENT_ONLY`). `accounts.google.com` is built in and its `google.com` cookies and site data are wiped from the signed-in store when the sign-in tab closes (and on next start after a crash) | only `accounts.google.com` |
| `LITE_PROFILE_BUTTON` | on: a button at the right of the toolbar of a person's window: the sites agents are signed in to, each with Remove, and "Add a site..." (as `litectl signin SITE`, `--list`, `--remove SITE`). Never there with `LITE_AGENT_ONLY` | `off`: no button |
| `LITE_BLOCKED_SITES` | the block list, where agents only read, signed out (`~/.config/lite/blocked-sites.json`; as it comes: `src/blocked.json`) | |
| `LITE_AGENT_ONLY` | `1`, read when lite starts. **An agent launcher must set it on the command that starts the browser** (the first `litectl`, or `run.sh`), not only on the agent's own commands: set only there, an agent gets round it by unsetting it. A lite that is already running does not change; quit it and start it again. With it, every command on lite's socket is an agent's, whatever `LITE_SESSION` or the client's environment says (a nameless one is session `agent`), so `confirm` and `signin` are refused, and so is `quit` (from anyone: stop its unit with `systemctl --user stop`, or close its window); the block list and the confirm file are read only from the person's `~/.config/lite` (home folder from the system's user list), and `LITE_BLOCKED_SITES` and `LITE_CONFIRM_OFF` do not count. Not a lock: an agent with a full shell can still edit those files or start another lite | off |
| `LITE_CONFIRM_OFF` | where a person has switched `--confirm` off, and until when (`~/.config/lite/confirm-off.json`; written by `litectl confirm off SITE\|all [--for 2h]`) | |
| `LITE_FETCH` | off (`src/fetch.rs`): `on` lets `look` take a page's words from its HTML with no page process when nothing acts on the page. Measured on the scorecard's pages: 0.01 to 0.16 s against 0.3 to 1.0 s, but words the page's style hides are given as if shown, so it is not on | |
| `LITE_NET_KEEP` | 300: requests kept for each page for `net`; `net --hosts` lists the other sites a page called | |
| `LITE_IDLE_RECLAIM` | `file` (round 8): after 10 s with no command (`LITE_IDLE_RECLAIM_S`) and no tab loading, the kernel is asked once to drop file cache in main/ (window and network processes) and in tab groups that hold no process; runs again after the next command | `off`; `all`: also pushes main/'s unused memory to compressed swap (experiment) |
| `LITE_RIPPLE_CLICK` | off (round 9; it repeated Pay presses, ledger 194). `on` (round 8): a control under a see-through layer inside its own box (4 px), with no text, control or picture, sharing a parent under 1.5 times its area, and no dialog around the layer that does not also hold the control, is clicked | `on` |
| `LITE_VIDEO_LINE` | on (round 8): `snapshot` adds `video:` (time, length, playing/paused/waiting, muted, frames) for the largest shown video | `off` |
| `LITE_NAME_CLICK` | on (round 8): `click NAME` clicks the one shown control whose name or visible text is exactly NAME (case ignored); otherwise refused with `candidates:` | `off` (a non-number is a usage error) |
| `LITE_STEPS_READ` | on (round 8, read by `litectl`): `steps` also takes `open` (waits for load with a hidden snapshot), `snapshot`, `read`, `find`, `outline`; a new page stops the run only if a later step uses a ref number | `off` (round 7) |
| `LITE_PROD4` | on (prod4): every prod4 change below (in lite, litectl and run.sh's renderer default) | `off`: prod3 behaviour |
| `LITE_WAKE_THROTTLE` | on (prod4): a switch drops wakes an earlier switch made unwanted; under memory pressure every hidden tab woken by a switch and not used goes back to sleep at once | `off` |
| `LITE_STALL_RECOVER`, `LITE_STALL_SECS` | on, 15 (prod4): the shown tab is restarted in a new process (sleep, wake) when it drew nothing after a switch and does not answer a script in 2 s, or when it has not answered the 5 s watchdog's script for 15 s while not loading; once a minute per tab at most, not with typing, a form result or sound; the next reply says `note: tab N had stopped drawing and answering; lite restarted its page (reloaded)` | `off`; seconds (5 at least) |
| `LITE_WAKE_GRACE_MS` | 600 (prod4): an unused woken tab whose process connected less than this long ago is not ended yet (ending a just-connected process once aborted the browser) | a number of ms; `0` = no grace |
| `LITE_FAST_PRESSURE`, `LITE_PRESSURE_POLL_MS` | on, 250 (prod4): a thread reads the unit's memory every 250 ms and runs the pressure rule at once when the hard figure passes `LITE_PRESSURE_PCT` or memory.events `high` rises (was: every 2 s) | `off`; a number (50 at least) |
| `LITE_CRASH_NOTE` | on (prod4): the next reply after a tab's web process ended says `note: tab N crashed (its web process ended); litectl reload N`, or, out of memory, the peak and whether lite loaded it again | `off` |
| `LITE_PROD4_NAMES` | on (prod4, agent.js): accents folded; `(shows "...")`; renamed refs stale; a ref that is also a control's name refused (`ref:N`, `name:[N]`) | `off` |
| `LITE_PROD4_FILL`, `LITE_PROD4_FORM` | on (prod4, litectl): `fill GROUP OPTION` within that group; a form heading or legend as a qualifier; `form --submit` with no fields refused | `off` |
| `LITE_PROD4_LOADING` | on (prod4): reads while an asked page has not arrived reply `error: still loading after N s` | `off` |
| `LITE_PROD4_TYPED` | on (prod4): page input counts as a person's typing only after a person's key/press/drop in that tab within 3 s, top page or same-origin frame | `off` |
| `LITE_PROD4_SITE` | on (prod4): an IPv4/IPv6 address or localhost is a site of its own (port ignored) | `off`: last two labels, as before |
| `LITE_PROD4_HISTORY`, `LITE_PROD4_SEARCHES` | on (prod4): true counts, `--from K`, `--remove WORDS`; searches through litectl (`open WORDS`, engine result addresses) recorded | `off` |
| `LITE_PROD4_SESSION` | on (prod4): clean quit leaves session.json with no tabs (unless `LITE_RESTORE=always` and history on); a form result comes back "not reloaded"; the reopened note goes when those tabs are woken or closed | `off` |
| `LITE_PROD4_REPLIES`, `LITE_PROD4_UNTIL`, `LITE_PROD4_NAMEWAIT` | on (prod4): `form`/`fill` name a held dialog; `status: HTTP 4xx`; `mode` says if its reload failed; `adjusted:` for --timeout/--limit; `tabs --from N` = first tab N or above; `until` unmet on the first line; the 5 s name wait also when a shown control holds the words | `off` |
| `LITE_PROD5` | on (prod5): every prod5 change below (lite and litectl; each also has its own switch) | `off`: prod4 behaviour |
| `LITE_SAFE_STDERR` | on (prod5, fault 1): lite's log lines ignore a closed output pipe (`eprintln!` panicked on EPIPE inside a GLib callback and aborted the browser) | `off` |
| `LITE_PANIC_GUARD` | on (prod5, fault 1): a panic while handling a command or a page script's answer is caught; the client gets `error: internal ...`, the log `internal error caught ...` with file:line; the inbox is not borrowed twice | `off` (a panic aborts lite) |
| `LITE_TEST_PANIC` | off (prod5, test only): `test-panic` command panics on purpose | `on` |
| `LITE_PIN` | on (prod5, fault 2; lite and litectl): every request of one litectl run carries its tab (`pin`) and the run's id (`client`); lite acts on that tab or refuses (closed, asleep, held by another live run), never on another; a tab held by a live run is not loaded over by another run's `go` | `off` |
| `LITE_STALE_GUARD` | on (prod5, faults 3, 6): only the failure of the address asked for ends its wait; reads after a failed load give `error: could not load the address asked for (URL): WHY`; history is not given the failed address | `off` |
| `LITE_HISTORY_FIX` | on (prod5, fault 6): a page loaded again counts as another visit; only the committed address is recorded | `off` |
| `LITE_URL_CHECK` | on (prod5, fault 6): `open`/`go` refuse addresses GLib cannot parse or without a host (`ht!tp://::`) | `off` |
| `LITE_FILE_GUARD` | on (prod5, fault 6): a web page cannot take its tab to a `file:` address | `off` |
| `LITE_FILE_REFUSE`, `LITE_ALLOW_FILE` | on, off (prod5, litectl): `file:` addresses are refused in open/look/steps/form | `off`; `LITE_ALLOW_FILE=on` allows them |
| `LITE_QUOTED_NAME` | on (prod5, litectl): `click "7"` inside `steps`/`look` = the control named 7 | `off` |
| `LITE_SHOWN_EXACT` | on (prod5, agent.js): a control whose visible text is exactly the asked name, with no other candidate, is clicked even if its accessible name differs or holds a risk word; `did:` names both | `off` |
| `LITE_RISKY_WAIT` | on (prod5, litectl): a click refused because only a longer name matched (`Delete all`) waits up to 5 s for an exact one | `off` |
| `LITE_DOWNLOAD_NOTE` | on (prod5, litectl and lite): replies say `download: started NAME -> PATH (STATE)`; folder from `LITE_DOWNLOAD_DIR` (default the user's Downloads) | `off` |
| `LITE_PLAIN_ERRORS` | on (prod5): WebKit's "Unsupported result type" and "context destroyed" become plain words; the raw words go to the log | `off` |
| `LITE_CRASH_ONCE` | on (prod5): the crash note is given once per crash | `off` |
| `LITE_SIGTERM_RESTORE` | on (prod5): SIGTERM (systemctl stop, logout) writes the open tabs as an unclean session, so the next start reopens them asleep; `quit` stays clean | `off` (SIGTERM ends lite at once) |
| `LITE_JS_DEADLINE`, `LITE_JS_TIMEOUT_MS` | on, 15000 (prod5, fault 4): a page script lite runs that gets no answer in this time replies `error: ... did not answer lite within 15 s`; a late answer is dropped | `off`; a number (1000 at least) |
| `LITE_LOOK_SETTLE` | on (prod5, fault 4; lite and litectl): `look` waits after loading with `settle` (load and quiet, 5 s at most, no page script) instead of a snapshot it threw away (kept when a later item acts on a ref number) | `off` |
| `LITE_POST_RECOVER` | on (prod5, fault 4): a form answer that drew nothing after a switch: if it still answers a script, its view is mapped again; if not, it is restarted without sending the form again; the next reply says which | `off` |
| `LITE_GSK_DEFAULT` | `gl` (prod4, run.sh): the window's GTK renderer when `GSK_RENDERER` is not set (a set `GSK_RENDERER` is passed through) | `vulkan`, `cairo`, or `off` (GTK's own default, Vulkan here) |
| `LITE_MEM_MAX_MB` | 2048 (run.sh): the unit's MemoryMax | a number of MB |
| `LITE_MEM_HIGH_PCT` | unset (run.sh): no MemoryHigh | a percent of `LITE_MEM_MAX_MB`: MemoryHigh, where the kernel starts reclaiming and slowing the unit |
| `LITE_AUTOSTART` | on (round 8, read by `litectl`): if nothing answers on `.../ctl.sock`, run ramguard (`LITE_RAMGUARD`; RED refuses), then start `run.sh` (`LITE_RUN_SH`) under a lock file in the socket folder, log in `lite.log` there | `off` |
| `LITE_LOOK` | on (round 9, `litectl` and lite): `look ITEM... [--for TEXT]... [--limit N] [--scroll]`; addresses load in the shown tab, action items run in order; each page is given whole up to `--limit` (6000) characters, else only items holding a `--for` word; `given: X of Y characters`; page errors at the end | `off` |
| `LITE_FIND_SCROLL` | on (round 9, `litectl`): `find TEXT --scroll` presses End until a match, the page stops growing twice, 15 presses or 30 s | `off` |
| `LITE_SIMILAR_NAMES` | on (round 9, agent.js): a "not defined" page error lists names in inline scripts and inline handlers that differ only by case or by up to 2 letters | `off` |
| `LITE_OPEN_REUSE` | on (round 9): `go URL` (used by `open` in `steps` and `look`) loads in the shown tab unless it has an edited form, a form answer, or is not awake | `off`: a new tab each time |
| `LITE_NAME_WAIT` | on (round 9, `litectl`): in `steps` and `look`, `click NAME` with no match yet is retried every 250 ms for 5 s | `off` |
| `LITE_QUIET_LEFTOVERS` | on (round 9, ledger 191): after 10 s with no command and no tab loading or starting, web processes in main/ that no tab lists get the freeze-and-ask leftover check again (once per quiet spell) | `off` |
| `LITE_REMOVE_RECLAIM` | off (round 9, ledger 192) | `on`: reclaim a tab group's charge before removing it |
| `LITE_TOP_RECLAIM` | off (round 9) | `on`: idle reclaim also asks the container for its unowned amount, file cache only |
| `LITE_LOGIN_STRICT` | on (round 9, ledger 176): `login` needs the saved address's scheme, host and port to equal the page's; IPv6 and user-info addresses refused; `op` stopped after 30 s (`LITE_OP_TIMEOUT_S`, tests, at most 30); one login at a time | `off` (round 7 host rule) |
| `LITE_DOWNLOADS` | on (round 9): downloads go to `LITE_DOWNLOAD_DIR` (default the Downloads folder), never over a file; `downloads` lists them; an action that starts one says `download:` | `off`: WebKit's own handling (saves silently into the Downloads folder) |
| `LITE_UPLOAD` | on (round 9): `upload REF PATH` puts a file (full path, 10 MB at most) into a file field | `off` |
| `LITE_MUTE` | on (round 9): `mute [N] [on\|off]`, Ctrl+M, a crossed-speaker mark, `muted` in `tabs --long` | `off` |
| `LITE_PROXY` | unset: the system proxy settings | `none` (round 7, for the idle-connection test): no proxy |
| `LITE_OP_BIN` | unset: `login` is off | full path of an `op` program (round 7, `src/login.rs`); only that path is run, never one found on PATH; a path resolving to `/usr/bin/op` is refused in this build. Tests use `tests/fake-op/op` (reads `$LITE_FAKE_OP_DIR/items.json`) |
| `LITE_TEST_CERT`, `LITE_TEST_CERT_HOST` | unset | tests only: accept one certificate file for these hosts (comma-separated), for local https |
| `LITE_TEST_PATH` | unset | tests only (`run.sh`): lite's PATH, to put a decoy program first |
| `LITE_OBSERVER_WAIT` | on (only with `LITE_SMART_WAIT=on`): after an action, the reply also waits two frames and one task, and IntersectionObserver and ResizeObserver callbacks in that window are followed (the page can see the wrapped constructors) | `off` |
| `LITE_REFS_NOTE` | on: `snapshot` says `refs: renumbered` on a new page | `off` |
| `LITE_READ_JOBS` | on: `find`, `outline`, `read --section`, `read --article` and `progress:` lines | `off` (round 4) |
| `LITE_SMART_WAIT` | off: actions wait for 300 ms of quiet | `on`: actions follow the timers, frames and requests they start (a small script in the page's own world wraps `setTimeout`, `requestAnimationFrame`, `fetch` and `XMLHttpRequest`; pages can see the wrappers) |
| `LITE_OWN_RULE` | names: Light learns only hosts whose name matches the site | `majority`: also a host serving most of a page's outside scripts (round 3) |
| `LITE_CACHE_MODEL` | `viewer`: no disk cache, no page cache | `document-browser`: disk cache on; `browser`: also WebKit's page and process caches (experiments) |
| `LITE_GPU` | unset: WebKit's default | `off`: no GPU compositing (tests) |
| `LITE_GRACE_MS` | 1500: how long a hidden tab stays as it is before freezing or sleeping | a number |
| `LITE_FAST_ACT` | off | `on`: click/fill/press reply without the 300 ms quiet (or pass `--fast` per action; `litectl` uses it automatically for intermediate text fills) |
| `LITE_OPEN_WAIT` | on: a read straight after `open` waits for the new page to start loading | `off` |
| `LITE_HOME` | off: new tabs are blank | `on`: new tabs show the home page |
| `LITE_HOME_DATA` | unset: home page figures say "not measured yet" | path to a JSON file from `bench/scorecard.py` (keep it outside the app folder) |
| `LITE_JS` | on | `off`: page JavaScript off (tests) |
| `LITE_OWN_HOSTS` | unset | tests only: extra own hosts, `site=host,host;site=host` |
| `LITE_TEST_ANSWER` | unset | tests only: `cancel` or `reload` answers the switch warning |
| `LITE_PROD1` | on (prod1): every prod1 change below | `off`: fix10 behaviour (no frame time limit, no stall bar, no history) |
| `LITE_FRAME_WAIT_MS` | 3000 (prod1): `tab N`, `open` and window tab clicks answer after the first drawn frame or after this many ms, whichever is first; a reply with no frame says `drawn: false` and a warning; a woken tab answers after 15 s at most | `0`: wait for a frame with no limit (fix10) |
| `LITE_STALL_WATCH` | on (prod1): when the shown tab finishes loading and draws no frame within 3 s, the window shows a bar saying the page has stopped drawing, and `log` says so | `off` |
| `LITE_HISTORY` | on (prod1): pages visited and address-bar searches are kept in `PROFILE/history.json` (see below); suggestions under the address bar; History button and Ctrl+H | `off`: nothing recorded, nothing suggested, no file written, `history` refused |
| `LITE_PROD2` | on (prod2): pages get no camera or microphone (`navigator.mediaDevices` is missing; WebKit setting enable-media-stream off), which stops the drawing freeze below | `off`: WebKit's default, media stream on (prod1 behaviour) |
| `LITE_SMOOTH_SCROLL` | on: WebKit's default (each wheel step is animated) | `off` (prod1, an option for the owner to try; not measured, scripts cannot drive the wheel): wheel steps move at once. Before prod3 it never reached the tabs (`tab_settings()` did not copy it) |
| `LITE_PROD3` | on (prod3): every prod3 change below (in lite and litectl) | `off`: prod2 behaviour |
| `LITE_PRESSURE` | on (prod3): memory-pressure rule, see "Memory (prod3)" | `off` |
| `LITE_PRESSURE_PCT` / `LITE_PRESSURE_HARD_PCT` | 65 / 85 (% of the unit's memory.max, hard figure) | numbers |
| `LITE_AGENT_AWAKE` | 2 (prod3): hidden tabs an agent filled that stay awake (most recently shown first) | a number |
| `LITE_PRE_SWEEP`, `LITE_PRE_SWEEP_PCT`, `LITE_PRE_SWEEP_MS` | on, 40, 2000 (prod3): before `look`/`open` steps load a page, once memory is at 40 % of the limit, wait up to 2 s for leftover web processes to be ended | `off`; numbers |
| `LITE_RESTORE` | on (prod3): session restore after an unclean exit (`PROFILE/session.json`, 0600) | `always`: after a clean quit too; `off`: no file written or read |
| `LITE_ERROR_EXIT` | on (prod3, litectl): a reply whose first line is `error:` exits 1 | `off` |
| `LITE_AUTOSTART` | unset: litectl starts lite if none answers (prod3: not when `LITE_RUNTIME_DIR` is set without `LITE_PROFILE`) | `off`: never; `on`: also in that case |

## prod9 (sixth blind test, runs/r82/breaker; log in runs/r9u/prod9/tmp/tester6-log.md)

Tests and results: runs/r9u/prod9/out (test_prod9_*.py, mem10.py, results/, diary.md).
`LITE_PROD9=off` turns every prod9 change off (lite, litectl and run.sh); each has its own switch.

- Callback guard (control.rs `g0`/`gm`/`gs`/`gjs`, LITE_CB_GUARD): every GLib timer and
  idle closure, every WebKit script-result callback and the bodies of the tab signal
  handlers run inside `catch`. A Rust panic inside a C callback cannot unwind and aborts
  the whole browser (tester 6: panic_cannot_unwind in `ping`'s evaluate_javascript
  callback, 5 s after a page process aborted). prod5's `catch` covered only the inbox
  handler. A caught panic is logged ("caught in callback FILE:LINE") and counted.
  Wrapped by tmp/wrapcb.py and tmp/wrapsig.py; new closures must be wrapped by hand.
- `ping` (tabs.rs) no longer holds a RefCell borrow while its `done` closure runs, and
  uses try_borrow: a late reply delivered while `done` ran would have panicked.
- Frozen tab group (cgroup.rs `enter`, LITE_ENTER_THAW): lite moves itself into a tab's
  group to start its web process there. A frozen tab whose process died and was then
  reloaded moved lite into a frozen group: every lite thread stopped (found by
  test_prod9_abort on prod8). Now the group is thawed first; still frozen = not entered.
- Swap cap (run.sh, LITE_SWAP_MAX_MB, default 512; `off` = no cap): MemorySwapMax on the
  unit. Before, the unit was capped at LITE_MEM_MAX_MB of RAM but could push any amount
  into swap (tester 6: 5.1 GB).
- Page processes first under OOM (tabs.rs `raise_web_oom`, LITE_WEB_OOM, LITE_WEB_OOM_ADJ
  default 500): every web process in a tab group gets oom_score_adj 500 (the unit gives
  all processes 200, lite's UI included). With OOMPolicy=continue and memory.oom.group 0
  the kernel kills one process, the highest score: now a page process, not the UI.
- Sleep victims (prod3_budget, LITE_SLEEP_FAIR, LITE_SLEEP_RECENT_S default 10): a tab
  whose sleep waits for the end gate, or that has a command running, is not picked
  again (tester 6: 544 lines in 5 min putting tab 2 to sleep). Victims are ordered by
  last use (shown, or used by its session), not last shown: agent tabs are never shown,
  so the oldest session was always first. Tabs used in the last 10 s go last and are
  spared below the hard figure.
- `form` page 1 (litectl, LITE_FORM_LOADING): while page 1 shows no field at all (a tab
  still loading, or still queued to load), waits up to 15 s for one; a page still
  loading then gives "still loading"; Next is never pressed on page 1 when page 1 shows
  fields and none of the asked ones was filled. A first page with no field at all (only
  Start) is pressed as before, after the 15 s.
- Fill held (litectl `fill_held`, LITE_FILL_HELD): in `look` and `steps`, before the
  step after a `fill REF TEXT`, the field must still hold text (agent.js `fieldInfo`
  now gives `set`/`value`, never a password's value); otherwise the run stops with
  "did not hold".
- Default cap (`default_room`, LITE_CAP_AGENT_TEXT): text typed by litectl counts as
  typed text; such a tab is not the one closed.
- Restart note (litectl `autostart`, LITE_RESTORED_ALL): counts reopened tabs with
  `tabs --all` (inside a session the count was missing: "earlier tabs are gone").
- "Loaded again" note (tabs.rs load-committed, LITE_RELOAD_NOTE_SAME): dropped when the
  page moved to another address within 10 s of the action (a sent form's answer page).

- Repeat picks (prod3_budget, LITE_SLEEP_REPICK_S default 5): a tab the pressure rule
  picked is not picked again for 5 s, and a tab in use by a command is never picked.
  (heavy4e: one tab picked 5 times in a row while its sleep waited.)
- Kill self-check (cgroup.rs `kill`, LITE_KILL_SELF_CHECK): before writing cgroup.kill,
  lite reads its own group from /proc/self/cgroup and refuses to kill a group that holds
  it. (A diagnosis guard; the two UI deaths seen in prod9's first runs were not this.)
- Address bar (owner H1, ui.rs `shown_addr`, LITE_ADDR_EMPTY): lite's home page and
  about:blank show an empty bar with the placeholder "Search or enter address".
- One click selects the address (owner H2, ui.rs `click_selects_all`): a click on the bar
  when it is not focused, or the first one after a new address came into it, selects the
  whole address; the next places the caret; double click selects a word. Ctrl+L and Alt+D
  select all. A page that loads does not write over what is being typed (`show_in_bar`).
- Keys, taken before the page or the bar sees them (ui.rs): Ctrl+T, Ctrl+W, Ctrl+L, Ctrl+Tab,
  Ctrl+Shift+Tab, Ctrl+R and F5, Alt+Left and Alt+Right, with Caps Lock on too.
  `checks/test_popup.py keys bar` presses real keys and clicks a real mouse, on a hidden
  sway screen (`checks/realinput.py`); the `ui-*` test commands only call the handlers.
- Mouse wheel (owner H3, ui.rs `wheel_setup`, LITE_WHEEL, LITE_WHEEL_STEP default 120 CSS
  px per notch): wheel notches scroll at once (no smooth animation) by the step; the page
  gets a `wheel` event first and keeps it if it calls preventDefault (maps); the nearest
  scrollable box under the pointer scrolls, else the page. Touchpad (surface units,
  kinetic), Ctrl+wheel (zoom) and pages with scripts fully off go to WebKit as before.
  litectl scroll is not affected. Wheel over a cross-site frame scrolls the page around it.
- Window polish (owner H5, ui.rs `POLISH_CSS`, LITE_UI_POLISH): a second GTK style sheet
  for lite's own chrome only: 32 px toolbar buttons with a short press scale, a rounded
  address bar with an accent focus ring, tab hover and press states, a focus-visible
  ring on tabs, theme colours only. A thin loading line under the address of the shown
  tab (WebKit's estimated-load-progress; hidden when the load ends). Transitions are
  100-150 ms and run only on hover, press and focus changes; GTK drops them when the
  desktop turns animations off. No page content is touched.
- Overscroll bounce (owner H4): not built. WebKitGTK 2.54 has no rubber-band setting
  (its feature list has only CSS overscroll-behavior and the momentum animator), and
  Chromium on Linux does not bounce by default either (kElasticOverscroll is off outside
  Android and macOS).
- Test hooks (tests only): `ui-addr` (also gives the loading-line fraction), `ui-shot
  PATH.png` (PNG of the window, path under LITE_RUNTIME_DIR), `ui-addr-click [blur]`, `ui-wheel N`; and
  LITE_TEST_CB_PANIC=ping makes ping's script callback panic (test_prod9_abort CBPANIC).
## prod8 (fifth blind test, runs/r83/breaker)

Tests and results: runs/r9u/prod8/out (test_prod8_*.py, mem10.py, results/, diary.md).
`LITE_PROD8=off` turns every prod8 change off (lite and litectl); each has its own switch.

- `form URL` after `open` of pages still loading (tabs.rs `load_in`). A tab that was just
  opened waits in the placement queue (one web process is placed at a time, up to 3 s
  each). `go` loaded the new address at once, then the queued first load ran and
  replaced it: the fields went to the opened page (exit 0). Now a tab still queued has
  its queued load replaced by the new address. Also the address bar.
- `form "http://x/p?want=7" 'Thing=q7'` (litectl `run_form`): a first item that starts
  with http://, https:// or file:// and has no space is the address, even with `=`.
- Crash notes go to the owning session only (`handle`): `note: tab N crashed (WHY);
  litectl reload N`, once, in the next reply of the session that owns tab N (no
  LITE_SESSION: tabs no session owns). Before, the first reply of any client took it.
- Web processes that die and are no tab's page (`oom_watch`, every 5 s): when the unit's
  oom_kill count rises and no tab's page ended, lite's log says so; no reply mentions it.
  Tester 5's two deaths were such processes: the OOM kill was a process WebKit kept
  for tab 17/18 that no view used (no `web-process-terminated` came), the SIGABRT a
  slept tab's leftover (in main/) whose own watchdog aborted it while its GStreamer audio
  shut down.
- Session tabs awake (`prod3_budget`): each agent session keeps only its current tab
  awake (LITE_SESSION_AWAKE, default 1); its other hidden tabs sleep after the grace,
  least recently used first. Under memory pressure a session's current tab that the
  session has not used for LITE_SESSION_IDLE_SLEEP_S (60) s is slept like any other.
- Restart keeps ownership (session.rs `set_owners`/`owners`): `session.json` stores each
  tab's session (`"owner"`); tabs reopened after `systemctl stop` or a crash go back to
  their session, the last one reopened being its current tab.
- Popups (`popup`): a tab opened by a session's page belongs to that session and opens
  behind; `session end` closes it.
- Default-session cap (`default_room`): tabs litectl opens with no LITE_SESSION are capped
  at LITE_DEFAULT_TABS (20; 0 = none). At the cap the least recently used one is closed,
  never the shown tab, one a person opened, one with typed text or a form answer, or one
  in use; the reply says which (`closed tab N ...`).
- Replies: a read after an action whose page then loaded again says `note: the page
  loaded again after the last step (DID) replied` (drive.rs `action_reply` marks
  `act_gen`); a session whose current tab was closed is told its other tabs; `tabs
  --all` works in a session with no tab; `about:blank` has no `status: HTTP N`; "tab went
  away" names the cause (`gone`: closed, slept, crashed); an HTML page whose agent
  script is not ready yet is "still starting", not "this kind of page".
- A killed litectl (`error_exit_guard`): litectl runs itself again as a child that does
  the work (prod3, for the exit code). Killing litectl ended only the parent; the child
  ran every later step (tester 5: 5 of 5). Now the child gets SIGTERM when its parent
  dies (PR_SET_PDEATHSIG), so steps not yet sent are never run; a step already sent to
  lite (often the load) still finishes. The guide says to `look` before retrying.
- `reload N` on a crashed tab was refused in a session ("asleep or frozen now") by the
  pinned-tab check; it now runs, as the crash note says.
- Leftovers kept "because another tab is between pages" (`clear_leftovers`,
  `nav_could_use`): only processes that navigation could be using are kept (born after
  it started, the spare just before it, or all of them when it is the same site, is
  starting or has no start time); the rest go through the usual check. Tester 5's
  SIGABRT was such a kept leftover.

| Setting | Default | Off |
|---|---|---|
| LITE_GO_QUEUED | on | a load in a queued tab is replaced later (prod7) |
| LITE_FORM_ADDR | on | `form` takes only an address without `=` |
| LITE_CRASH_OWNER | on | any client's next reply takes the note; `reload N` |
| LITE_OOM_LOG | on | no log line for unaccounted OOM kills |
| LITE_SESSION_SLEEP | on | no per-session awake cap or idle sleep |
| LITE_SESSION_AWAKE | 1 | tabs awake per session, its current one included; the tab that opened the current one stays awake too |
| LITE_SESSION_IDLE_SLEEP_S | 60 | 0: a session's current tab is kept under pressure |
| LITE_RESTORE_OWNER | on | restored tabs belong to no session |
| LITE_POPUP_OWNER | on | popups belong to no session |
| LITE_DEFAULT_CAP / LITE_DEFAULT_TABS | on / 20 | no cap for default-session tabs |
| LITE_RELOAD_NOTE | on | no note when the page loaded again after an action |
| LITE_CHILD_DIES (litectl) | on | a killed litectl's child runs the later steps |
| LITE_RELOAD_CRASHED | on | `reload N` of a crashed tab refused in a session |
| LITE_NAV_NARROW | on | every leftover kept while any tab is between pages |
| LITE_TABS_ALL, LITE_NO_CURRENT, LITE_BLANK_STATUS, LITE_HTML_STARTING | on | prod7 replies |

## prod7 (screen off; unattended agents)

Tests and results: runs/r9u/prod7/out (chain7.sh, results/chain7.txt, diary.md).

- No frames at all vs one page not drawing (tabs.rs `frames_check`). With the laptop
  screen off (Hyprland dpms off) or the window on a workspace not shown, Wayland sends
  the window no frame callbacks, GTK's frame clock stops and no page can draw. prod6
  then waited the 3 s frame limit on every switch, replied `drawn: false`, showed the
  "stopped drawing" bar and could restart pages. Now a probe asks the window's own frame
  clock for frames (a tick callback, up to 700 ms; 3 ticks = frames flow; one tick can
  come without the compositor). It runs alongside a switch's frame wait (and before the
  after-load drawing check); its answer is kept 2 s (on) or 1.5 s (off), and while off
  it is asked again every 2 s, so checks resume by themselves. While off: a switch is
  answered once its page answers a script (else after 2 s, then the script-answer stall
  check, which restarts only a page that does not answer); replies say
  `note: screen is off (no frames reach the window); frames not checked`; no
  `drawn: false`, no bar, no restart for lack of frames; the smart wait treats the tab
  as hidden. Scripts, timers and loads run as before; `shot` works (WebKit draws the
  snapshot itself). Tested with the real screen off and on a headless sway display.
- Hidden-tab action wait (drive.rs smart_tick, track.js/agent.js `pendF`): animation
  frames are counted on their own; in a tab that cannot draw (not shown, or no frames)
  they are left out of the wait, and after the 300 ms cutoff the "may be animating"
  wait is 100 ms, not 500. Timers and requests are still waited for.

| Setting | Default | Off |
|---|---|---|
| `LITE_FRAMES_PROBE` | on: screen-off detection and handling above | `off` (prod6: every wait runs to its limit) |
| `LITE_HIDDEN_FAST` | on: frames left out, 100 ms animation wait, in tabs that cannot draw | `off` (prod6 hidden wait) |

## prod6 (fourth blind test, runs/r84/breaker)

Tests: runs/r9u/prod6/out/test_prod6_*.py (local server `p6srv.py`), run on prod5 and
prod6; results and diary there. `LITE_PROD6=off` turns every prod6 change off.

- Whole-browser abort (priority 1). A sandboxed web process sends WebKit its
  credentials over a socket just after it starts; if lite ends it first, WebKit's UI
  process reads zero bytes and calls `g_error` ("Connection: failed to receive
  credentials"), which always aborts. `g_error` is fatal by design: a log handler or
  writer runs but cannot stop the abort, and G_DEBUG only adds fatal levels, so there
  is no setting that makes this survivable. The cause in tester 4's log and in our
  reproduction (cross-site load, then the tab hidden and slept): the tab counted as
  "connected" from any load event of its view (its old process), while the new process
  of a process swap was still starting in the tab's cgroup; the sleep's leftover
  clean-up killed it. Now (`end_gate`, `pid_unsettled` in tabs.rs):
  - `connected` comes only from a committed load or a script answer;
  - before any kill (sleep, unwake, leftovers, sweep, close, pressure, stall restart, all
    go through these), every web process in the tab's cgroup must be at least
    `LITE_KILL_MIN_AGE_MS` old, not stopped, and run `LITE_KILL_MIN_THREADS` threads;
    else it is moved to main/ and looked at again by the sweep, or the sleep is asked
    again in 500 ms;
  - a closed tab whose process is not fully started stays in `closing` until it is
    (a script round trip gives the evidence); the old 10 s forced kill is gone;
  - a burst of `tab N` wakes only the tab still chosen after `LITE_WAKE_SETTLE_MS`.
- Sessions (priority 2, src/sessions.rs). litectl sends `LITE_SESSION`; a session owns
  the tabs it opened (shown as `[name]` in the tab strip), has its own current tab, and
  every command acts on that tab whether shown or not (a hidden current tab is kept
  awake; if slept for memory it is woken hidden for the next command). Other sessions'
  tabs are refused unless `--any-session`. `look`/`go` reuse the session's tab; `tabs`
  lists the session's tabs (`--all`: all); `session end` / `close --mine` close them.
  A reply says when a person or another session navigated the tab since. No
  LITE_SESSION: the "default" session, as before (shown tab), but it does not act on
  or load over a session's tab. No sound per-shell fallback was found: an agent's tool
  calls often run in fresh shells with fresh process groups and session ids.
- Modes: `mode X` from a named session is for that session's tabs on the site and is
  not saved; from the default session or the window it is saved for the site as
  before. A session's tab keeps the saved mode it found when it came to a site until it
  leaves the site (`mode_snap`), so a mode saved meanwhile does not change its work half
  way. False "clicked/saved" replies had two causes, both reproduced:
  1. another client's `mode noscripts` was saved for the site and reloaded the agent's
     tab with page scripts off; agent.js still runs, so a script button did nothing and
     the click replied ok;
  2. a race: the scripts setting was changed only when the next page's response came
     (or at its Started event). On a cross-site load WebKit had already made the new
     process with the old setting, so a page went from a noscripts site to a full one
     parsed with scripting off: WebKit then drops every `<script>` and `on*` attribute
     (document.scripts.length was 0) while the setting read "on". Measured: 18-65 false
     successes per minute with one default client toggling noscripts on another site.
  Now: `go`/`look` set the mode before the load starts; a flip during a navigation
  reloads the page once at commit (`late_flip`); a click or key that changed nothing in
  a tab whose scripts are off, or whose own handler threw, is an error (agent.js
  `handler_error`, a probe for inline handlers); the default session acts on its own
  last tab when the window shows an agent's tab (it was refused, so its `mode full`
  never ran and noscripts stayed saved).
- Refs (`snapshot`/`read` numbers) are kept per session; another session's read no
  longer makes them "from another tab".
- Smaller items: an option text part that fits more than one select option is refused
  with the list, and the chosen option is named; a field in no form/fieldset takes the
  nearest heading before it as qualifier; `look` prints `opened: tab N`; `htp:/x`,
  `http:/x`, `javascript:`, `mailto:` and other non-web schemes are refused by open/go/
  look instead of searched (the address bar is unchanged); "this page has no agent
  script" is replaced by the reason (still loading, blank tab, not a web page) and a
  `next:`; a blank tab's `read` is an error; `look --json` and `litectl --json look`
  print one JSON object (ok, error, next, text).

| Setting | Default | Off / values |
|---|---|---|
| `LITE_END_GATE` | on: never end a web process that is not fully started | `off` (prod5) |
| `LITE_KILL_MIN_AGE_MS` | 5000 | ms |
| `LITE_KILL_WORKED_MS` | 150: a web process that has used this much CPU may be ended from 1 s old, not 5 s (0: age only) | ms |
| `LITE_SWEEP_AFTER_MS` | 400: how soon after a new page the old page's process is looked for | ms |
| `LITE_LOAD_CLOCK` | on: a read's waits count from the page's load event | `off` |
| `LITE_BLANK_START` | unset; litectl sets `asleep` when it starts lite for a session: the empty first tab has no web process | `asleep` |
| `LITE_CG_UNIT` | set by run.sh: the unit whose cgroup is lite's own, whatever its name | unit name |
| `LITE_KILL_MIN_THREADS` | 4 | number |
| `LITE_WAKE_SETTLE` / `LITE_WAKE_SETTLE_MS` | on, 250: a switch to an asleep tab wakes it only if still chosen after this | `off` / ms |
| `LITE_SESSIONS` | on: `LITE_SESSION` (litectl) is honoured | `off`: ignored |
| `LITE_SESSION_TABS` | 8 tabs per session (its least recently used other tab is closed) | number |
| `LITE_SESSION_IDLE_MIN` | 30: a session idle this long has its tabs closed | minutes; `0` never |
| `LITE_HIDDEN_FRAMES` | on: in a tab not shown, pending animation frames stop holding an action's reply after 300 ms (hidden views draw no frames; every hidden action waited 5 s) | `off` |
| `LITE_NOSCRIPT_GUARD` | on: no-effect click/press in a noscripts tab, or whose page handler threw, is an error | `off` |
| `LITE_MODE_RACE` | on: mode set before `go`; a page reloaded once if the scripts setting flipped while it loaded | `off` |
| `LITE_SESSION_MODE_SNAPSHOT` | on: a session's tab keeps the site's saved mode while it stays on the site | `off` |
| `LITE_PLAIN_ERRORS` | on: plain reasons for "no agent script" | `off` |
| `LITE_ADDR_GUARD` | on: malformed and non-web addresses refused by open/go/look | `off` |
| `LITE_PROD6_FILL` | on: ambiguous select parts refused; heading qualifiers | `off` |
| `LITE_GO_ASLEEP` | on: `go` into an asleep shown tab wakes it with the address (with debounced wakes, it opened a new tab each time: 84 tabs after a 6-min burst run, 37 now) | `off` |
| `LITE_PROD6_LOOK_OPENED`, `LITE_PROD6_LOOK_JSON` | on: look's `opened:` line; look JSON | `off` |
| `LITE_WAKE_SETTLE_LEAD` | on: a lone switch (none in the settle time before it) wakes at once; only quick runs of switches wait. The settle alone cost about 0.3 s per wake (finishing round, see below) | `off` (every wake waits) |
| `LITE_MODE_PINNED` | on: `mode` acts on the tab its client was working on, shown or not, awake or asleep (it was refused when a person switched tabs, leaving `noscripts` saved); with no LITE_SESSION, `mode` acts on the tab the default session's last command acted on or opened, not on the tab shown now (a person changing the shown tab's mode uses the window's switch) | `off` |

Finishing round (prod6). Tab-switch "regression" (0.81 s -> 3.84 s, drawn:false 246 of
269): measured, mostly not lite. The laptop's screen was off (Hyprland `dpmsStatus: 0`);
then the compositor sends no frame callbacks, no frame is drawn and every switch waits
the 3 s frame limit. prod5 on the same screen-off machine: 3.98 s, 73 of 73 drawn:false.
With a headless sway as the display (tmp/sway/start.sh, `WAYLAND_DISPLAY=wayland-2`)
prod5 took 1.10 s and prod6 1.40 s; the 0.3 s was the wake settle (off: 1.07 s), now
paid only by quick runs of switches (`LITE_WAKE_SETTLE_LEAD`): sample 0.91 s, 300-round
run 0.84 s, 9 drawn:false. A click in a hidden session tab takes 0.70 s against 0.07 s
shown: the smart wait's 300 ms hidden cutoff plus its 500 ms "was blocked, maybe
animating" wait (drive.rs, smart_tick); not cut (no time to retest). The probe used by
LITE_NOSCRIPT_GUARD is a detached element (never put in the page).

## prod5 (third blind test, runs/r85/breaker)

Tests: runs/r9u/prod5/out/test_prod5_*.py (local server `p5srv.py`), run on prod4 and
prod5 by `run_p5_new.sh p4|p5`; results and diary there.

- Whole-browser abort (fault 1). The core (759422) held "failed printing to stderr:
  Broken pipe": run.sh had been started under `timeout 60`, the reader of lite's output
  went, and the next log line (`eprintln!` in `App::note`) panicked inside a GLib
  callback, which cannot unwind: SIGABRT. `note` now writes with `writeln!` and ignores
  errors. Also: `control::catch` (catch_unwind) guards the inbox callback and page-script
  answers; it is sound with GTK's non-Send types because everything stays on the main
  thread (AssertUnwindSafe; state touched by the failed command may be half-changed, so
  the log records it). A panic in other C callbacks (signal handlers, timeouts) still
  aborts; those were audited for unwrap and indexing instead.
- Pinning (fault 2). litectl composes `look`/`steps`/`form` from many requests; each
  used the shown tab, so another client's `open` in between moved later steps to its
  page. Now each request names its tab and client. A held tab is used (even hidden,
  if awake) by its run only.
- Bounded replies (fault 4): page scripts get 15 s; look no longer snapshots after load.
  Measured on prod4: CNN `snapshot` 31.3 s after a 5 s settle cap; the rest was the
  reading script waiting for the page's own scripts.
- SIGTERM: a self-pipe signal handler and a reader thread send `Msg::Term` to the main
  loop, which writes the session as unclean and shuts down.

## prod4 (second blind test, runs/r86/breaker)

Measured with runs/r9u/prod4/out (burst.py = the tester's mixed rounds with `tab N`
bursts; gsk_table.py; heavy.py; dbus2.py). Tables and raw files are there.

- Memory crash (fault 1). A burst of switches woke 5-7 tabs at once; the unit sat at the
  2 GB cap and the window's Vulkan renderer died (core 337260). Now: a later switch
  undoes earlier wakes still loading (`unwake`); under pressure every hidden tab a switch
  woke and nobody used sleeps at once; a thread checks memory every 250 ms (was 2 s);
  an unused wake whose process connected under 0.6 s ago is left for the next pass, its
  loading stopped (`LITE_WAKE_GRACE_MS`; ending a just-connected process once aborted the
  browser with "failed to receive credentials"). Six switches 0.15 s apart, awake tabs
  every 0.25 s: grace 0: at most 3; grace 0.6 s: 7, 6, 4, 2, 1; prod3: 7, 7, 7, 6, 4, 2, 1.
  400 rounds, seed 1 (before the grace): 0 browser crashes, 0 kernel kills, unit median
  1288 MB (prod3 150 rounds: 1256); seed 2, final build: 0 browser crashes, 0 kernel
  kills, 0 hangs, unit median 1298 MB, awake at most 7 (prod3 6; agent-used tabs stay
  awake). Cost: `tab N` to a
  tab that was put back to sleep reloads it: median switch 0.55-0.58 s v 0.18 s (asleep
  switches 0.95 s v 1.0 s; there are more of them). After a stuck-page restart the old
  process's end can still be logged as a crash and the new page needs one retry (3 s).
- MemoryHigh (`LITE_MEM_HIGH_PCT=90`, 150 rounds): unit median 1179 MB, peak 1843 MB,
  switches 0.37 s v 0.31 s without, but the browser aborted once (WebKit "failed to
  receive credentials" while the kernel throttled the unit). Left off by default.
- Renderer: GSK `gl` v `vulkan` v `cairo` scroll the same (median 16-17 ms a frame, p95
  17-26 ms, 1 and 8 tabs); unit 1245/1228 MB (gl), 1234/1209 (vulkan), 1162/1198 (cairo);
  lite's own RSS 274 (gl) v 224 (vulkan). gl is the default (no Vulkan swapchain in the
  window path); WebKit's own page drawing is unchanged. Not reproduced on purpose.
- Cap: one heavy page alone (4 GB cap) peaked at 1430 MB (Google Earth web), 1287 MB
  (Figma community), 584 MB (Excalidraw), 466 MB (Photopea). 2048 MB stays the default
  (one heavy page plus sleeping tabs fits); `LITE_MEM_MAX_MB=3072` for people who keep
  two heavy web apps open.
- Stops drawing (fault 2): 30 sleep/wake cycles on shop searches with
  WEBKIT_ENABLE_DBUS_PROXY_LOGGING=1: 0 `drawn: false`, slowest 2.5 s; the only refused
  portal call is Realtime.MakeThreadHighPriorityWithPID (AccessDenied, answered at once,
  not a hang). Seed 1's 400 rounds: 2 `drawn: false` (3 s each). Seed 2's 400 rounds
  (before this fix) reproduced it: a woken Argos search tab drew nothing and answered no
  script for 3.5 min (5 `drawn: false`, 11 `look`s hung 40 s) until it was slept and
  woken again, which cured it. The cause inside WebKit is not known (no refused or
  unanswered portal call); lite now restarts such a tab itself (`LITE_STALL_RECOVER`:
  after a switch with no frame, and a 5 s watchdog for a page stuck in the shown tab;
  test_prod4_stall.py, a busy-looping page: prod3 1/4, prod4 4/4). Cost: a page that
  blocks its own main thread for 15 s while not loading is reloaded, losing its state
  unless it holds typing, a form result or sound.
- Names (fault 3): accents fold, but one control named exactly as typed (accents kept)
  wins ("Resume" v "Résumé"); name v shown text ignores zero-width characters and
  one-character faces ("X"). traps3: 45 right / 5 refused / 0 wrong (prod3 46/4/0; the
  change is T13a, `click 3` with a button named "3", now refused by fault E).
- Earlier tests changed on purpose: fix5 and fix6b "fails at once" (a name a shown
  control holds now waits the 5 s the guide promises, fault I); prod3_targets C2 (`click
  3` with a control named 3 is refused, fault E); prod3_session B2 "always" (a clean quit
  with LITE_RESTORE unset keeps no addresses, so a later start with `always` has none).
- Timer-redrawn controls (fault T): `find` sees t10's "Refresh me" 10 of 10 once it
  exists; `look URL` replies before a page's 700 ms timer first adds it. Documented
  (`wait TEXT`).

## Memory (prod3, fault A)

Measured with runs/r9u/prod3/out/memrun.py (60 loads over 8 tabs, a sample every 1 s).
The 2 GB cap was reached with few tabs awake. Two things filled it. (1) Old web
processes: WebKitGTK 2.54 keeps a tab's old web process after a cross-site load; the
leftover sweep kills one only when no tab is between pages, which under back-to-back
agent loads is rarely, so up to 9 leftovers sat in `main/` (prod2, seed 1). (2) Every
agent `fill` is a trusted `beforeinput` (execCommand), so it marked the tab "edited": the
tab was kept awake for ever and the next `look` opened a new tab (11 awake tabs). GPU
buffers show as shmem (up to 1.7 GB) and count in the unit; with `LITE_GPU=off` one tab
with 12 loads still reached the cap, so the GPU is not the main cause.
prod3: agent fills mark the tab `agent-filled`, not edited (look reuses it; at most
`LITE_AGENT_AWAKE` such hidden tabs stay awake). The pressure rule (hard figure =
memory.current - file + shmem, at 65 % of memory.max) starts the sweep and sleeps the
least recently shown hidden tab, one per 2 s pass, even agent-used, frozen or
form-answer tabs (no form is sent again on waking); tabs playing sound or holding a
person's typing only above 85 %; never the shown tab (`tabs --long` keep:
`slept-for-memory`). `look`/`open` steps wait for the sweep (up to 2 s) once memory is at
40 %. Cost: a woken tab reloads; a load can wait up to 2 s for the sweep.

## Session restore (prod3, fault B2)

`src/session.rs`. While lite runs, `PROFILE/session.json` (0600, written atomically,
only when the address list changes, checked every 2 s) holds the http/https/file tabs
(50 at most) and `"clean": false`; `quit` and closing the window write `"clean": true`.
After an unclean exit the next start reopens the tabs asleep behind the first tab (a
label in the window; nothing loads until chosen) and `tabs` gives `note:` and
`restored:`. litectl's autostart prints `note: lite was not running; started a new one;
...` first on standard output, then the profile, socket and log it used.

## Matching names (prod3, fault C)

`agent.js` `nameHits3`: names are compared after dropping invisible characters (zero
width, soft hyphen, BOM) and turning no-break spaces into spaces. An exact name wins only
if no other control has the same words once case and symbols are ignored ("+ Delete" v
"Delete", "log out" v "LOG-OUT" are refused as two). Else the controls with the same
words (`did:` says `not an exact match`); else the single control starting with the
name's words, refused if the rest holds a risk word (`RISK`: all, everything, account(s),
order(s), subscription(s), permanently, forever, data, purchase, payment...).
`click NAME` on a page with frames asks every frame first; the same name in the page and
a frame is refused. `click name:N` / `click '"N"'` = the control named N. The fix5-fix10
tests all still pass on prod3 (none asserted the loose rule that is now refused).

## Replies (prod3, faults D, E)

litectl runs itself as a child and exits 1 when the first line (after autostart notes)
is `error:` (one more process start). Off-page text (left of or above the page, 1x1
boxes) counts as hidden; text in the background colour is not detected (a limit).
`find` joins a short block only to blocks of the same item (not the body) with the same
visibility. The "click its menu first" hint is given only for hidden text inside a menu
(role menu/listbox, nav, details, or a box after an `aria-haspopup`/`aria-expanded`
opener). `if count`/`exists` count shown elements (`count --all CSS`: every match; query
replies give `count_shown`). `litectl help` (under 2,000 characters).

## Pages that stop drawing (prod1, problem 1)

On this machine (WebKitGTK 2.54.3, bubblewrap sandbox), once any web process of lite has
ended (a tab slept, closed or crashed), new web processes that load some heavy sites
(Sky Sports, eBay and Argos searches) stop drawing about a second after loading: no
animation frame ever runs and the window shows the page half drawn. Script, `read`,
`snapshot` and `eval` still work. It happens with no lite code at all (`out/wake_min.py`
in runs/r9u/prod1) and only goes away with WebKit's sandbox turned off
(`WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`), which lite does not do. Restarting lite
clears it until the next tab ends. Before prod1, `tab N` waited for a frame with no time
limit, so the reply never came (litectl gave up after its own timeout); prod1 answers
after `LITE_FRAME_WAIT_MS` with `drawn: false`, and the window shows a bar.

Cause (prod2, found in runs/r9u/prod2/out/diary.md): the sites ask for the list of
cameras on load. In the sandbox WebKit asks the desktop portal (`Camera.AccessCamera`).
WebKit writes the portal's sandbox id (`/.flatpak-info`, `instance-id`) once, for the
first web process, and gives that same id to every later one. When the first process ends
the portal no longer trusts the id and refuses every later request (`AccessDenied`).
WebKit's `DesktopPortalCamera::accessCamera` then waits for an answer that never comes, in
a loop on the page's main thread: rendering stops and a CPU core stays busy. prod2 turns
WebKit's media stream off (`LITE_PROD2`), so no page can ask. Lost: camera and microphone
in pages (WebRTC was already off). Other portal requests from later web processes are
still refused (WebKit's thread-priority request only, as far as seen). The stall bar and
`drawn: false` from prod1 stay as a safety net. Upstream description:
runs/r9u/prod2/out/upstream-report.md.

## History (prod1, problem 2)

`src/history.rs`. Top-level http and https pages that finish loading (address, title,
first and last visit, visit count) and the words of searches typed in the address bar.
Not recorded: other schemes, lite's own pages, failed loads, the in-between addresses of
redirects, reloads and tab wakes (same address as the tab's last recorded one), and
anything while `LITE_HISTORY=off`. At most 5,000 pages and 5,000 searches, none older
than 90 days; oldest dropped first. Written 2 s after a change and when lite closes, to
`PROFILE/history.json` through a temporary file, mode 0600 (owner only); never sent
anywhere. With `--ephemeral` it is kept in memory only. **Addresses are stored as they
are, nothing stripped: they can hold private data (search words, account numbers, one-off
sign-in tokens). Anyone who can read the profile folder as the owner can read them.**
Suggestions: every typed word must appear in the address, the title or the search words;
score = uses x recency weight (today 100, 1-3 days 80, 4-13 60, 14-30 40, older 20), doubled
when the typed text starts the site name or the search; ties go to the newer. Unit tests:
`cargo test history`. `litectl history [N] [--find WORDS] [--remove ADDRESS|WORDS] [--clear]`.
Test-only socket commands: `ui-type TEXT` (types into the address bar as a person would,
opening the suggestions), `ui-key Down|Up|Return|Escape` (a key in the address bar),
`ui-history [close]` (opens the History window, says how many rows), `ui-click back|forward`
(the window's Back/Forward buttons). They are not trusted key presses: real keyboard focus
and real typing are not tested by them.

## Scrolling (prod1, problem 3)

`runs/r9u/prod1/out/scroll.py` (lite and Chromium) and `plainscroll.py` (plain WebKitGTK,
no lite code) time animation frames while a script scrolls 30 px per frame for 6 s. In a
clean session lite = plain WebKit (lite's scripts, observers and filters cost nothing
measurable); WebKit is a little behind Chromium on heavy pages. Bad scrolling in a long
session comes from the tab group at its memory cap and swapping, and from pages that stop
drawing (above). GPU compositing stays on: with `LITE_GPU=off` an image-heavy page had
82% of frames over 33 ms. The wheel and touchpad path is not measured.
