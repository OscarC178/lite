# Lite

A small, low-memory web browser for Linux (and, in progress, macOS) that people use through
its window and AI agents use through one command, `litectl`.

It is not Chromium. It is a Rust app of about 25 source files on top of WebKit: WebKitGTK 6
on Linux, Apple's WKWebView on the Mac.

![Lite in action](docs/lite-demo.gif)

The same clip as a video: [docs/lite-demo.mp4](docs/lite-demo.mp4).

## Why

- **Low memory.** Built on a laptop with 7.5 GB of RAM. Hidden tabs are frozen, then put to
  sleep. The whole browser runs under a hard 2 GB memory limit and a 512 MB swap limit.
- **No tracking.** No account, no sync, no telemetry. History and searches stay in one file
  on your machine and can be switched off.
- **Agents are first-class users.** An agent reads a page, clicks, fills a form or runs a
  short list of steps in one command that returns plain text, not a pile of page code.
- **Usable by a person.** Tabs, address bar with DuckDuckGo search, history, downloads, zoom.

## What works so far

| Area | State |
|---|---|
| Browsing by hand | Tabs, address bar (search or address), history page, downloads, zoom, mute, keyboard shortcuts |
| Driving by agent | `look`, `click`, `fill`, `form`, `steps`, `find`, `read`, `shot`, `tabs`, `mem`, `net` and more: see [AGENTS.md](AGENTS.md) |
| Several agents at once | Each agent gets its own session and sees only its own tabs (`LITE_SESSION=name`) |
| 1Password sign-in | `litectl login` fills a sign-in form from a 1Password item through the 1Password command-line tool. Off unless you point `LITE_OP_BIN` at it; https pages whose address matches the item only; the form is never sent and the password never appears in a reply or log. So far tested with a stand-in program, not a real vault |
| Honest replies | A click on a hidden, covered or ambiguous target is refused and says why; nothing is reported as done unless it was |
| Recipes for agents | 14 short playbooks for cookie banners, many-step forms, long lists, frames and so on: [playbooks/](playbooks) |
| Memory control | Tab freezing and sleeping, 2 GB limit, 512 MB swap limit, per-tab memory figures (Linux) |
| Crash handling | A crashed page is reported to the agent that owned it; tabs are restored after a restart |
| Linux | Arch Linux on aarch64 is the daily machine. Also builds and passes its checks on Ubuntu 24.04 x86_64 in a container: [cloud/README.md](cloud/README.md) |
| macOS | Builds and runs on GitHub's Mac runner; never yet tried on a Mac someone sits at: [cloud/MAC.md](cloud/MAC.md) |

## What does not work yet

- Camera, microphone and Chrome extensions: not supported.
- With four or more agents on heavy sites the browser can reach its memory limit, and pages
  get reloaded.
- Mac: no tab freezing and no hard memory limit; several fixes are type-checked only. The list
  is in [cloud/MAC.md](cloud/MAC.md).
- Scrolling by hand has not been measured against Chromium with a real mouse wheel.
- No packaged release. You build it from source.

## Build and run

Linux needs Rust, GTK 4 and WebKitGTK 6.0. On Ubuntu 24.04, `cloud/setup.sh` installs them.

```
cargo build --release
./run.sh https://example.org                          # open the window (needs systemd and Wayland)
target/release/litectl look https://example.org       # or let an agent start it and read a page
```

On macOS 14 or later:

```
brew install gtk4 pkgconf
cargo build --release
target/release/litectl look https://example.org
```

## How an agent uses it

```
litectl look URL --for "price"                        # read a page, only the parts that match
litectl look URL 'click Club' 'click Boathouse'       # act, then read
litectl form URL 'Full name=Ada Lee' 'Terms=on' --next Next --submit Send
litectl steps 'open URL' 'if text Accept cookies: click Reject all' 'read --article'
```

The full guide is [AGENTS.md](AGENTS.md). It is written to be handed to the agent as it is.

## How it was tested

- Builder checks: `checks/test_*.py`, about 40 files, run against a real browser.
- Blind "try to break it" runs by a separate agent that never saw the source.
- Races against Vercel's agent-browser and Puppeteer on the same tasks:
  [cloud/RACE-RESULTS-4.md](cloud/RACE-RESULTS-4.md). In the latest round Lite did the eight
  held-out tasks in 24 to 48 commands against 139 for agent-browser, but spent more time
  inside each command.
- Everything tried, and whether it worked: [docs/LEDGER.md](docs/LEDGER.md) (267 entries).
- A running summary with charts: <https://claude.ai/artifact/QrEXzKWgoxQn1To8ghxe36>

## Where things are

| Path | What |
|---|---|
| `src/` | The browser and `litectl` |
| `run.sh` | Starts the browser as a systemd user unit with the memory limits |
| `AGENTS.md` | The guide agents read |
| `DEVELOPING.md` | Every on/off switch, build by build |
| `playbooks/` | Short recipes `litectl playbook NAME` prints |
| `tests/`, `checks/` | Unit helpers and the check scripts |
| `cloud/` | Ubuntu container kit, Mac kit, race tasks and results |
| `docs/` | The ledger, the demo clip and the hand-over note for whoever picks this up next |
| `bench/`, `research/` | Measuring scripts and early notes |

## Status

A personal project, built almost entirely by AI agents under one person's direction. It is
used daily on one laptop. Expect rough edges.

## Licence

[MIT](LICENSE).
