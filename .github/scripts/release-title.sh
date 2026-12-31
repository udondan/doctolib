#!/usr/bin/env bash
# Prints a title for the release pull request that includes the planned
# versions, e.g. "chore: release doctolib 0.2.0, doctolib-core 0.1.2". Expects
# the pull request's body on stdin, which contains a "<component>: <version>"
# summary for each release, starting with doctolib.
#
# Release Please parses the title again when the pull request is merged. It
# must start with "chore: release <component> <version>". If there is more than
# one release, Release Please takes the versions from the body.
set -euo pipefail

first=()
rest=()
pattern='<summary>([A-Za-z0-9_.-]+): ([^<]+)</summary>'
while IFS= read -r line; do
	if [[ $line =~ $pattern ]]; then
		name=${BASH_REMATCH[1]}
		version=${BASH_REMATCH[2]}
		case $name in
		doctolib) first+=("$name $version") ;;
		*) rest+=("$name $version") ;;
		esac
	fi
done

parts=("${first[@]}" "${rest[@]}")
if [[ ${#parts[@]} -eq 0 ]]; then
	echo "no release in the body" >&2
	exit 1
fi
title="chore: release ${parts[0]}"
for part in "${parts[@]:1}"; do
	title+=", $part"
done
echo "$title"
