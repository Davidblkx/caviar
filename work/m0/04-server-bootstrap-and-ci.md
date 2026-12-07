# M0.4 — Axum Server Bootstrap, Static SPA Serving & CI Workflow

## Goal
Wire the initial `caviar-server` Axum HTTP server (loading `AppEnv` and `ConfigStore`, serving `GET /healthz` and compiled `web/dist/` static SPA with fallback, graceful shutdown) and create `.github/workflows/ci.yml`.

## Prerequisites
- M0.1, M0.2, M0.3

## Files to Create / Modify
- **Modify**: `crates/caviar-server/Cargo.toml`, `crates/caviar-server/src/lib.rs`, `crates/caviar-server/src/main.rs`
- **Create**:
  - `crates/caviar-server/tests/server_smoke.rs`
  - `.github/workflows/ci.yml`

## Detailed Specification

1. **`caviar-server/src/lib.rs`**:
   - Define `AppState` (Cloneable) holding `Arc<ConfigStore>` (will grow in M1/M2).
   - Provide `pub fn build_router(state: AppState, static_dir: Option<PathBuf>) -> Router`:
     - `GET /healthz` → returns `200 OK` JSON `HealthResponse { status: "ok", version: env!("CARGO_PKG_VERSION") }`.
     - If `static_dir` is `Some(dir)` and exists, serve static assets using `tower_http::services::ServeDir::new(&dir).fallback(ServeFile::new(dir.join("index.html")))` for non-`/api/*` routes.
     - Any unknown `/api/*` route returns `404 Not Found` JSON `ApiErrorResponse` (never HTML `index.html`!).
     - Attach `tower_http::trace::TraceLayer::new_for_http()`.

2. **`caviar-server/src/main.rs`**:
   - Initialize `tracing_subscriber` with `EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"))`.
   - Load `AppEnv::from_os_env()`.
   - Initialize `ConfigStore::load_or_init(&env.data_folder, core_config_schema())`.
   - Resolve static dir from optional `CAVIAR_WEB_DIR` (or default `./web/dist` if present).
   - Bind `tokio::net::TcpListener::bind(env.bind_addr)` and run `axum::serve(listener, app).with_graceful_shutdown(shutdown_signal())` handling both `Ctrl+C` and Unix `SIGTERM`.

3. **GitHub Actions CI (`.github/workflows/ci.yml`)**:
   - Trigger on `push` to `main` and `pull_request`.
   - Job `rust`:
     - Checkout, install Rust stable (`rustfmt`, `clippy`), cache Cargo.
     - Run `cargo fmt --all --check`
     - Run `cargo clippy --workspace --all-targets -- -D warnings`
     - Run `cargo test --workspace`
   - Job `web`:
     - Checkout, setup Node 22 with npm cache (`web/package-lock.json`).
     - Run `npm ci`, `npm run lint`, `npm run typecheck`, `npm run build` in `web/`.

## Edge Cases & Gotchas
- Make sure `/api/nonexistent` returns JSON `404` and NOT the SPA `index.html` fallback.
- Ensure `caviar-proton-sidecar` tests run as part of `cargo test --workspace`.

## Tests Required
- `crates/caviar-server/tests/server_smoke.rs`:
  1. `GET /healthz` returns `200` with `status == "ok"`.
  2. `GET /api/v1/does-not-exist` returns `404` JSON `ApiErrorResponse`.
  3. With a temp `static_dir` containing `index.html`, `GET /workflows/123` returns `200` serving `index.html` (SPA fallback).

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd web && npm run lint && npm run typecheck && npm run build
```
Once green, check off **M0.4** in `work/index.md`.
