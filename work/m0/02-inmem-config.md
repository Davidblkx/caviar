# M0.2 — Schema-Driven `InMemConfig` (`RRValue`) & `AppEnv`

## Goal
Implement bootstrap environment parsing (`AppEnv`) and the schema-driven, hot-reloadable `InMemConfig` backed by `rr-value::RRValue` with `"**HIDDEN**"` secret redaction/restoration, validation, and atomic `0600` persistence to `<CAVIAR_DATA_FOLDER>/config.json`.

## Prerequisites
- M0.1

## Files to Create / Modify
- **Modify**: `crates/caviar-core/Cargo.toml`, `crates/caviar-core/src/lib.rs`
- **Create**:
  - `crates/caviar-core/src/env.rs`
  - `crates/caviar-core/src/config.rs`

## Detailed Specification

1. **`AppEnv` (`crates/caviar-core/src/env.rs`)**:
   - Struct fields:
     - `pub password: String` — required env var `CAVIAR_PASSWORD` (reject empty/whitespace-only)
     - `pub data_folder: PathBuf` — optional `CAVIAR_DATA_FOLDER`, defaults to `PathBuf::from(".caviar")`
     - `pub bind_addr: SocketAddr` — optional `CAVIAR_BIND_ADDR`, defaults to `0.0.0.0:8080`
     - `pub secure_cookies: bool` — optional `CAVIAR_SECURE_COOKIES`, defaults to `true` (`"false"` / `"0"` disables)
   - Provide BOTH:
     - `pub fn from_os_env() -> Result<Self, EnvError>`
     - `pub fn from_pairs<I, K, V>(pairs: I) -> Result<Self, EnvError>` (used in tests so global env is NEVER mutated!)
   - Implement custom `Debug` for `AppEnv` that redacts `password` as `"<redacted>"`.

2. **`ConfigFieldSchema` & `InMemConfig` (`crates/caviar-core/src/config.rs`)**:
   - Constant: `pub const HIDDEN_SENTINEL: &str = "**HIDDEN**";`
   - Enum `ConfigFieldType`:
     - `String`, `Int { min: Option<i64>, max: Option<i64> }`, `Float`, `Bool`, `Enum(Vec<String>)`
   - Struct `ConfigFieldSchema` (derives `Debug, Clone, Serialize, Deserialize`):
     - `pub section: String` (tab name in UI)
     - `pub path: String` (`RRValue` dot path, e.g. `"nodes.openrouter.api_key"`)
     - `pub label: String`
     - `pub description: String`
     - `pub value_type: ConfigFieldType`
     - `pub default: RRValue`
     - `pub is_secret: bool`
   - Struct `InMemConfig`:
     - `pub value: RRValue`
     - `pub hidden: Vec<String>` (derived automatically from all schema entries where `is_secret == true`)
     - `pub schema: Vec<ConfigFieldSchema>`
   - Wrapper `ConfigStore` holding `Arc<RwLock<InMemConfig>>` + `file_path: PathBuf`:
     - `ConfigStore::load_or_init(data_folder: &Path, schemas: Vec<ConfigFieldSchema>) -> Result<Self, ConfigError>`:
       - Creates `data_folder` if missing.
       - Builds default `RRValue` tree using `set_path` for every `ConfigFieldSchema`.
       - If `config.json` exists, parses it as `serde_json::Value` → `RRValue` via `rr_value::to_value` / `from_value` (or `serde`), merges loaded values over defaults so newly added fields always get their default.
       - If `config.json` does not exist, writes the initial file atomically.
     - `pub async fn redacted_snapshot(&self) -> (RRValue, Vec<ConfigFieldSchema>)`:
       - Clones `value`. For every path in `hidden`, if the current value is a non-empty `RRValue::String`, replaces it with `RRValue::from(HIDDEN_SENTINEL)`. Empty strings / `None` remain unset so the UI can distinguish configured vs empty secrets.
     - `pub async fn update(&self, incoming: RRValue) -> Result<(), ConfigError>`:
       - Acquires write lock.
       - For every path in `hidden`:
         - If `incoming.get_path(path)` equals `Some(&RRValue::String(s))` where `s == HIDDEN_SENTINEL`, copies the existing in-memory value back into `incoming`.
         - If incoming is `""` or `None`, stores `RRValue::from("")` (clears secret).
       - Validates every field in `schema` against `ConfigFieldType` (type check, integer min/max bounds, enum membership). Rejects invalid updates without mutating memory or disk.
       - Atomically writes `config.json.tmp` → sets `0o600` permissions on `#[cfg(unix)]` → `fs::rename` to `config.json`.
       - Swaps in-memory `value`.
     - Read helpers for hot-reloadable nodes:
       - `pub async fn get_path(&self, path: &str) -> Option<RRValue>`
       - `pub async fn get_string(&self, path: &str) -> Option<String>`
       - `pub async fn get_i64(&self, path: &str) -> Option<i64>`
       - `pub async fn get_bool(&self, path: &str) -> Option<bool>`

3. **Core Config Schema (`core_config_schema() -> Vec<ConfigFieldSchema>`)**:
   Register defaults for:
   - **General**: `general.default_currency` (`"EUR"`), `general.timezone` (`"UTC"`), `general.base_url` (`""`)
   - **Engine**: `engine.max_concurrent_jobs` (`2`, min `1`, max `32`), `engine.max_event_depth` (`5`, min `1`, max `20`), `engine.workspace_retention` (`Enum(["delete_on_success", "keep_24h", "keep_always"])`, default `"delete_on_success"`), `engine.default_retry_max_attempts` (`3`, min `0`, max `20`), `engine.default_retry_base_secs` (`30`, min `1`, max `3600`)
   - **Proton Bridge**: `nodes.proton.sidecar_url` (`"http://protonmail-bridge:8090"`), `nodes.proton.sidecar_token` (`""`, `is_secret: true`)
   - **OpenRouter**: `nodes.openrouter.api_key` (`""`, `is_secret: true`), `nodes.openrouter.base_url` (`"https://openrouter.ai/api/v1"`), `nodes.openrouter.default_model` (`"google/gemini-2.5-flash"`)
   - **Telegram**: `nodes.telegram.bot_token` (`""`, `is_secret: true`), `nodes.telegram.default_chat_id` (`""`)

## Edge Cases & Gotchas
- **NEVER use `std::env::set_var` in tests** — use `AppEnv::from_pairs`.
- `RRValue` implements `Serialize` and `Deserialize` directly; verify JSON round-tripping with `serde_json` preserves ints vs floats vs bools vs maps cleanly.
- On Unix, use `std::os::unix::fs::PermissionsExt` to enforce `0o600` on `config.json.tmp` BEFORE renaming to `config.json`.

## Tests Required
- `AppEnv::from_pairs`: missing password errors, blank password errors, defaults work, custom values parse, `Debug` hides password.
- `ConfigStore`:
  1. First run bootstraps `config.json` with `0o600` perms and all schema defaults.
  2. Secret field set → `redacted_snapshot()` returns `"**HIDDEN**"`; unset secret stays `""`.
  3. `update()` passing `"**HIDDEN**"` preserves the in-memory secret while updating sibling non-secret fields.
  4. `update()` passing `""` clears the secret.
  5. `update()` passing invalid type / out-of-range int / unknown enum returns error and leaves both memory and disk unchanged.
  6. Reloading `ConfigStore::load_or_init` from the same `TempDir` preserves previously saved values and fills in newly added schema defaults.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M0.2** in `work/index.md`.
