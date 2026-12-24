# Task 01: Persisted Notification Inbox, Push Device Registration & REST API

## Dependencies
- None.

## Goal
Add persistent mobile notifications and UnifiedPush device registration to Caviar's backend (`caviar-protocol`, `caviar-storage`, `caviar-core`, `caviar-server`) so mobile clients can read/manage notifications, register/unregister UnifiedPush endpoints, and receive live `domain.changed` updates over SSE.

---

## Detailed Changes

### 1. Protocol DTOs (`crates/caviar-protocol/src/notifications.rs` & `lib.rs`)

1. Create `crates/caviar-protocol/src/notifications.rs` and export `pub mod notifications;` from `crates/caviar-protocol/src/lib.rs`.
2. Define enums (with `Serialize`, `Deserialize`, `utoipa::ToSchema`, `#[serde(rename_all = "snake_case")]`, `as_str()`, `FromStr`):
   - `NotificationSeverity`: `Info` (`"info"`, `#[default]`), `Warning` (`"warning"`), `Error` (`"error"`), `Action` (`"action"`).
   - `NotificationLinkType`: `Job` (`"job"`), `Invoice` (`"invoice"`), `Package` (`"package"`), `Event` (`"event"`).
3. Define notification DTOs:
   - `NotificationDto`:
     - `id: Uuid`
     - `title: String`
     - `body: String`
     - `severity: NotificationSeverity`
     - `link_type: Option<NotificationLinkType>`
     - `link_id: Option<Uuid>`
     - `job_id: Option<Uuid>`
     - `read_at: Option<DateTime<Utc>>`
     - `created_at: DateTime<Utc>`
   - `NotificationListQuery` (`#[derive(Default, utoipa::IntoParams)]`, `#[into_params(parameter_in = Query)]`):
     - `#[serde(default)] pub unread_only: bool`
     - `pub since: Option<DateTime<Utc>>` (returns rows with `created_at > since`, useful for background polling)
     - `pub limit: Option<u32>` (default `50`, clamped to `1..=200`)
     - `#[serde(default)] pub offset: u32`
   - `NotificationListResponse`:
     - `notifications: Vec<NotificationDto>`
     - `unread_count: u64` (total unread count independent of `limit`/`offset`/`since`)
   - `MarkAllReadResponse`:
     - `updated: u64`
4. Define push device DTOs:
   - `RegisterPushDeviceRequest`:
     - `client_device_id: String` (stable per-install identifier generated on the client, 1..=128 non-blank chars; re-registering with the same `client_device_id` updates the endpoint in place when UnifiedPush rotates URLs)
     - `device_name: String` (1..=100 non-blank chars, e.g. `"Samsung SM-F966B"`)
     - `endpoint: String` (`http://` or `https://` UnifiedPush endpoint URL, 1..=2048 chars)
   - `PushDeviceDto` (intentionally omits the full capability URL path/token so `GET` never leaks push secrets):
     - `id: Uuid`
     - `client_device_id: String`
     - `device_name: String`
     - `endpoint_host: String` (host/authority extracted from `endpoint`, e.g. `"ntfy.sh"`)
     - `last_error: Option<String>`
     - `created_at: DateTime<Utc>`
     - `updated_at: DateTime<Utc>`
5. Add unit tests in `crates/caviar-protocol/src/notifications.rs` verifying enum string round-trips and JSON serialization.

### 2. SQLite Migration & Storage (`crates/caviar-storage`)

1. Add migration `crates/caviar-storage/migrations/0014_notifications.sql`:
   ```sql
   CREATE TABLE notifications (
       id TEXT PRIMARY KEY NOT NULL,
       title TEXT NOT NULL,
       body TEXT NOT NULL,
       severity TEXT NOT NULL DEFAULT 'info'
           CHECK (severity IN ('info', 'warning', 'error', 'action')),
       link_type TEXT
           CHECK (link_type IS NULL OR link_type IN ('job', 'invoice', 'package', 'event')),
       link_id TEXT,
       job_id TEXT,
       read_at TEXT,
       created_at TEXT NOT NULL
   );

   CREATE INDEX idx_notifications_created_at ON notifications (created_at DESC);
   CREATE INDEX idx_notifications_unread ON notifications (read_at) WHERE read_at IS NULL;

   CREATE TABLE push_devices (
       id TEXT PRIMARY KEY NOT NULL,
       client_device_id TEXT NOT NULL UNIQUE,
       api_token_id TEXT REFERENCES api_tokens(id) ON DELETE CASCADE,
       device_name TEXT NOT NULL,
       endpoint TEXT NOT NULL UNIQUE,
       last_error TEXT,
       created_at TEXT NOT NULL,
       updated_at TEXT NOT NULL
   );

   CREATE INDEX idx_push_devices_token ON push_devices (api_token_id);
   ```
2. Update `crates/caviar-storage/src/readonly.rs`:
   - Add `"push_devices"` to `HIDDEN_TABLES` (updating the array length accordingly) so `sql_query` nodes cannot read UnifiedPush capability URLs.
   - Add a unit test in `readonly.rs` asserting `SELECT * FROM push_devices` is rejected.
3. Update `crates/caviar-storage/src/auth.rs`:
   - In `AuthRepo::revoke_api_token`, wrap the update in a transaction (`begin_write(&self.pool)`) that sets `revoked_at` on `api_tokens` **and** executes `DELETE FROM push_devices WHERE api_token_id = ?` so revoking a lost phone's token immediately stops push pings to it.
4. Create `crates/caviar-storage/src/notifications.rs` and export `pub mod notifications;` from `crates/caviar-storage/src/lib.rs`:
   - Internal record `PushDeviceRecord` (includes full `endpoint: String` for server-side delivery; never serialized directly in API responses) plus `NewNotification` and `UpsertPushDevice` structs.
   - Runtime `sqlx::query` functions (matching `packages.rs` / `tickets.rs` style—never `sqlx::query!` macros):
     - `insert_notification(conn, &NewNotification, now) -> Result<NotificationDto, StorageError>` (UUIDv7 via `Uuid::now_v7()`).
     - `list_notifications(conn, &NotificationListQuery) -> Result<Vec<NotificationDto>, StorageError>` (ordered `created_at DESC, id DESC`; applies `unread_only`, `since`, `limit`, `offset`).
     - `count_unread(conn) -> Result<u64, StorageError>`.
     - `mark_read(conn, id, now) -> Result<Option<NotificationDto>, StorageError>` (`COALESCE(read_at, ?)` so marking read is idempotent).
     - `mark_all_read(conn, now) -> Result<u64, StorageError>`.
     - `delete_notification(conn, id) -> Result<bool, StorageError>`.
     - `upsert_push_device(conn, &UpsertPushDevice, now) -> Result<PushDeviceRecord, StorageError>`:
       - Delete any existing row with the same `endpoint` owned by a different `client_device_id` (handles endpoint reuse after app reinstall), then `INSERT ... ON CONFLICT(client_device_id) DO UPDATE SET api_token_id = excluded.api_token_id, device_name = excluded.device_name, endpoint = excluded.endpoint, last_error = NULL, updated_at = excluded.updated_at`.
     - `list_push_devices(conn) -> Result<Vec<PushDeviceRecord>, StorageError>`.
     - `list_active_push_devices(conn, now) -> Result<Vec<PushDeviceRecord>, StorageError>`: returns only devices whose `api_token_id IS NULL` or whose token has `revoked_at IS NULL AND (expires_at IS NULL OR expires_at > now)`.
     - `delete_push_device(conn, id) -> Result<bool, StorageError>`.
     - `set_push_device_error(conn, id, error: Option<&str>, now) -> Result<(), StorageError>`.

### 3. Domain Service (`crates/caviar-core/src/notifications.rs`, `domain.rs`, `engine.rs`)

1. Create `crates/caviar-core/src/notifications.rs` and export `pub mod notifications;` from `crates/caviar-core/src/lib.rs`:
   - `pub const DOMAIN: &str = "notifications";`
   - `NotificationService` holding `pool: SqlitePool` and `sse: SseHub` (keeps `caviar-core` free of `reqwest`—HTTP wake-up delivery stays in `caviar-nodes`).
   - Validation rules:
     - `create(...)`: trims `title` and `body` (both required, non-empty, `title <= 200` chars, `body <= 4000` chars); rejects `link_id.is_some() && link_type.is_none()`; inserts row and broadcasts `SseEvent::DomainChanged { domain: DOMAIN.into() }`.
     - `list(&NotificationListQuery) -> NotificationListResponse` (fetches rows + `unread_count`).
     - `mark_read(id) -> NotificationDto` (returns `DomainError::NotFound("notification")` if missing; broadcasts `domain.changed`).
     - `mark_all_read() -> u64` (broadcasts `domain.changed` if `updated > 0`).
     - `delete(id)` (returns `DomainError::NotFound("notification")` if missing; broadcasts `domain.changed`).
     - `register_push_device(api_token_id: Option<Uuid>, req: RegisterPushDeviceRequest) -> PushDeviceDto`:
       - Validates `client_device_id` (trimmed, 1..=128 chars), `device_name` (trimmed, 1..=100 chars), and `endpoint` (trimmed, 1..=2048 chars, starts with `http://` or `https://` with a non-empty host).
       - Converts `PushDeviceRecord` to `PushDeviceDto` using a helper `endpoint_host(url: &str) -> String` that extracts only the host (and non-default port if present), stripping paths, queries, and credentials.
     - `list_push_devices() -> Vec<PushDeviceDto>`.
     - `list_active_push_records() -> Vec<PushDeviceRecord>` (used by the `notify` node in Task 02).
     - `unregister_push_device(id)` (returns `DomainError::NotFound("push device")` if missing).
     - `record_push_error(id, err: Option<&str>)` and `prune_push_device(id)` (used by Task 02 when UnifiedPush returns `404`/`410` or transport errors).
2. Wire `pub notifications: Arc<NotificationService>` into `DomainServices` (`crates/caviar-core/src/domain.rs`), initialize it in `Engine::new` (`crates/caviar-core/src/engine.rs`), and expose `pub notifications: Arc<NotificationService>` on `AppState` (`crates/caviar-server/src/lib.rs`).

### 4. REST API & OpenAPI (`crates/caviar-server/src/notifications_api.rs`, `openapi.rs`, `lib.rs`)

1. Create `crates/caviar-server/src/notifications_api.rs` and wire `pub mod notifications_api;` in `crates/caviar-server/src/lib.rs` and `.merge(notifications_api::routes())` + tag `(name = "notifications")` in `crates/caviar-server/src/openapi.rs`.
2. Endpoints (all annotated with `#[utoipa::path(..., tag = "notifications")]`):
   - `GET /notifications` (`RequireRead`, `ApiQuery<NotificationListQuery>`) → `200 NotificationListResponse`
   - `POST /notifications/{id}/read` (`RequireFull`) → `200 NotificationDto` (`404` if missing)
   - `POST /notifications/read-all` (`RequireFull`) → `200 MarkAllReadResponse`
   - `DELETE /notifications/{id}` (`RequireFull`) → `204` (`404` if missing)
   - `GET /devices/push` (`RequireRead`) → `200 Vec<PushDeviceDto>`
   - `POST /devices/push` (`RequireFull`, extracts `api_token_id` when `AuthPrincipal::ApiToken { token_id, .. }`, `None` for session) → `200 PushDeviceDto` (`422` on invalid URL/fields)
   - `DELETE /devices/push/{id}` (`RequireFull`) → `204` (`404` if missing)
3. Regenerate OpenAPI & TypeScript schemas:
   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   (cd web && bun --bun run gen:api)
   ```

### 5. Tests
1. **Storage tests** (`crates/caviar-storage/src/notifications.rs` + `readonly.rs`):
   - Insert/list/filter (`unread_only`, `since`, `limit`/`offset`), `mark_read` idempotency, `mark_all_read`, delete.
   - `upsert_push_device` rotating endpoint for the same `client_device_id`, deduplicating identical `endpoint`, `list_active_push_devices` excluding revoked/expired tokens, and `revoke_api_token` deleting associated `push_devices`.
   - `validate_readonly_sql("SELECT * FROM push_devices")` returns `Err`.
2. **Server API integration tests** (extend `crates/caviar-server/tests/` or add `crates/caviar-server/tests/notifications_api.rs`):
   - Scope enforcement: `read_only` token can `GET /api/v1/notifications` and `GET /api/v1/devices/push`, gets `403` on `POST /devices/push`, `POST /notifications/{id}/read`, `DELETE`.
   - `full` token registers a push device (response contains `endpoint_host`, never full secret path), re-registers with a rotated endpoint under the same `client_device_id` (still 1 row), unregisters it (`204`), and revoking the token removes its push device.
   - Notifications list, `unread_count`, `since` filtering, `mark_read`, `read-all`, and `delete`.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
