#!/usr/bin/env bash
# Creates links in the repository's hooks directory, which all worktrees share.
# They point to the scripts in the main checkout.
set -euo pipefail

hooks="$(git rev-parse --path-format=absolute --git-common-dir)/hooks"
mkdir -p "$hooks"
for hook in pre-commit pre-push; do
	if [[ -e $hooks/$hook && ! -L $hooks/$hook ]]; then
		echo "$hooks/$hook exists and isn't a link: move it out of the way first" >&2
		exit 1
	fi
	ln -sf "../../.githooks/$hook" "$hooks/$hook"
	echo "installed $hooks/$hook"
done
