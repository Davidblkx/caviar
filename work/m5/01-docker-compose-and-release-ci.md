# M5.1 — Multi-Stage Dockerfile, Docker Compose, Release CI & Deployment Docs

## Goal
Package Caviar v1.0 as a lean single-container Docker image (compiled React SPA + Axum Rust binary + `poppler-utils`), write `deploy/docker-compose.yml` alongside `caviar-proton-sidecar`, add `.github/workflows/release.yml`, and document clean-wipe VPS deployment plus ready-to-import starter workflow JSONs.

## Prerequisites
- M4.3 (all prior milestones M0–M4 complete)

## Files to Create / Modify
- **Modify**: `.dockerignore` (ensure `target/`, `web/node_modules/`, `.git/`, `.env`, `data/`, `.caviar/` are excluded)
- **Create**:
  - `deploy/Dockerfile`
  - `deploy/docker-compose.yml`
  - `.github/workflows/release.yml`
  - `docs/deployment.md`
  - `docs/workflows/README.md` (ready-to-use v1.0 example workflows: Email Invoice Triage, Bank CSV Import, Budget Alert, and System Failure/Action-Needed Telegram Alert)

## Detailed Specification

1. **Multi-Stage `deploy/Dockerfile`**:
   - **Stage 1 (`web-builder`, `node:22-slim`)**:
     - Copies `web/package.json` & `web/package-lock.json`, runs `npm ci`.
     - Copies `web/`, runs `npm run build` → `/app/web/dist`.
   - **Stage 2 (`chef` / `planner` / `builder`, `rust:1-bookworm` + `cargo-chef`)**:
     - Computes dependency recipe (`cargo chef prepare`), cooks release dependencies (`cargo chef cook --release --bin caviar-server`), then compiles `cargo build --release --bin caviar-server`.
   - **Stage 3 (`runtime`, `debian:bookworm-slim`)**:
     - Installs ONLY `ca-certificates`, `poppler-utils`, `curl` (for Docker healthcheck), cleans apt cache.
     - Creates dedicated non-root user `caviar:caviar` and `/data` directory owned by `caviar:caviar`.
     - Copies `/app/target/release/caviar-server` → `/usr/local/bin/caviar-server`.
     - Copies `/app/web/dist` → `/app/web/dist`.
     - Sets `ENV CAVIAR_DATA_FOLDER=/data`, `ENV CAVIAR_WEB_DIR=/app/web/dist`, `ENV CAVIAR_BIND_ADDR=0.0.0.0:8080`, `USER caviar`, `EXPOSE 8080`.
     - Adds `HEALTHCHECK` calling `curl -fsS http://127.0.0.1:8080/healthz || exit 1`.
     - `ENTRYPOINT ["/usr/local/bin/caviar-server"]`.

2. **`deploy/docker-compose.yml`**:
   - Services:
     - `caviar`: `image: ghcr.io/davidblkx/caviar:latest`, `restart: unless-stopped`, `mem_limit: 512m`, env `CAVIAR_PASSWORD`, `CAVIAR_DATA_FOLDER=/data`, `CAVIAR_SECURE_COOKIES=true`, mounts `./data:/data`, attached to `caviar_internal` + optional reverse-proxy network.
     - `protonmail-bridge`: `image: ghcr.io/davidblkx/caviar-proton-bridge:latest`, `restart: unless-stopped`, `mem_limit: 1g`, env `CAVIAR_SIDECAR_TOKEN=${CAVIAR_SIDECAR_TOKEN}`, mounts `bridge-data:/root`, attached **ONLY** to `caviar_internal` (never exposing ports to host!).
   - Include commented reverse-proxy example (Caddy HTTPS) in `docs/deployment.md`.

3. **Release Workflow (`.github/workflows/release.yml`)**:
   - Trigger on `push` to `main` and tags `v*` (ignoring changes strictly inside `crates/caviar-proton-sidecar/**` and `deploy/protonmail-bridge/**`).
   - Builds `deploy/Dockerfile` with Docker Buildx + GHA cache and pushes to `ghcr.io/${{ github.repository_owner }}/caviar` with tags `latest`, `sha-<short>`, and semver tag on `v*`.
   - Include optional SSH deploy job (gated on `vars.VPS_DEPLOY_ENABLED == 'true'`) running `docker compose pull caviar && docker compose up -d caviar`.
   - Do **NOT** touch `.github/workflows/release-proton-bridge.yml`.

4. **Documentation (`docs/deployment.md` & `docs/workflows/README.md`)**:
   - Step-by-step clean-wipe migration checklist from MVP v0.x → v1.0 (stop old container, wipe old `data/` volume, set `.env` with `CAVIAR_PASSWORD` and `CAVIAR_SIDECAR_TOKEN`, bring up compose, log into WebApp, configure OpenRouter/Telegram/Proton sidecar token in tabbed Settings, authenticate Proton Bridge ephemerally in Settings → Proton Bridge).
   - Document 4 concrete v1.0 starter workflows (valid against the v1.0 DAG schema!) users can build or import:
     1. **System Alerts** (subscribed to `system.job.waiting_user` & `system.job.failed` → `telegram`).
     2. **ProtonMail Poller + Invoice Triage** (2 workflows connected by `emit_event` + `deduplicate` + `proton_mail_download` + `pdf_reader` + `openrouter` + `file_upload` fallback + `backup` + `finance_create_invoice`).
     3. **Bank CSV Importer** (Manual run with CSV file → `csv_reader` → `emit_event` → `finance_lookup_category` → `openrouter` fallback → `finance_create_ledger_row`).
     4. **Monthly Budget Alert** (Cron or subscribed to `finance.ledger.created` → `finance_budget_status` → `switch` → `telegram`).

## Edge Cases & Gotchas
- Verify `deploy/Dockerfile` builds cleanly with `docker build -f deploy/Dockerfile .` (if Docker is available locally; otherwise validate syntax and Cargo/Vite stages).
- Ensure `caviar-server` creates/checks `/data` permissions gracefully and logs clear startup errors if `CAVIAR_PASSWORD` is missing.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd web && npm run lint && npm run typecheck && npm run build
# If docker is installed locally:
docker build -f deploy/Dockerfile -t caviar:local-test .
```
Once green, check off **M5.1** in `work/index.md` — Caviar v1.0 is ready to ship!
