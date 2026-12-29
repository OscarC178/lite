# Contributing to Lite

Thanks for checking out Lite. The project stays small on purpose — minimal dependencies, low RAM, honest agent replies, and strict boundaries between human browsing and agent sessions.

## Prerequisites

- **Linux:** Rust (stable), GTK 4 (`gtk4`), WebKitGTK 6.0 (`webkitgtk-6.0`), Python 3 (for integration checks), and `sway` (for isolated headless display tests). On Ubuntu 24.04, `cloud/setup.sh` installs build dependencies.
- **macOS:** Rust (stable), `brew install gtk4 pkgconf` (see [cloud/MAC.md](cloud/MAC.md)).

## Building and testing

```bash
# Unit tests (no display required)
cargo test --release -j2

# Release build
cargo build --release -j2
```

Run integration checks against an **isolated headless `sway` display**, never a live desktop session:

```bash
python3 checks/test_local_files.py
python3 checks/test_prod5_errors.py /tmp/p5err.json
python3 checks/test_popup.py
python3 checks/test_profile.py
python3 checks/test_social_upload.py
```

## Guidelines

1. **Test first.** For bug fixes, include a test that fails before the fix and passes after.
2. **Keep dependencies tiny.** Prefer standard library or existing GTK/GLib/WebKit helpers over new crates.
3. **Protect security boundaries.** Never weaken agent `file:` restrictions, the `signed.rs` block list, the WebKitGTK `bwrap` sandbox, or `--confirm` gates.
4. **Public-repo hygiene.** Never commit real personal names, hardcoded home directory paths (like `/home/username`), API tokens, or credentials. Compute test paths relative to `__file__` or `tempfile`.
5. **Plain English.** Keep docs, errors, and commit messages short and clear.

## Reviews

Pull requests use [`.coderabbit.yaml`](.coderabbit.yaml) rules tuned for Rust, GTK 4, and WebKitGTK security. Because the repository is still under 10 stars, automatic PR reviews may be paused — comment `@coderabbitai full review` on a PR to run one manually.

Before merging any PR, address every CodeRabbit finding (push a fix or reply explaining why it is declined) and wait for CodeRabbit to re-review the fix commits so new flaws are caught before hitting `main`.
