# syntax=docker/dockerfile:1.7

# Stage 1: Build Proton's official headless `bridge` from source at a pinned release tag
FROM golang:1-bookworm AS bridge-builder
ARG PROTON_BRIDGE_VERSION=v3.27.2
ENV GOTOOLCHAIN=auto

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
      git \
      make \
      gcc \
      g++ \
      pkg-config \
      libcbor-dev \
      libfido2-dev \
      libsecret-1-dev \
      libssl-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
RUN git clone --depth 1 --branch "${PROTON_BRIDGE_VERSION}" \
      https://github.com/ProtonMail/proton-bridge.git
WORKDIR /src/proton-bridge
RUN make build-nogui

# Stage 2: Build Rust HTTP sidecar (`caviar-proton-sidecar`) with cargo-chef caching
FROM rust:1-bookworm AS rust-base
WORKDIR /app
RUN curl -L --proto '=https' --tlsv1.2 -sSf \
      https://raw.githubusercontent.com/cargo-bins/cargo-binstall/main/install-from-binstall-release.sh \
      | bash \
    && cargo binstall --no-confirm cargo-chef

FROM rust-base AS planner
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo chef prepare --recipe-path recipe.json

FROM rust-base AS sidecar-builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --package caviar-proton-sidecar --recipe-path recipe.json

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --package caviar-proton-sidecar --locked

# Stage 3: Minimal non-root runtime containing official proton-bridge + Rust HTTP sidecar
FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
      ca-certificates \
      curl \
      gnupg \
      libcbor0.8 \
      libfido2-1 \
      libsecret-1-0 \
      libssl3 \
      pass \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10002 bridge \
    && useradd --uid 10002 --gid 10002 --home-dir /data --no-create-home --shell /usr/sbin/nologin bridge \
    && mkdir -p /app /data \
    && chown -R bridge:bridge /app /data

WORKDIR /app

COPY --from=bridge-builder /src/proton-bridge/bridge /usr/local/bin/bridge
COPY --from=bridge-builder /src/proton-bridge/proton-bridge /usr/local/bin/proton-bridge
COPY --from=sidecar-builder /app/target/release/caviar-proton-sidecar /app/caviar-proton-sidecar
COPY deploy/protonmail-bridge/entrypoint.sh /app/entrypoint.sh

RUN chmod +x /app/entrypoint.sh /usr/local/bin/bridge /usr/local/bin/proton-bridge /app/caviar-proton-sidecar \
    && chown -R bridge:bridge /app \
    && /usr/local/bin/bridge --version

ENV HOME=/data \
    GNUPGHOME=/data/.gnupg \
    PASSWORD_STORE_DIR=/data/.password-store \
    GOMEMLIMIT=480MiB \
    PROTON_SIDECAR_BIND=0.0.0.0:8090 \
    PROTON_BRIDGE_BIN=/usr/local/bin/bridge \
    PROTON_IMAP_HOST=127.0.0.1 \
    PROTON_IMAP_PORT=1143

USER bridge
EXPOSE 8090
VOLUME ["/data"]

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8090/healthz || exit 1

ENTRYPOINT ["/app/entrypoint.sh"]
