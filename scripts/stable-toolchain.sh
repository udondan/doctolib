#!/usr/bin/env bash
# If rustup is available, runs a command with its latest stable toolchain first
# in PATH, like CI. Packaged toolchains such as Homebrew's may be older and
# lack new lints. `rustup run` alone doesn't change PATH, so cargo would still
# use the packaged versions of clippy and rustfmt.
set -euo pipefail

if command -v rustup >/dev/null; then
	PATH="$(dirname "$(rustup which --toolchain stable cargo)"):$PATH"
	export PATH
fi

exec "$@"
