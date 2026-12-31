#!/usr/bin/env bash
# Checks that the Docker image can sign in and stay signed in, using a local
# server that stands in for Doctolib. Usage: test-image.sh IMAGE
set -euo pipefail

image=$1
here=$(cd "$(dirname "$0")" && pwd)
name=doctolib-image-test-$$
files=$(mktemp -d)

clean_up() {
	docker rm -f "$name" "$name-server" >/dev/null 2>&1 || true
	docker volume rm "$name" >/dev/null 2>&1 || true
	rm -rf "$files"
}
trap clean_up EXIT

fail() {
	echo "$1" >&2
	docker logs "$name" >&2 || true
	exit 1
}

# Runs doctolib in the container and compares its output with a pattern.
expect() {
	local pattern=$1 output
	shift
	output=$(docker exec "$name" doctolib -o json --lang en "$@" 2>&1 || true)
	grep -q -- "$pattern" <<<"$output" || fail "doctolib $*: expected $pattern, got: $output"
	echo "ok: doctolib $*"
}

echo a@example.org >"$files/email"
echo "made up" >"$files/password"
echo "agent_login = true" >"$files/config.toml"
chmod 755 "$files"
chmod 644 "$files"/*

docker run -d --name "$name-server" -v "$here/sign-in-server.py:/server.py:ro" \
	python:3-alpine python /server.py >/dev/null
# The default command is the MCP server, which runs as long as stdin is open.
docker run -d -i --name "$name" --network "container:$name-server" \
	-v "$name:/state" -v "$files:/run/secrets:ro" \
	-e DOCTOLIB_BASE_URL=http://127.0.0.1:8080 \
	-e DOCTOLIB_CONFIG=/run/secrets/config.toml \
	-e DOCTOLIB_EMAIL_FILE=/run/secrets/email \
	-e DOCTOLIB_PASSWORD_FILE=/run/secrets/password \
	-e DOCTOLIB_SESSION_FILE=/state/session/session.json \
	"$image" >/dev/null

expect code_required appointments
expect '"signed_in": true' login --code 123456
expect '"confirmed": \[\]' appointments
mode=$(docker exec "$name" stat -c '%a %u' /state/session/session.json)
[[ $mode == "600 10001" ]] || fail "wrong permissions: $mode"

# Wait until the window has closed. Nothing may be left of it.
for _ in {1..20}; do
	left=$(docker exec "$name" ps -o pid,stat,args | grep -E ' Z|Xvfb|--window|WebKit' || true)
	[[ -z $left ]] && break
	sleep 1
done
[[ -z $left ]] || fail "still running: $left"
[[ -z $(docker exec "$name" sh -c 'ls -d /tmp/doctolib-* 2>/dev/null') ]] || fail "files left in /tmp"

# The browser is recognized, so signing in again needs no code.
docker exec "$name-server" wget -q -O /dev/null http://127.0.0.1:8080/expire
expect '"confirmed": \[\]' appointments
echo "the image can sign in"
