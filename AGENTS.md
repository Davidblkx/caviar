# AGENTS.md

Guidance for AI coding agents working in the **Caviar** repository.

## Project Context

Caviar is a self-hosted personal assistant and durable workflow runner in Rust (Tokio, Axum, Dioxus, SQLite), deployed via Docker on a low-RAM VPS.

- **Master plan & milestones for MVP**: See `project.md`.
- **Master plan & milestones for V1 release**: See `project_v1.md`.

## Workspace Structure & Crate Boundaries

- `crates/caviar-proton-sidecar`: HTTP sidecar packaged alongside official `proton-bridge` (`deploy/protonmail-bridge/Dockerfile`, published independently via `.github/workflows/release-proton-bridge.yml`).

## Coding Standards & Conventions

- **Rust Edition 2024** with `unsafe_code = "forbid"` at the workspace level.
  - Because `std::env::set_var` / `remove_var` are `unsafe` in Edition 2024 (and racy in parallel tests), **never mutate global env vars in tests**—inject env pairs (e.g., `NestedEnvConfigLayer::from_pairs`).
- **Keep dependencies honest**: Only declare dependencies in `Cargo.toml` / `[workspace.dependencies]` once actually used; unused dependency warnings fail CI under `-D warnings`.
- **API Design**: All dashboard actions go through versioned JSON REST endpoints under `/api/v1/*` using `caviar-protocol` DTOs, so the web UI and future mobile app share one API.

## Security & Secrets

- Never commit `.env`, local `config.toml`, SQLite databases, Proton Mail Bridge credentials, Telegram tokens, or real unredacted personal invoices/PDFs.
- Use anonymized synthetic fixtures for parser and extractor unit tests.

## Verification Checklist

Run all CI checks before finishing any change:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
