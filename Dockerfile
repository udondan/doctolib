# Runs a static doctolib binary on Alpine. By default it is built from the source;
# releases pass `--build-arg BINARY=prebuilt` and copy the musl binaries of
# the release from dist/<arch>/doctolib, so no Rust is compiled under emulation.
# `--build-arg PROFILE=dev` builds without optimizations, in a fraction of the
# time.
ARG BINARY=source

FROM rust:1.100-alpine@sha256:1906bb6dd3d6de828a5b0707f06fb35c1f1de4e79c3bceb0193df54e7caa6d32 AS source

# aws-lc-rs needs a C compiler and the musl headers.
RUN apk add --no-cache musl-dev

ARG PROFILE=release
WORKDIR /src
COPY . .
# Cargo writes the profile dev to target/debug.
RUN cargo build --profile "$PROFILE" --locked -p doctolib \
    && dir=$([ "$PROFILE" = dev ] && echo debug || echo "$PROFILE") \
    && cp "target/$dir/doctolib" /usr/local/bin/doctolib


FROM scratch AS prebuilt
ARG TARGETARCH
COPY dist/${TARGETARCH}/doctolib /usr/local/bin/doctolib


# BuildKit only builds the stage that is used.
FROM ${BINARY} AS binary


FROM alpine:3.25@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e

LABEL com.docker.desktop.mcp="true"
LABEL com.docker.desktop.mcp.name="doctolib"
# The MCP Registry checks that the image belongs to the server it lists.
LABEL io.modelcontextprotocol.server.name="io.github.udondan/doctolib"

# apk upgrade pulls fixes for Alpine packages released after the base image.
RUN apk upgrade --no-cache \
    && adduser -D -H -u 10001 doctolib \
    && install -d -o 10001 /state
COPY --from=binary /usr/local/bin/doctolib /usr/local/bin/doctolib
USER 10001

# The times of the requests, the places, the settings and the blocklist.
# Without a volume, every container has its own.
ENV XDG_STATE_HOME=/state
ENV XDG_CONFIG_HOME=/state

# `docker run udondan/doctolib <command>` runs the CLI; without a command the
# image starts the MCP server, which is what the Docker MCP Toolkit expects.
ENTRYPOINT ["doctolib"]
CMD ["mcp"]
