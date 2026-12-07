# M1.2 — Auth (Argon2id Sessions, Scoped API Tokens), Config API & Proton Proxy

## Goal
Implement single-password Argon2id authentication, SQLite-backed browser sessions, scoped Bearer API tokens (`read_only`, `trigger`, `full`), Axum auth extractors, `/api/v1/config`, `/api/v1/tokens`, and the ephemeral `/api/v1/integrations/proton/*` proxy to `caviar-proton-sidecar`.

## Prerequisites
- M1.1

## Files to Create / Modify
- **Modify**: `crates/caviar-protocol/src/lib.rs` (add `auth.rs`, `config.rs`, `proton.rs` modules)
- **Modify**: `crates/caviar-storage/src/lib.rs` (add `auth.rs` repository)
- **Modify**: `crates/caviar-core/src/lib.rs` (add `auth.rs` password hasher + rate limiter + token generator)
- **Modify**: `crates/caviar-server/src/lib.rs`, `crates/caviar-server/src/main.rs`
- **Create**:
  - `crates/caviar-protocol/src/auth.rs`
  - `crates/caviar-protocol/src/config.rs`
  - `crates/caviar-protocol/src/proton.rs`
  - `crates/caviar-storage/src/auth.rs`
  - `crates/caviar-core/src/auth.rs`
  - `crates/caviar-server/src/auth.rs` (extractors + routes)
  - `crates/caviar-server/src/config_api.rs`
  - `crates/caviar-server/src/proton_api.rs`
  - `crates/caviar-server/tests/auth_config_proton.rs`

## Detailed Specification

1. **Password Hasher & Rate Limiter (`crates/caviar-core/src/auth.rs`)**:
   - `PasswordVerifier::from_plain(password: &str) -> Result<Self, AuthError>`: hashes `password` once in memory with `argon2::Argon2::default()` and a random salt, storing only the PHC hash string.
   - `verify(&self, candidate: &str) -> bool`: verifies in constant time via Argon2id.
   - `LoginRateLimiter`: in-memory `Mutex<HashMap<String, Vec<Instant>>>` keyed by client IP (or `"unknown"`), allowing e.g. 10 attempts per 60s window and returning `429 Too Many Requests` when exceeded.
   - Token helpers:
     - `generate_session_token() -> (String, String)` → returns `(raw_token, sha256_hex)` (32 random bytes base64url).
     - `generate_api_token() -> (String, String, String)` → returns `(raw_token "cvr_<base64url>", token_prefix, sha256_hex)`.
     - `hash_token(raw: &str) -> String` (SHA-256 hex).

2. **Storage (`crates/caviar-storage/src/auth.rs`)**:
   - `AuthRepo`:
     - `create_session`, `find_valid_session_by_hash` (updates `last_used_at` + sliding 30-day expiry), `delete_session_by_hash`, `purge_expired_sessions`.
     - `create_api_token`, `list_api_tokens` (never returns `token_hash`), `find_valid_api_token_by_hash` (checks `revoked_at IS NULL` and not expired, updates `last_used_at`), `revoke_api_token(id)`.

3. **Axum Auth Extractors (`crates/caviar-server/src/auth.rs`)**:
   - Cookie name: `caviar_session`.
   - `AuthPrincipal`:
     - `Session { session_id: Uuid }`
     - `ApiToken { token_id: Uuid, scope: TokenScope }`
   - Extractors:
     - `RequireSession` — ONLY accepts valid `caviar_session` cookie (rejects Bearer tokens with `403 Forbidden`, missing auth with `401 Unauthorized`).
     - `RequireRead` — accepts Session OR any valid Bearer token (`read_only`, `trigger`, `full`).
     - `RequireTrigger` — accepts Session OR Bearer token with `trigger` or `full`.
     - `RequireFull` — accepts Session OR Bearer token with `full`.

4. **Endpoints**:
   - **Auth**:
     - `POST /api/v1/auth/login` (`{ password }`) → checks rate limit + Argon2id, creates session, sets `Set-Cookie: caviar_session=...; HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000` (+ `; Secure` when `secure_cookies == true`).
     - `POST /api/v1/auth/logout` (`RequireSession`) → deletes session, clears cookie.
     - `GET /api/v1/auth/me` (`RequireRead`) → returns `{ authenticated: true, kind: "session" | "api_token", scope }`.
   - **API Tokens** (`RequireSession` only):
     - `GET /api/v1/tokens` → list tokens (id, name, scope, token_prefix, expires_at, revoked_at, last_used_at, created_at).
     - `POST /api/v1/tokens` (`{ name, scope, expires_in_days? }`) → returns created token metadata + one-time `token` string.
     - `DELETE /api/v1/tokens/{id}` → revokes token (`204 No Content`).
   - **Config** (`RequireSession` only):
     - `GET /api/v1/config` → returns `ConfigStore::redacted_snapshot()` as `{ values, schema }`.
     - `PUT /api/v1/config` → accepts `{ values }` JSON, converts to `RRValue`, calls `ConfigStore::update`, returns updated redacted `{ values, schema }`.
   - **Proton Bridge Proxy** (`RequireSession` only):
     - Reads `nodes.proton.sidecar_url` and `nodes.proton.sidecar_token` live from `ConfigStore`.
     - Forwards `x-sidecar-token` header when configured.
     - `GET /api/v1/integrations/proton/status` → proxies `GET <sidecar>/status` (if sidecar is unreachable, returns `200` with `reachable: false, error: "..."` rather than crashing).
     - `POST /api/v1/integrations/proton/auth` → proxies `POST <sidecar>/auth` ephemerally (redacted `Debug` on request DTO!).
     - `POST /api/v1/integrations/proton/logout` → proxies `POST <sidecar>/logout`.

## Edge Cases & Gotchas
- Never log `password`, `token`, `totp`, `mailbox_password`, or `config.json` secret values.
- Ensure `reqwest::Client` uses `rustls` (configured in workspace `Cargo.toml` — check `rustls::crypto::ring::default_provider().install_default()` once at startup if using `rustls-no-provider`).
- Update `caviar-server/src/main.rs` to initialize SQLite pool (`<data_folder>/caviar.db`), `PasswordVerifier`, and shared `reqwest::Client`.

## Tests Required
- `crates/caviar-server/tests/auth_config_proton.rs`:
  1. Login with wrong password → `401`; login with right password → `200` + `Set-Cookie`; `GET /api/v1/auth/me` succeeds with cookie; logout invalidates cookie.
  2. Create `read_only` Bearer token → `GET /api/v1/auth/me` works, `GET /api/v1/config` returns `403`, `POST /api/v1/tokens` returns `403`. Revoked token returns `401`.
  3. `GET /api/v1/config` redacts secrets as `"**HIDDEN**"`; `PUT /api/v1/config` with `"**HIDDEN**"` keeps secret intact while changing `general.default_currency`.
  4. Proton proxy test with `wiremock`: forwards `x-sidecar-token`, returns sidecar status, proxies `/auth` and `/logout`, and gracefully reports `reachable: false` when sidecar URL fails.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M1.2** in `work/index.md`.
