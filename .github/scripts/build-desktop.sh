#!/usr/bin/env bash
# Builds doctolib with the sign-in window for Linux desktops. WebKitGTK can't be
# linked statically, so this runs in the oldest supported distribution: a newer
# one's glibc would be missing on older systems.
# Usage: build-desktop.sh <target, e.g. x86_64-unknown-linux-gnu>
set -euo pipefail

target=$1
image=ubuntu:22.04@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f

docker run --rm -v "$PWD:/src" -w /src -e TARGET="$target" -e OWNER="$(id -u):$(id -g)" "$image" bash -euo pipefail -c '
  export DEBIAN_FRONTEND=noninteractive
  echo "Acquire::Retries \"5\";" >/etc/apt/apt.conf.d/retries
  # Without this option, a failed download is only a warning.
  apt-get update -qq --error-on=any
  apt-get install -qq -y --no-install-recommends build-essential ca-certificates cmake curl libwebkit2gtk-4.1-dev pkg-config >/dev/null
  curl --proto "=https" --tlsv1.2 --retry 5 --retry-all-errors --connect-timeout 20 --max-time 60 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal >/dev/null
  . "$HOME/.cargo/env"
  rustc --version
  cargo build --release --locked -p doctolib --features window --target "$TARGET"
  chown -R "$OWNER" target
'
