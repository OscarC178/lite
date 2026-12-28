# Lite

A small, low-memory web browser for Linux and macOS (in progress), built in Rust on top of WebKit: WebKitGTK 6 on Linux, Apple's `WKWebView` on macOS.

People use Lite through a clean obsidian desktop window. AI agents drive it through one command, `litectl`, which returns plain text instead of raw DOM dumps.

![Lite in action](docs/lite-demo.gif)

Watch the clip: [docs/lite-demo.mp4](docs/lite-demo.mp4)

## Why Lite

- **Low memory.** Built on a 7.5 GB RAM laptop. Hidden tabs freeze, then sleep. On Linux the browser runs under a hard 2 GB memory cap and 512 MB swap limit via systemd cgroups.
- **No bloat, no telemetry.** No forced AI chat sidebar, no account, no sync, no background tracking. History, bookmarks, and settings stay in local files on your machine.
- **Fast for AI agents.** One `litectl` call reads, clicks, fills forms, uploads images/videos, or runs multi-step scripts with built-in `--confirm` safety gates and block-list isolation.
- **Usable every day.** Obsidian toolbar and tab pills, Action Search Bar home page, bookmarks, split view, Incognito mode, local HTML/image/video playback, and 30-day agent sign-in leases.

## Benchmarks (M1, 15 tabs / live AI tasks)

| Metric | Lite | Headless / Headed Chromium |
|---|---|---|
| RAM at 15 tabs | **513 MB** | 2,270 MB (77% less) |
| Scripted 12-task loop (`--fast`) | **7.82 s** (`12/12`) | — |
| Live AI in-browser loop (10 tasks) | **11.5 s** | Fastest of tested browsers |

Earlier held-out race logs and methodology live in [cloud/RACE-RESULTS-4.md](cloud/RACE-RESULTS-4.md) and [docs/LEDGER.md](docs/LEDGER.md).

## What works today

| Area | State |
|---|---|
| Daily browsing | Obsidian UI, shrinking tab pills, Action Search Bar Home, DuckDuckGo search, bookmarks (`Ctrl+D` + auto/new-tab/hidden bar), right-click Back history menu, `⋮` menu, `Ctrl+H` history, zoom, mute, downloads |
| Split view & Incognito | Side-by-side split view (`Ctrl+Shift+S`, default `x.com` + `claude.ai`) and ephemeral Incognito windows (`Ctrl+Shift+N`) |
| Local files & media | Paste `/path/to/file`, `~/...`, or use `Ctrl+O` / `⋮ → Open file…` for HTML, PNG, PDF, and local MP4/audio (served via a lazy token-gated loopback stream with `Range` seeking and `aarch64` `avdec_h264` fallback) |
| Agent control | `look`, `click`, `fill` (`--file`, `--literal`), `upload` (images & video up to 50 MB, auto-targets hidden `<input type="file">`), `form`, `steps`, `find`, `read`, `shot`, `tabs`, `mem`, `net`, `--fast` |
| Multi-agent isolation | Each agent session sees only its own tabs (`LITE_SESSION=name`), with honest refusals for hidden, covered, or ambiguous targets |
| Auth & safety | `--confirm` gates for destructive/posting actions, block list for sensitive sites (`src/blocked.json`), separate signed-in store with **30-day leases**, auto-renew toggle, `+3d` extend, and two-click Delete (keeps `accounts.google.com` OAuth alive across tab closes while keeping `mail.google.com` blocked) |
| Playbooks | 14 built-in agent recipes (`litectl playbook NAME`), including cookie banners, multi-step forms, frames, and posting to `x` |
| Crash recovery | Crashed pages report cleanly, crash overlays reset on navigation, and tabs restore across restarts |
| Linux | Daily driver on Arch Linux `aarch64` (Apple Silicon); also builds and passes checks on Ubuntu 24.04 `x86_64` ([cloud/README.md](cloud/README.md)) |
| macOS | Builds on GitHub's Mac runner; native `WKWebView` / `WKWebExtension` parity tracked in [cloud/MAC.md](cloud/MAC.md) and [#16](https://github.com/OscarC178/lite/issues/16) |

## What does not work yet

- **Camera, microphone, and Chrome MV3 extensions** on Linux WebKitGTK (see [#22](https://github.com/OscarC178/lite/issues/22) and [#23](https://github.com/OscarC178/lite/issues/23) for the lightweight plugin system, built-in Anti-Slop, 1Password CLI autofill, and macOS `WKWebExtension` plan).
- **4+ concurrent agents on heavy sites** can hit the 2 GB memory cap and reload tabs.
- **macOS** still lacks tab freezing and a hard memory limit ([cloud/MAC.md](cloud/MAC.md)).
- **No pre-built packages yet** — build from source below.

## Quick start

Linux needs Rust, GTK 4, and WebKitGTK 6.0. On Ubuntu 24.04, run `cloud/setup.sh`.

```bash
cargo build --release
./run.sh https://example.org                     # launch desktop window (systemd + Wayland)
target/release/litectl look https://example.org  # drive from an AI agent
```

On macOS 14+:

```bash
brew install gtk4 pkgconf
cargo build --release
target/release/litectl look https://example.org
```

## Agent examples

```bash
litectl look URL --for "price"
litectl look URL 'click Club' 'click Boathouse'
litectl form URL 'Full name=Ada Lee' 'Terms=on' --next Next --submit Send --confirm
litectl steps 'open URL' 'if text Accept cookies: click Reject all' 'read --article'
litectl playbook x
```

Full agent reference: [AGENTS.md](AGENTS.md).

## Roadmap & issues

Planned work is tracked in [GitHub Issues](https://github.com/OscarC178/lite/issues):

- Plugin system (`~/.config/lite/plugins/`) + built-in Anti-Slop filter ([#22](https://github.com/OscarC178/lite/issues/22))
- 1Password CLI autofill on Linux & macOS `WKWebExtension` for 1Password / Coupert ([#23](https://github.com/OscarC178/lite/issues/23))
- Auto-reject cookie banners & annoyance killer ([#24](https://github.com/OscarC178/lite/issues/24))
- Distraction-free Reader Mode ([#25](https://github.com/OscarC178/lite/issues/25))
- Workspaces & Multi-Account Containers ([#26](https://github.com/OscarC178/lite/issues/26))
- Global Command Palette `Ctrl+K` ([#27](https://github.com/OscarC178/lite/issues/27))
- Vertical sidebar tabs & Compact Mode ([#28](https://github.com/OscarC178/lite/issues/28))
- Per-site Boosts (custom CSS/JS) & User-Agent switcher ([#29](https://github.com/OscarC178/lite/issues/29))

## Repository layout

| Path | Purpose |
|---|---|
| `src/` | Browser window, tabs, local media server, sign-in leases, and `litectl` CLI |
| `run.sh` | Launches Lite under a systemd user unit with memory/swap caps |
| `AGENTS.md` | Concise reference guide written for AI agents |
| `CONTRIBUTING.md` | Build, test, and pull request hygiene rules |
| `DEVELOPING.md` | Feature flags and build-by-build notes |
| `playbooks/` | Built-in task recipes printed by `litectl playbook NAME` |
| `checks/`, `tests/` | Unit tests and hidden-sway integration checks |
| `cloud/` | Ubuntu container kit, macOS notes, and benchmark results |
| `docs/` | Engineering ledger, demo media, and handover notes |

## Status & licence

Personal open-source project built almost entirely with AI coding agents under one person's direction. Used daily on Linux `aarch64`. Expect rough edges.

[MIT](LICENSE)
