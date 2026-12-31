#!/bin/sh
# Measures the workspace's test coverage in the pre-push hook's Linux
# container, using the current stable toolchain like CI. Writes
# target/lcov.info.
set -eu

# The sign-in window needs WebKitGTK, and its tests a virtual screen. The volume
# for cargo also keeps the downloaded packages.
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
mkdir -p /usr/local/cargo/apt/partial
apt-get install -qq -y --no-install-recommends \
	-o Dir::Cache::archives=/usr/local/cargo/apt \
	libwebkit2gtk-4.1-dev xvfb >/dev/null

rustup update stable >/dev/null 2>&1
rustup default stable >/dev/null
rustup component add llvm-tools-preview >/dev/null 2>&1
if ! cargo llvm-cov --version >/dev/null 2>&1; then
	cargo install cargo-llvm-cov --locked --quiet
fi
# Test binaries from earlier builds would add outdated line counts to the
# report, so start with a clean build.
cargo llvm-cov clean --workspace
cargo llvm-cov --workspace --features doctolib/window --lcov --output-path target/lcov.info --quiet
