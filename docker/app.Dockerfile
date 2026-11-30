# syntax=docker/dockerfile:1
#
# Builds the Trame app (crates/ui, Dioxus) for the web and serves the static
# bundle with nginx. The build context is the repository root, because the
# app depends on crates/core.

FROM rust:1.100-trixie AS build

# The Dioxus CLI, as a prebuilt binary: compiling it takes far longer than
# building the app. The version must be the `dioxus` version in
# crates/ui/Cargo.lock, or the CLI reports that the two are incompatible.
# When that version changes, change the three values below together; the
# checksums are the ones published with the release.
ARG DX_VERSION=0.7.10
ARG DX_SHA256_AMD64=4363e4ed2a3f1eb7f4d38d2d59aed59ce43271c44c16b425e92c89a64761fbe7
ARG DX_SHA256_ARM64=8f1a17d3218700ffbe15e6540d936a178b2556fc801121a31082e3ba4ab9ef55
ARG TARGETARCH
RUN set -eux; \
    case "${TARGETARCH}" in \
        amd64) arch=x86_64;  sum="${DX_SHA256_AMD64}" ;; \
        arm64) arch=aarch64; sum="${DX_SHA256_ARM64}" ;; \
        *) echo "unsupported architecture: ${TARGETARCH}" >&2; exit 1 ;; \
    esac; \
    curl -fsSL -o /tmp/dx.tar.gz \
        "https://github.com/DioxusLabs/dioxus/releases/download/v${DX_VERSION}/dx-${arch}-unknown-linux-gnu.tar.gz"; \
    echo "${sum}  /tmp/dx.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/dx.tar.gz -C /usr/local/bin dx; \
    rm /tmp/dx.tar.gz; \
    dx --version

WORKDIR /src

# The pinned toolchain and the wasm target, in their own layer so they are
# not downloaded again when the code changes.
COPY rust-toolchain.toml ./
RUN rustup toolchain install

# crates/core takes its edition and version from the root workspace, so the
# root manifest and every member it names must be there for cargo to read
# it. Only crates/core and crates/ui are compiled.
COPY Cargo.toml ./
COPY crates crates

# The cargo registry and the build directory are kept between builds. The
# previous bundle is removed first, or its files would be shipped too. The
# new bundle is copied out of the cache so the next stage can take it.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/crates/ui/target \
    set -eux; \
    cd crates/ui; \
    rm -rf target/dx/trame-ui/release/web/public; \
    dx build --web --release; \
    mkdir -p /out; \
    cp -r target/dx/trame-ui/release/web/public/. /out/; \
    test -f /out/index.html

FROM nginx:1.29-alpine
COPY docker/app.nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=build /out /usr/share/nginx/html
