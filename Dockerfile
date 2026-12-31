# Runs doctolib on Alpine, with WebKitGTK and a virtual screen for signing in.
# Builds it from source by default. Releases build the binary on a machine of
# each architecture with `--target export --output dist/<arch>`, and then pass
# `--build-arg BINARY=prebuilt` to copy it, which avoids compiling Rust under
# emulation. `--build-arg PROFILE=dev` skips optimizations and builds much
# faster.
ARG BINARY=source

FROM rust:1.100-alpine@sha256:1906bb6dd3d6de828a5b0707f06fb35c1f1de4e79c3bceb0193df54e7caa6d32 AS source

# aws-lc-rs requires a C compiler and the musl headers.
RUN apk add --no-cache musl-dev webkit2gtk-4.1-dev
# WebKitGTK is only available as a shared library. The release archives contain
# static binaries without it.
ENV RUSTFLAGS="-C target-feature=-crt-static"

ARG PROFILE=release
WORKDIR /src
COPY . .
# Cargo writes dev builds to target/debug.
RUN cargo build --profile "$PROFILE" --locked -p doctolib --features window \
    && dir=$([ "$PROFILE" = dev ] && echo debug || echo "$PROFILE") \
    && cp "target/$dir/doctolib" /usr/local/bin/doctolib


# Contains only the binary.
FROM scratch AS export
COPY --from=source /usr/local/bin/doctolib /doctolib


FROM scratch AS prebuilt
ARG TARGETARCH
# The upload between the jobs loses the permissions.
COPY --chmod=755 dist/${TARGETARCH}/doctolib /usr/local/bin/doctolib


# BuildKit only builds the stage that is needed.
FROM ${BINARY} AS binary


FROM alpine:3.25@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e

LABEL com.docker.desktop.mcp="true"
LABEL com.docker.desktop.mcp.name="doctolib"
# The MCP Registry uses this label to verify that the image belongs to the
# server.
LABEL io.modelcontextprotocol.server.name="io.github.udondan/doctolib"

# apk upgrade installs fixes released after the base image was built. tini
# cleans up after the browser's processes.
RUN apk upgrade --no-cache \
    && apk add --no-cache font-noto tini webkit2gtk-4.1 xvfb \
    && adduser -D -H -u 10001 doctolib \
    && install -d -o 10001 /state
COPY --from=binary /usr/local/bin/doctolib /usr/local/bin/doctolib
USER 10001

# Request history, cached locations, settings, blocklist and saved searches.
# Without a volume, each container has its own.
ENV XDG_STATE_HOME=/state
ENV XDG_CONFIG_HOME=/state

# Starts the MCP server by default, as the Docker MCP Toolkit expects. `docker
# run udondan/doctolib <command>` runs the CLI.
ENTRYPOINT ["/sbin/tini", "--", "doctolib"]
CMD ["mcp"]
