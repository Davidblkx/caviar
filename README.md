<p align="center">
  <img src="assets/caviar-256.png" alt="Caviar mascot — a cat in a lab coat holding a calculator" width="180" />
</p>

<h1 align="center">Caviar</h1>

<p align="center">
  <strong>Self-hosted personal assistant, household finance &amp; package tracker, and durable visual workflow engine.</strong>
</p>

<p align="center">
  Written in Rust (Tokio, Axum, SQLite) with a React + TypeScript studio, designed to run lean in Docker on a small VPS.
</p>

---

## Overview

Caviar turns everyday personal admin—reading Proton Mail invoices, extracting data from PDFs and bank CSVs with LLMs, tracking household budgets and deliveries, and asking for your confirmation when needed—into durable, inspectable workflows that run on your own server.

It ships as a single lightweight container (`ghcr.io/davidblkx/caviar`) containing the Rust server, the compiled static SPA bundle, and `pdftotext`—with **no JavaScript runtime in production**—paired optionally with an isolated Proton Mail Bridge sidecar (`ghcr.io/davidblkx/caviar/protonmail-bridge`).

## Key Features

- **Visual Workflow Studio & Durable Execution**: Design DAG workflows triggered manually, on cron schedules, by events, or via webhooks. Jobs persist state in SQLite, survive restarts (including `delay` and human-in-the-loop waits), stream live progress over SSE, and support step-by-step debugging with breakpoints and redacted run exports.
- **41 Built-in Workflow Nodes**: Flow control (`switch`, `for_each`, `invoke_workflow`, `deduplicate`, `delay`, `transform`, `emit_event`), human-in-the-loop pauses (`await_validation`, `await_input`, `file_upload`), AI extraction (`openrouter`, `gemini` with Complex Type JSON schemas, `gemini_decision` for classification), document & mail processing (`proton_mail_reader`, `proton_mail_download`, `pdf_reader`, `csv_reader`, `backup`), read-only SQL queries, HTTP requests, Telegram alerts, and mobile push notifications (`notify`).
- **Household Finance & Package Tracking**: Manage invoices, bank/card ledger entries with fingerprint deduplication, provider-to-category mappings, recurring budgets with alert thresholds, and tracked shipments linked to invoices.
- **Rich Templates & Expressions**: Wire nodes together with `{{ ... }}` placeholders, null-safe expressions (`??`, `exists`), array helpers (`filter`, `map`, `pluck`, `sum`), regex extraction, and exact integer-cent parsing (`to_cents`).
- **Ephemeral Proton Mail Integration**: Sign in to Proton Mail Bridge directly from Caviar's Settings UI; credentials are forwarded in memory to the co-located `caviar-proton-sidecar` container and never persisted in Caviar.
- **Android Companion App**: Answer workflow prompts, get push notifications without Google services, and open event tickets offline, with a two-pane layout on foldables.
- **Single-API Architecture**: Versioned `/api/v1/*` JSON REST endpoints with generated OpenAPI & TypeScript schemas and scoped Bearer API tokens for external triggers and companion apps.

## Repository Structure

| Path | Description |
| :--- | :--- |
| `crates/caviar-core` | Configuration store, durable workflow engine, expression evaluator, event bus, and domain services |
| `crates/caviar-nodes` | Built-in workflow node implementations (flow, human-in-the-loop, IO/LLM/mail, finance, packages, events & tickets) |
| `crates/caviar-storage` | SQLite connection pool, migrations, and repositories (`sqlx`) |
| `crates/caviar-protocol` | Shared JSON REST API DTOs and OpenAPI schemas (`utoipa`) |
| `crates/caviar-server` | Axum HTTP server, SSE event stream, static SPA serving, and `export_openapi` binary |
| `crates/caviar-proton-sidecar` | Standalone HTTP sidecar wrapping official headless `proton-bridge` (published independently) |
| `web/` | React 19 + TypeScript + Tailwind CSS v4 + React Flow studio frontend managed with **Bun** |
| `android/` | Android companion app in Kotlin + Jetpack Compose (published independently as signed APKs) |
| `deploy/` | Multi-stage Dockerfiles (`caviar` and `protonmail-bridge`) and production `docker-compose.yml` |

## Quick Start

### Deploy with Docker (VPS / Self-Hosted)

See the [VPS Deployment Guide](docs/deployment.md) and [`deploy/docker-compose.yml`](deploy/docker-compose.yml) to run Caviar (and optionally the Proton Mail Bridge sidecar and Caddy HTTPS proxy) using prebuilt GHCR images.

### Local Development

**Prerequisites**: Rust (Edition 2024 / stable toolchain), [Bun](https://bun.sh), and `poppler-utils` (`pdftotext`) if running PDF workflows locally.

1. **Start the Rust backend** (listens on `http://127.0.0.1:8080`):

   ```bash
   CAVIAR_PASSWORD=dev-password \
   CAVIAR_DATA_FOLDER=./data \
   CAVIAR_SECURE_COOKIES=false \
   cargo run -p caviar-server
   ```

2. **Start the Vite dev server** (proxies `/api` and `/healthz` to the backend):

   ```bash
   cd web
   bun install --frozen-lockfile
   bun --bun run dev
   ```

3. **Run checks** (Rust + OpenAPI schema sync + Web):

   ```bash
   cargo fmt --all --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   (cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
   ```

   The Android app has its own checks: see [Android Companion App](docs/android.md#development).

   After changing backend API types or endpoints, regenerate the OpenAPI spec and TypeScript schema:

   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   (cd web && bun --bun run gen:api)
   ```

## Documentation

- [VPS Deployment Guide](docs/deployment.md) — Docker Compose setup, `.env` configuration, HTTPS reverse proxy, and backups
- [Built-in Workflow Nodes](docs/nodes/README.md) — Reference for all 41 workflow nodes
- [Starter Workflows](docs/workflows/README.md) — Ready-to-use automation examples
- [Templates & Expressions](docs/templates-and-expressions.md) — `{{ ... }}` placeholders, operators, and built-in functions
- [Android Companion App](docs/android.md) — Installing, pairing, push notifications, and offline tickets
- [Creating a Release](docs/create-release.md) — Release process for the `caviar` and `caviar/protonmail-bridge` images and the Android app

## License

MIT — see [LICENSE](LICENSE).
