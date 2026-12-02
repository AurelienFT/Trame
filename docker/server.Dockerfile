# syntax=docker/dockerfile:1
#
# Builds the `trame-server` binary and runs it. The build context is the
# repository root, because the server depends on the other crates.
#
# This image is for running Trame on one machine (compose.yaml). It has no
# TLS: the port must stay reachable from that machine only.

FROM rust:1.100-trixie AS build
WORKDIR /src

# The pinned toolchain, in its own layer so it is not downloaded again when
# the code changes.
COPY rust-toolchain.toml ./
RUN rustup toolchain install

COPY Cargo.toml Cargo.lock ./
COPY crates crates

# The cargo registry and the build directory are kept between builds; the
# binary is copied out of the cache so the next stage can take it.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    set -eux; \
    cargo build --release --locked -p trame-server --bin trame-server; \
    cp target/release/trame-server /usr/local/bin/trame-server

FROM debian:trixie-slim
# Not root: the server only needs to listen on a port above 1024.
RUN useradd --system --no-create-home trame
COPY --from=build /usr/local/bin/trame-server /usr/local/bin/trame-server
USER trame
# Inside a container, "this machine only" would be the container itself.
# Which machines reach the port is decided by who publishes it.
ENV TRAME_HOST=0.0.0.0
EXPOSE 4002
CMD ["trame-server"]
