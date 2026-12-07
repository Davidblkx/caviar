# M0.1 — Rust Workspace Skeleton & Crate Boundaries

## Goal
Replace `crates/trials` with the clean v1.0 Rust Cargo workspace (`caviar-protocol`, `caviar-storage`, `caviar-core`, `caviar-nodes`, `caviar-server`) while keeping `crates/caviar-proton-sidecar` completely intact and passing all checks.

## Prerequisites
- None (first task).

## Files to Create / Modify / Remove
- **Remove**: `crates/trials/` (entire directory)
- **Modify**: `Cargo.toml`
- **Create**:
  - `crates/caviar-protocol/Cargo.toml` and `crates/caviar-protocol/src/lib.rs`
  - `crates/caviar-storage/Cargo.toml` and `crates/caviar-storage/src/lib.rs`
  - `crates/caviar-core/Cargo.toml` and `crates/caviar-core/src/lib.rs`
  - `crates/caviar-nodes/Cargo.toml` and `crates/caviar-nodes/src/lib.rs`
  - `crates/caviar-server/Cargo.toml`, `crates/caviar-server/src/lib.rs`, `crates/caviar-server/src/main.rs`

## Detailed Specification

1. **Root `Cargo.toml`**:
   - Set `[workspace] members` to:
     - `"crates/caviar-proton-sidecar"`
     - `"crates/caviar-protocol"`
     - `"crates/caviar-storage"`
     - `"crates/caviar-core"`
     - `"crates/caviar-nodes"`
     - `"crates/caviar-server"`
   - Keep `resolver = "3"`, `edition = "2024"`, `license = "MIT"`, `[workspace.lints.rust] unsafe_code = "forbid"`, `[workspace.lints.clippy] all = { level = "warn", priority = -1 }`.
   - Bump `[workspace.package] version = "1.0.0"`.
   - Remove obsolete dependencies from `[workspace.dependencies]` that are no longer part of v1.0: `bakunin_config`, `dioxus`, `gloo-net`.
   - Keep all dependencies still used by `caviar-proton-sidecar` and future v1.0 crates (`axum`, `tokio`, `tower`, `tower-http`, `sqlx`, `serde`, `serde_json`, `rr-value`, `uuid`, `chrono`, `argon2`, `sha2`, `base64`, `rand`, `reqwest`, `rustls`, `thiserror`, `tracing`, `tracing-subscriber`, `async-trait`, `tokio-util`, `tempfile`, `wiremock`, `regex`, etc.).
   - Add workspace path entries for internal crates:
     - `caviar-protocol = { path = "crates/caviar-protocol" }`
     - `caviar-storage = { path = "crates/caviar-storage" }`
     - `caviar-core = { path = "crates/caviar-core" }`
     - `caviar-nodes = { path = "crates/caviar-nodes" }`

2. **Crate Boilerplate**:
   - Every crate `Cargo.toml` inherits `version`, `edition`, `license`, `repository`, `authors`, and `[lints] workspace = true`.
   - Only declare dependencies in each crate's `Cargo.toml` that are actually used in this task (so `clippy -D warnings` stays clean).
   - `caviar-protocol/src/lib.rs`: Define `HealthResponse { status: String, version: String }` and `ApiErrorResponse { error: String, code: String, details: Option<serde_json::Value> }` with `Serialize`/`Deserialize`.
   - `caviar-storage/src/lib.rs`, `caviar-core/src/lib.rs`, `caviar-nodes/src/lib.rs`: Minimal crate doc comments + placeholder `pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");`.
   - `caviar-server/src/main.rs`: Minimal Tokio `main` printing startup log line (full server wiring happens in M0.4).

3. **Dependency Direction Rules (enforce strictly across all future tasks)**:
   - `caviar-protocol` → no internal deps.
   - `caviar-storage` → `caviar-protocol` (optional) or standalone domain models.
   - `caviar-core` → `caviar-storage`, `caviar-protocol`.
   - `caviar-nodes` → `caviar-core`, `caviar-storage`, `caviar-protocol`.
   - `caviar-server` → `caviar-nodes`, `caviar-core`, `caviar-storage`, `caviar-protocol`.
   - `caviar-proton-sidecar` → **untouched**, completely independent.

## Edge Cases & Gotchas
- Do NOT edit any file under `crates/caviar-proton-sidecar/`.
- Do NOT leave unused crate dependencies in any `crates/*/Cargo.toml`.

## Tests Required
- `caviar-protocol`: unit test verifying `HealthResponse` and `ApiErrorResponse` serialize/deserialize cleanly with `serde_json`.
- Verify all existing tests in `caviar-proton-sidecar` continue to pass.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M0.1** in `work/index.md`.
