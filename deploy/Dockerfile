# syntax=docker/dockerfile:1.7

# Stage 1: Build the React + TypeScript SPA bundle (no JS runtime in production)
FROM oven/bun:1-slim AS web-builder
WORKDIR /app/web

COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile

COPY web ./
RUN bun --bun run build

# Stage 2: Rust build base with cargo-chef for dependency layer caching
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

FROM rust-base AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --package caviar-server --bin caviar-server --recipe-path recipe.json

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
# Embedded by caviar-server with include_str!.
COPY docs/templates-and-expressions.md ./docs/templates-and-expressions.md
RUN cargo build --release --package caviar-server --bin caviar-server --locked

# Stage 3: Minimal non-root runtime (Axum binary + static React bundle + poppler-utils)
FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
      ca-certificates \
      curl \
      poppler-utils \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 caviar \
    && useradd --uid 10001 --gid 10001 --home-dir /data --no-create-home --shell /usr/sbin/nologin caviar \
    && mkdir -p /app/web/dist /data \
    && chown -R caviar:caviar /app /data

WORKDIR /app

COPY --from=builder /app/target/release/caviar-server /usr/local/bin/caviar-server
COPY --from=web-builder /app/web/dist /app/web/dist

RUN chmod +x /usr/local/bin/caviar-server \
    && chown -R caviar:caviar /app/web/dist

ENV CAVIAR_DATA_FOLDER=/data \
    CAVIAR_WEB_DIR=/app/web/dist \
    CAVIAR_BIND_ADDR=0.0.0.0:8080 \
    CAVIAR_SECURE_COOKIES=true \
    RUST_LOG=info

USER caviar
EXPOSE 8080
VOLUME ["/data"]

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8080/healthz || exit 1

ENTRYPOINT ["/usr/local/bin/caviar-server"]
