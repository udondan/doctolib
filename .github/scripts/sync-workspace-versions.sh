#!/usr/bin/env bash
# Copies the library crate's version to its requirement in the root
# [workspace.dependencies] and updates Cargo.lock. Release Please only bumps
# the versions in the crate manifests, and the build fails if the requirement
# no longer matches.
set -euo pipefail

crate=doctolib-core
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "crates/$crate/Cargo.toml" | head -n1)
if [[ -z $version ]]; then
	echo "::error::No version in crates/$crate/Cargo.toml"
	exit 1
fi
sed -i.bak -E "s|^($crate = \{ path = \"crates/$crate\", version = \")[^\"]*\"|\1$version\"|" Cargo.toml
rm Cargo.toml.bak
grep -q "^$crate = { path = \"crates/$crate\", version = \"$version\" }" Cargo.toml || {
	echo "::error::Could not set the requirement of $crate in Cargo.toml"
	exit 1
}

cargo update --workspace
