# Agent browser on WebKitGTK + Rust: checked findings

I reopened most of the design-critical sources and ran no tests. "Measured" means by the source's authors.

**Corrections to the findings**
- **Web Extensions:** 2.52 added an initial API, but in 2.54 it is compiled only with experimental features, which default to off ([build file](https://raw.githubusercontent.com/WebKit/WebKit/webkitglib/2.54/Source/cmake/OptionsGTK.cmake)). Arch's [2.54.5 recipe](https://gitlab.archlinux.org/archlinux/packaging/packages/webkitgtk-6.0/-/raw/main/PKGBUILD) does not appear to enable them.
- **Freezing alone saves little:** five busy Chrome tabs went from 1.70 to 1.55 GB ([agent-browser](https://raw.githubusercontent.com/vercel-labs/agent-browser/main/docs/content/docs/commands.mdx)). Savings must come from reclaim or discard.
- **Missed prior art:** [vibesurfer](https://github.com/frane/vibesurfer) is already a Rust, WebKitGTK 6 browser for agents (Apache-2.0). Study or trial it before building.

## 1. Tools

| Tool | What makes it good, and how | Copy | Avoid |
|---|---|---|---|
| Playwright | Ref is [stored on the element](https://raw.githubusercontent.com/microsoft/playwright/main/packages/injected/src/ariaSnapshot.ts); [diffs up to 4,000 characters](https://raw.githubusercontent.com/microsoft/playwright/main/packages/playwright-core/src/tools/backend/response.ts) | Walker, revisions, [pre-click checks](https://playwright.dev/docs/actionability) | [500 ms settle, sometimes twice](https://raw.githubusercontent.com/microsoft/playwright/main/packages/playwright-core/src/tools/backend/utils.ts); new ref when a label changes |
| agent-browser | [Same node, else one unique role+name match, else refuse](https://raw.githubusercontent.com/vercel-labs/agent-browser/main/docs/content/docs/snapshots.mdx); `--observe` returns the change with the action | Recovery rules, observe, batch | Batch continuing after errors by default |
| browser-use | [80 ms quiet, 800 ms cap](https://raw.githubusercontent.com/browser-use/browser-use/main/browser_use/ax.py); requests older than 1.5 s ignored | Event-based wait | Reading speed claims into these settings |
| Chrome DevTools MCP | [Summary first, heavy data as files, errors that suggest a fix](https://raw.githubusercontent.com/ChromeDevTools/chrome-devtools-mcp/main/docs/design-principles.md) | Debug output style | Uncapped snapshots: one reached [562,941 characters](https://blog.logrocket.com/mcps-chrome-safari-firefox/) |
| vibesurfer | State token checked on every write; native input | Token check, private display for input | Trusting its "half of Playwright MCP" figure; self-reported |
| Stagehand | [Replays known actions without a model call](https://www.browserbase.com/blog/stagehand-caching) (not rechecked) | Saved flows | Replaying on ambiguous matches |

[One matched test](https://raw.githubusercontent.com/browser-use/browser-harness/main/README.md), run by vendor browser-use over 100 tasks with one run each, found no clear success difference. Fewer tokens did not mean faster:

| Tool | Median input tokens | Median time |
|---|---|---|
| agent-browser | 3.3M | 11.2 min |
| Playwright MCP | 4.4M | 8.3 min |

## 2. Does AI do well with a reader page?

**For reading articles, yes. For clicking, no.**

- Mozilla Readability [removes inputs, textareas, selects and buttons](https://raw.githubusercontent.com/mozilla/readability/main/Readability.js), so the controls are gone.
- Extraction is uneven. Readability scored F1 0.674 overall. The better Trafilatura scored 0.791 overall, but only 0.575 on forums and 0.550 on listings ([WCXB](https://arxiv.org/html/2605.21097v1)).
- For choosing the next click, a markdown view scored 46.2% against 73.1% for a trimmed DOM, though on only 52 static snapshots ([D2Snap](https://arxiv.org/html/2508.04412)).
- Stripped text does suit search: F1 0.77 in 50 s, against 0.67 in 291 s for live browsing. That system also had indexing and direct cart functions, so format alone is not the cause ([study](https://arxiv.org/html/2511.23281v1)).
- For acting, refs beat coordinates. Switching to coordinates cut success by 0.147 and 0.280 on two models ([abstract only](https://neurips.cc/virtual/2026/158008)).
- Strong models can do better with full HTML: gpt-5.1 scored 73.3% against 55.8% with the tree, at about eight times the tokens. A small model did worse ([paper](https://arxiv.org/html/2604.01535)).

**Decision:** `read` for content, `snapshot` for acting, `html @e12` to expand one part, screenshots for visual gaps.

## 3. Recommended CLI

**Design:** a small Rust CLI talks to an owner-only Unix socket inside the browser. No separate daemon.

| Group | Commands |
|---|---|
| Tabs | `open`, `tabs`, `tab`, `back`, `close` |
| See | `snapshot [--full]`, `read`, `find "text"`, `html @e`, `shot [--marks] [@e]` |
| Act | `click`, `fill`, `select`, `press`, `scroll`, `upload`, `wait` |
| Chain | `batch` (stdin, stops on error), `flow save/run` |
| Debug | `console --errors --since last`, `net --failed`, `net show ID --body-file`, `css @e --why color`, `eval`, `perf` |
| Login | `login fill` (returns success or failure only) |

**Default reply to every action** (illustrative; `--json` gives the same fields):
```
ok click @e12 | r8 | settled: quiet 140ms
+ e41 dialog "Cookies"
~ e12 button "Add" -> "Added"
console: 1 new error (#14) | net: 1 failed (#33)
full: /run/user/1000/<app>/t3-r8.txt
```

**Rules**
- Never reuse ref numbers. Keep the ref when only the label changes.
- Every error has a code and a next command: `stale_document`, `ambiguous`, `covered_by @e41`, `tab_unloaded`.
- Cap all output and say what was omitted.
- `--pace fast|human` changes input timing only, never the safety checks. It does not promise to defeat bot detection.

## 4. WebKitGTK feasibility

**Works**
- [`evaluate_javascript`](https://webkitgtk.org/reference/webkitgtk/stable/method.WebView.evaluate_javascript.html) runs our code in an isolated world, main frame only. Iframes need separate handling.
- To stop page scripts but keep ours, use [`enable-javascript-markup=false`](https://webkitgtk.org/reference/webkitgtk/stable/property.Settings.enable-javascript-markup.html). The docs say `enable-javascript=false` makes our calls do nothing. The [source looks looser](https://raw.githubusercontent.com/WebKit/WebKit/webkitglib/2.54/Source/WebCore/bindings/js/ScriptController.cpp), but do not rely on it.
- [Session state](https://raw.githubusercontent.com/WebKit/WebKit/webkitglib/2.54/Source/WebKit/UIProcess/API/glib/WebKitWebViewSessionState.cpp) saves history, scroll, zoom and document state, and a [tab's process can be killed](https://webkitgtk.org/reference/webkitgtk/stable/method.WebView.terminate_web_process.html). Restoring is a reload.
- [Memory-pressure defaults](https://raw.githubusercontent.com/WebKit/WebKit/webkitglib/2.54/Source/WebKit/UIProcess/API/glib/WebKitMemoryPressureSettings.cpp) are loose (up to a 3 GB limit, 30 s poll) but can be tightened.
- Strict trimming [already drops decoded images](https://raw.githubusercontent.com/WebKit/WebKit/webkitglib/2.54/Source/WebCore/page/MemoryRelease.cpp). Lowering hidden-tab image quality probably adds little.

**Blockers**
- **Suspend is missing.** It is [`notImplemented()` in 2.54](https://raw.githubusercontent.com/WebKit/WebKit/webkitglib/2.54/Source/WebKit/UIProcess/glib/WebProcessProxyGLib.cpp), because frozen processes [leaked after crashes](https://bugs.webkit.org/show_bug.cgi?id=280631). Our freezer needs a supervisor that cleans up.
- **Process IDs may be wrong.** WebKit tracked the [sandbox wrapper's PID](https://bugs.webkit.org/show_bug.cgi?id=262794), not the page's. Check this on 2.54.
- **Trusted clicks on Wayland are awkward.** vibesurfer uses a private Xvfb display, or a portal needing consent; otherwise [clicks are untrusted JavaScript](https://raw.githubusercontent.com/frane/vibesurfer/HEAD/docs/known-issues.md). Prototype this early.
- **Console capture needs extra work.** The signal lives in a [web process extension](https://raw.githubusercontent.com/WebKit/WebKit/webkitglib/2.54/Source/WebKit/WebProcess/InjectedBundle/API/glib/WebKitWebPage.cpp). I found `webkit6` on crates.io but no 6.0 extension crate, so expect a small C or FFI part.
- **WebDriver BiDi is off by default** and has no network module in 2.54.
- **The inspector allows one client.** Its HTTP server [checks Host and Origin](https://raw.githubusercontent.com/WebKit/WebKit/webkitglib/2.54/Source/WebKit/UIProcess/Inspector/glib/RemoteInspectorHTTPServer.cpp), with no token seen. Use it in debug mode only, on 127.0.0.1.

**500 MB for 15 tabs**

That is about 33 MB per tab including the shell, so most tabs must be discarded. Suggested starting tiers:
1. **Live:** 1-3 tabs.
2. **Frozen and reclaimed:** a few, using [`memory.reclaim`](https://docs.kernel.org/admin-guide/cgroup-v2.html). Count the compressed RAM too.
3. **Discarded:** the rest. Keep session state, a thumbnail and extracted text on disk, so agents can read them without waking the tab.

Also count idle cached processes: they [last 5 minutes](https://raw.githubusercontent.com/WebKit/WebKit/webkitglib/2.54/Source/WebKit/UIProcess/WebProcessCache.cpp), with a capacity of RAM / 256 MB. Require 2.54.2 or later for its [memory fixes](https://linuxsecurity.com/advisories/fedora/fedora-45-webkitgtk-2026-e5dca6eef4).

## 5. Tab ranking and 1Password

**Formula (our proposal, untested)**

`discard score = MB freed x (1 - P(return)) / reload cost`

`P(return) = sigmoid(a - b·ln(1 + minutes hidden) + c·ln(1 + activations) + d·domain revisit rate)`

- **Never discard:** visible, playing or capturing media, unsaved form input, or attached to an agent. Treat pinned tabs as protected by default.
- **Trigger:** the memory budget, not a timer. Chrome waits [2-6 hours](https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/performance_manager/policies/memory_saver_mode_policy.cc), too slow for this target.
- **Tune:** log tabs reopened within 5 minutes and compare with plain least-recently-used.
- **Skip AI at first:** a trained model reached only about [0.7 AUROC](https://arxiv.org/html/2502.10526) on tab return.

**1Password options**

| Option | Verdict |
|---|---|
| Official extension | Blocked on stock WebKitGTK. 1Password also requires [installation from the Chrome or Firefox store](https://support.1password.com/additional-browsers/) |
| `op` CLI helper | **Start here.** Approval lasts [10 idle minutes, 12 hours at most](https://www.1password.dev/cli/app-integration-security). On Linux it is tied to a terminal session, so a GUI app probably needs one persistent pseudo-terminal |
| Desktop-app SDK | Better later: [approval per process](https://www.1password.dev/sdks/desktop-app-integrations). Official SDKs are [Go, JavaScript and Python](https://www.1password.dev/sdks). Avoid the unofficial Rust crate for secrets |

Match the exact origin, fill from the shell, and redact values from snapshots, logs and screenshots. The agent never receives the secret.

## 6. Not verified

- Any WebKitGTK memory, restore-time or command-latency figure. 500 MB is unproven.
- Whether form text survives discard and restore.
- Whether `enable-javascript-markup` takes effect on reload.
- Whether each tab gets its own process and can be placed in its own cgroup.
- vibesurfer's claims, code quality and memory use.
- 1Password's Claude integration details; the page I tried gave nothing usable.
- Not reopened: Set-of-marks, SeeAct, WebVoyager, HtmlRAG, Firefox TabUnloader, Android reclaim and Stagehand figures.
- Servo, Ladybird or a custom engine: the findings do not assess these, so this report neither supports nor rules them out.
