# Runs a static doctolib binary on Alpine. Builds it from source by default.
# Releases pass `--build-arg BINARY=prebuilt` to copy the release's musl
# binaries from dist/<arch>/doctolib, which avoids compiling Rust under
# emulation. `--build-arg PROFILE=dev` skips optimizations and builds much
# faster.
ARG BINARY=source

FROM rust:1.100-alpine@sha256:1906bb6dd3d6de828a5b0707f06fb35c1f1de4e79c3bceb0193df54e7caa6d32 AS source

# aws-lc-rs requires a C compiler and the musl headers.
RUN apk add --no-cache musl-dev

ARG PROFILE=release
WORKDIR /src
COPY . .
# Cargo writes dev builds to target/debug.
RUN cargo build --profile "$PROFILE" --locked -p doctolib \
    && dir=$([ "$PROFILE" = dev ] && echo debug || echo "$PROFILE") \
    && cp "target/$dir/doctolib" /usr/local/bin/doctolib


FROM scratch AS prebuilt
ARG TARGETARCH
COPY dist/${TARGETARCH}/doctolib /usr/local/bin/doctolib


# BuildKit only builds the stage that is needed.
FROM ${BINARY} AS binary


FROM alpine:3.25@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e

LABEL com.docker.desktop.mcp="true"
LABEL com.docker.desktop.mcp.name="doctolib"
# The MCP Registry uses this label to verify that the image belongs to the
# server.
LABEL io.modelcontextprotocol.server.name="io.github.udondan/doctolib"

# apk upgrade installs fixes released after the base image was built.
RUN apk upgrade --no-cache \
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
ENTRYPOINT ["doctolib"]
CMD ["mcp"]
