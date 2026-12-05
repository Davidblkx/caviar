# AGENTS.md

Guidance for AI coding agents working in the **Caviar** repository.

## Project Context

Caviar is a self-hosted personal assistant and durable workflow runner in Rust (Tokio, Axum, Dioxus, SQLite), deployed via Docker on a low-RAM VPS.

- **Master plan & milestones**: See `project.md`.
- **User & developer docs**: See `docs/` (`setup.md`, `configuration.md`, `nodes/README.md`).

## Workspace Structure & Crate Boundaries

Keep crate boundaries strict—the workspace is split so a future mobile client or CLI can reuse shared types without pulling in server dependencies:

- `crates/caviar-protocol`: Pure DTOs, UUID v7 `JobId`, and enums. **Must remain WASM-compatible** with zero server/DB/IO dependencies.
- `crates/caviar-core`: Layered configuration (`bakunin_config`), workflow traits (`Trigger`, `Node`, `Workflow`), engine/scheduler, and workspace manager.
- `crates/caviar-storage`: SQLite (`sqlx`) migrations and repositories (`queue_jobs`, `job_history`, `trigger_state`, `processed_events`, auth tables).
- `crates/caviar-nodes`: Built-in triggers and nodes (`protonmail_imap`, `pdf_parser`, `ev_invoice_extractor`, `telegram_sender`, `cleanup`).
- `crates/caviar-server`: Axum HTTP API (`/api/v1/*`), auth middleware, Dioxus static SPA hosting, and runtime entrypoint.
- `crates/caviar-ui`: Dioxus `0.7` Web WASM operational dashboard.
- `crates/caviar-proton-sidecar`: HTTP sidecar packaged alongside official `proton-bridge` (`deploy/protonmail-bridge/Dockerfile`, published independently via `.github/workflows/release-proton-bridge.yml`).

## Coding Standards & Conventions

- **Rust Edition 2024** with `unsafe_code = "forbid"` at the workspace level.
  - Because `std::env::set_var` / `remove_var` are `unsafe` in Edition 2024 (and racy in parallel tests), **never mutate global env vars in tests**—inject env pairs (e.g., `NestedEnvConfigLayer::from_pairs`).
- **Keep dependencies honest**: Only declare dependencies in `Cargo.toml` / `[workspace.dependencies]` once actually used; unused dependency warnings fail CI under `-D warnings`.
- **Dioxus version**: Stay on `dioxus = "0.7"` (matching `dx 0.7.x`), not `0.8-alpha`.
- **Configuration (`bakunin_config`)**:
  - Use the default `toml` feature only (do not enable `bakunin_config`'s `json` feature while `v1.0.1` has an upstream compile error).
  - Keep trigger/node configs as flexible `bakunin_config::Value` maps under `triggers.<id>` and `nodes.<id>` so built-in and future custom nodes parse their own schemas independently.
  - Environment overrides use `CAVIAR_` prefix with `__` nesting (e.g., `CAVIAR_SERVER__PORT=9090`).
- **Workflow Engine Invariants**:
  - Queue IDs are **UUID v7** (`caviar_protocol::JobId`).
  - Topics map **1-to-1** to registered workflows.
  - Workspace files under `<data_dir>/workspace/<queue_id>/` must be written **atomically** (write `.tmp`, then rename).
  - Nodes must be **idempotent** on retry; `FailPermanent` transitions to `dead_letter` and **preserves** the workspace directory for inspection.
- **API Design**: All dashboard actions go through versioned JSON REST endpoints under `/api/v1/*` using `caviar-protocol` DTOs, so the web UI and future mobile app share one API.

## Documentation Expectations

- When adding or modifying a **trigger or node**, add/update its reference page in `docs/nodes/<id>.md` (inputs, outputs, config keys, retry/failure behavior) and link it from `docs/nodes/README.md`.
- When adding or changing configuration keys, update `deploy/config.example.toml` and `docs/configuration.md`.
- Keep `docs/setup.md` and `docs/deployment.md` accurate as tooling or Docker topology evolves.

## Security & Secrets

- Never commit `.env`, local `config.toml`, SQLite databases, Proton Mail Bridge credentials, Telegram tokens, or real unredacted personal invoices/PDFs.
- Use anonymized synthetic fixtures for parser and extractor unit tests.

## Verification Checklist

Run all CI checks before finishing any change:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p caviar-ui --target wasm32-unknown-unknown
```
