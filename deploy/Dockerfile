# syntax=docker/dockerfile:1.7

FROM rust:1-bookworm AS base
WORKDIR /app

# Install cargo-binstall + cargo-chef (prebuilt binaries) for fast CI builds
RUN curl -L --proto '=https' --tlsv1.2 -sSf \
      https://raw.githubusercontent.com/cargo-bins/cargo-binstall/main/install-from-binstall-release.sh \
      | bash \
    && cargo binstall --no-confirm cargo-chef

# Stage 1: Compute dependency recipe
FROM base AS planner
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo chef prepare --recipe-path recipe.json

# Stage 2: Build cached server dependencies + release binary
FROM base AS server-builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --package caviar-server --recipe-path recipe.json

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --package caviar-server --locked

# Stage 3: Build Dioxus 0.7 Web WASM dashboard bundle
FROM base AS ui-builder
RUN rustup target add wasm32-unknown-unknown \
    && cargo binstall --no-confirm dioxus-cli@0.7.10

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN dx bundle --package caviar-ui --platform web --release

# Stage 4: Minimal non-root runtime image
FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
      ca-certificates \
      curl \
      poppler-utils \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 caviar \
    && useradd --uid 10001 --gid 10001 --create-home --shell /usr/sbin/nologin caviar \
    && mkdir -p /app/dist /data \
    && chown -R caviar:caviar /app /data

WORKDIR /app

COPY --from=server-builder /app/target/release/caviar-server /app/caviar-server
COPY --from=ui-builder /app/target/dx/caviar-ui/release/web/public /app/dist
RUN chown -R caviar:caviar /app

ENV CAVIAR_SERVER__HOST=0.0.0.0 \
    CAVIAR_SERVER__PORT=8080 \
    CAVIAR_SERVER__UI_DIR=/app/dist \
    CAVIAR_STORAGE__DATA_DIR=/data

USER caviar
EXPOSE 8080
VOLUME ["/data"]

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8080/api/v1/healthz || exit 1

ENTRYPOINT ["/app/caviar-server"]
