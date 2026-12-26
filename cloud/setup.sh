#!/usr/bin/env bash
# cloud/setup.sh - make a fresh Ubuntu 24.04 cloud container able to build and test lite.
# Safe to run again: every step checks or is idempotent. Needs root (cloud sessions are).
# Measured on Ubuntu 24.04.5 x86_64, 4 cores, 15 GB: packages 15 s, clean release build
# 1 min 39 s, cargo test 1 min 7 s. Then: cloud/run-headless.sh (see cloud/README.md).
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"

if ! command -v apt-get >/dev/null || [ "$(id -u)" != 0 ]; then
  echo "setup.sh: this is for a root Ubuntu container (apt-get, uid 0); not run here" >&2
  exit 1
fi
export DEBIAN_FRONTEND=noninteractive

# 1. Packages.
#    build:  libgtk-4-dev (4.14.5), libwebkitgtk-6.0-dev (2.52.6 from noble-updates; the
#            crate asks for the 2.50 API, so no source change is needed), pkg-config,
#            build-essential
#    run:    sway (1.9) as the headless Wayland screen; util-linux (unshare, used by
#            cloud/shim/systemd-run) is already in the image
#    --no-install-recommends keeps it to about 250 packages; WebKit's sandbox helpers
#    (bubblewrap, xdg-dbus-proxy) are hard dependencies and still come.
pkgs=(libgtk-4-dev libwebkitgtk-6.0-dev pkg-config build-essential sway)
missing=()
for p in "${pkgs[@]}"; do
  dpkg -s "$p" >/dev/null 2>&1 || missing+=("$p")
done
if [ ${#missing[@]} -gt 0 ]; then
  apt-get update -q
  apt-get install -y -q --no-install-recommends "${missing[@]}"
fi

# 2. Rust (stable). The cloud image already has rustup and cargo in /root/.cargo/bin;
#    elsewhere Ubuntu's own rustup package fetches the toolchain from static.rust-lang.org.
export PATH="$HOME/.cargo/bin:$PATH"
if ! command -v cargo >/dev/null; then
  apt-get install -y -q --no-install-recommends rustup
  rustup default stable
fi

# 3. Build both programs (target/release/lite and litectl) and run the unit tests.
cd "$here"
cargo build --release
if [ "${LITE_SETUP_TESTS:-on}" != off ]; then
  cargo test
fi
echo "setup.sh: done. Next: cloud/run-headless.sh -- target/release/litectl look URL"
