# AGENTS.md

Guidance for AI coding agents working in the **Caviar** repository.

## Project Context

Caviar is a self-hosted personal assistant and durable workflow runner in Rust (Tokio, Axum, SQLite) with a React + TypeScript frontend, deployed via Docker on a low-RAM VPS.

## Development Workflow

- Releases go through five phases: collect, plan, implement, review and release. **Before working on any of them, read that phase in [`docs/development-workflow.md`](docs/development-workflow.md)** and stop where it says.
- **Work directly on `main`** (no feature branches or pull requests) unless the maintainer asks otherwise.
- `work/next_release.md` holds the high-level list for the next release; `work/v<version>/` holds the implementation tasks.
- **Never use `Closes #N` / `Fixes #N` in commit messages.** Issues are closed only after the release that contains them is published.

## Workspace Structure & Crate Boundaries

- `crates/caviar-proton-sidecar`: HTTP sidecar packaged alongside official `proton-bridge` (`deploy/protonmail-bridge/Dockerfile`, published independently via `.github/workflows/release-proton-bridge.yml`).

## Coding Standards & Conventions

- **Rust Edition 2024** with `unsafe_code = "forbid"` at the workspace level.
  - Because `std::env::set_var` / `remove_var` are `unsafe` in Edition 2024 (and racy in parallel tests), **never mutate global env vars in tests**—inject env pairs (e.g., `NestedEnvConfigLayer::from_pairs`).
- **Keep dependencies honest**: Only declare dependencies in `Cargo.toml` / `[workspace.dependencies]` once actually used; unused dependency warnings fail CI under `-D warnings`.
- **API Design**: All dashboard actions go through versioned JSON REST endpoints under `/api/v1/*` using `caviar-protocol` DTOs, so the web UI and future mobile app share one API.
- **Web Tooling**: The `web/` frontend uses **Bun** (`web/bun.lock`)—do not use `npm` or generate `package-lock.json`.

## Releases

- **Always follow [`docs/create-release.md`](docs/create-release.md)** when preparing or publishing a release for either the main `caviar` Docker image (`v*`) or the `caviar/protonmail-bridge` sidecar image (`proton-bridge-v*`).
- **Never create and push release tags manually** (`git tag` + `git push`). Always publish releases via GitHub Releases (targeting `main`) so GitHub creates the tag and preserves release visibility and notes.

## Security & Secrets

- Never commit `.env`, local `config.toml`, SQLite databases, Proton Mail Bridge credentials, Telegram tokens, or real unredacted personal invoices/PDFs.
- Use anonymized synthetic fixtures for parser and extractor unit tests.

## Verification Checklist

Run all CI checks before finishing any change:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
