# Task 03: Proton Mail Reader Built-In Deduplication, Auto-TTL & Scope Cache API (#2)

## Dependencies
- None (independent of Tasks 01–02; backend-only, no SQLite migration needed).

## Goal
Add built-in per-workflow deduplication directly to `proton_mail_reader` (reusing the existing `dedup_keys` table with an automatic TTL + prune-on-run), plus scope-level listing and bulk-clear endpoints for the Settings UI:
1. **Storage (`crates/caviar-storage/src/dedup.rs`)**:
   - Add `DedupScopeSummary { scope: String, count: i64, last_created_at: DateTime<Utc> }`.
   - Add `prune_expired_in_scope(&self, scope: &str, now: DateTime<Utc>) -> Result<u64, StorageError>`.
   - Add `delete_scope(&self, scope: &str) -> Result<u64, StorageError>`.
   - Add `list_scopes(&self, prefix: Option<&str>, now: DateTime<Utc>) -> Result<Vec<DedupScopeSummary>, StorageError>` returning only **active (non-expired)** rows (`expires_at IS NULL OR expires_at > now`), grouped by `scope`, ordered by `last_created_at DESC`.
2. **Protocol (`crates/caviar-protocol/src/jobs.rs`)**:
   - Add `DedupScopeSummaryDto { scope: String, count: u64, last_created_at: DateTime<Utc> }`.
   - Add `DedupScopeClearResponse { deleted: u64 }`.
   - Export both from `caviar_protocol` (where `DedupEntryDto` is exported).
3. **`ProtonMailReader` node (`crates/caviar-nodes/src/proton.rs`)**:
   - Export constant `pub const PROTON_READER_DEDUP_PREFIX: &str = "proton_reader:";` (or put it in `caviar-storage::dedup` so both `caviar-nodes` and `caviar-server` share it!).
   - Add optional boolean input `skip_seen` (default `false`): *"Skip emails already seen by this workflow (auto-expires after max(2 × lookback, 30 days))"*.
   - Add `skipped_count` (`NodeField::required("skipped_count", T::Int, "Number of already-seen messages skipped")`) and `folder` (`NodeField::required("folder", T::String, "Mailbox folder searched")`) to both `ok` and `empty` branch outputs (echoing the resolved `folder` so downstream `proton_mail_download` nodes can bind `{{reader.folder}}`).
   - When `skip_seen` is `true` and `!ctx.bypass_dedup()`:
     - Scope: `format!("{PROTON_READER_DEDUP_PREFIX}{}", ctx.workflow_id)`.
     - Prune expired entries for that scope first (`prune_expired_in_scope(&scope, now)`).
     - Compute automatic TTL: `ttl_hours = (lookback * 2).max(30 * 24)` (`expires_at = now + chrono::Duration::hours(ttl_hours)`).
     - For each message in `messages`:
       - Derive dedup key: trimmed non-empty `message_id`, falling back to `format!("{uid_validity}:{uid}")` when `uid` is present (if neither exists, keep the message without recording).
       - Build compact metadata JSON `{ folder, subject, from, date }` (truncating `subject`/`from` to 200 chars if long).
       - Call `dedup.check_and_insert(&scope, &key, Some(&meta_json), Some(expires_at), now)`.
       - Keep message if `true`; otherwise increment `skipped_count`.
     - If no unseen messages remain, route to `"empty"` with `count: 0`, `skipped_count`, `messages: []`.
   - When `skip_seen` is `false` or `ctx.bypass_dedup()` is `true`:
     - Do not read, prune, or write `dedup_keys`; return all messages with `skipped_count: 0`.
   - Update `docs/nodes/proton_mail_reader.md` to document `skip_seen`, `skipped_count`, automatic TTL, `bypass_dedup` debug behavior, and cache clearing.
4. **REST API & Workflow Delete Cleanup (`crates/caviar-server/src/jobs_api.rs`, `crates/caviar-server/src/workflows_api.rs`)**:
   - Add `GET /api/v1/dedup/scopes` (`DedupScopesQuery { prefix: Option<String> }`) → `Vec<DedupScopeSummaryDto>`.
   - Add `DELETE /api/v1/dedup/{scope}` → `200 OK` `DedupScopeClearResponse { deleted }` (idempotent: returns `{ deleted: 0 }` if scope has no keys).
   - In `workflows_api::delete_workflow`: after deleting the workflow, also clear its `proton_reader:{id}` dedup scope (`DedupRepo::new(state.db.clone()).delete_scope(&format!("{PROTON_READER_DEDUP_PREFIX}{id}")).await?`).
   - Regenerate `web/openapi.json` and `web/src/api/schema.d.ts` (keep OpenAPI snapshot test green!).

---

## Part 1: Storage (`crates/caviar-storage/src/dedup.rs`)

Add the shared scope prefix constant and three methods to `DedupRepo`:

```rust
/// Scope prefix for `proton_mail_reader` built-in per-workflow deduplication.
pub const PROTON_READER_DEDUP_PREFIX: &str = "proton_reader:";

#[derive(Debug, Clone, PartialEq)]
pub struct DedupScopeSummary {
    pub scope: String,
    pub count: i64,
    pub last_created_at: DateTime<Utc>,
}
```

Methods on `DedupRepo`:
1. `prune_expired_in_scope(&self, scope: &str, now: DateTime<Utc>) -> Result<u64, StorageError>`:
   ```sql
   DELETE FROM dedup_keys
   WHERE scope = ? AND expires_at IS NOT NULL AND expires_at <= ?
   ```
2. `delete_scope(&self, scope: &str) -> Result<u64, StorageError>`:
   ```sql
   DELETE FROM dedup_keys WHERE scope = ?
   ```
3. `list_scopes(&self, prefix: Option<&str>, now: DateTime<Utc>) -> Result<Vec<DedupScopeSummary>, StorageError>`:
   ```sql
   SELECT scope, COUNT(*) AS cnt, MAX(created_at) AS last_created_at
   FROM dedup_keys
   WHERE (expires_at IS NULL OR expires_at > ?1)
     AND (?2 IS NULL OR scope LIKE ?2 ESCAPE '\')
   GROUP BY scope
   ORDER BY last_created_at DESC, scope ASC
   ```
   - Escape `%`, `_`, and `\` in `prefix` before appending `%` for the `LIKE` pattern so prefixes like `proton_reader:` match literally (`proton\_reader:%`).
4. Add unit tests in `crates/caviar-storage/src/dedup.rs` covering `prune_expired_in_scope`, `delete_scope`, and `list_scopes` (including prefix filtering and exclusion of expired rows).

---

## Part 2: `ProtonMailReader` (`crates/caviar-nodes/src/proton.rs`)

### Inputs & Outputs
- Add to `inputs()`:
  ```rust
  NodeField::optional(
      "skip_seen",
      T::Bool,
      "Skip emails already seen by this workflow",
  )
  .with_default(false),
  ```
- Update `branches()` output fields to include:
  ```rust
  NodeField::required("folder", T::String, "Mailbox folder searched"),
  NodeField::required("skipped_count", T::Int, "Already-seen messages skipped"),
  ```
  And include `("folder", RRValue::from(folder.as_str()))` in the `NodeOutcome::next` output map.

### Filtering Logic in `ProtonMailReader::run`
```rust
let skip_seen = try_node!(opt_bool(&input, "skip_seen", false));
let folder = opt_nonempty(&input, "folder").unwrap_or_else(|| "INBOX".into());
// ... existing sidecar POST /messages/search ...
let uid_validity = result.get("uid_validity").and_then(serde_json::Value::as_i64);

let (messages, skipped_count) = if skip_seen && !ctx.bypass_dedup() {
    let dedup = DedupRepo::new(ctx.db.clone());
    let scope = format!("{PROTON_READER_DEDUP_PREFIX}{}", ctx.workflow_id);
    let now = Utc::now();
    if let Err(e) = dedup.prune_expired_in_scope(&scope, now).await {
        return NodeOutcome::fail(format!("failed to prune seen emails: {e}"));
    }
    let ttl_hours = lookback.saturating_mul(2).max(30 * 24);
    let expires_at = now + chrono::Duration::hours(ttl_hours);

    let mut unseen = Vec::with_capacity(messages.len());
    let mut skipped: i64 = 0;
    for msg in messages {
        let Some(key) = message_dedup_key(&msg, uid_validity) else {
            unseen.push(msg);
            continue;
        };
        let meta = message_dedup_metadata(&msg, &folder);
        match dedup
            .check_and_insert(&scope, &key, Some(&meta), Some(expires_at), now)
            .await
        {
            Ok(true) => unseen.push(msg),
            Ok(false) => skipped += 1,
            Err(e) => return NodeOutcome::fail(format!("dedup storage error: {e}")),
        }
    }
    (unseen, skipped)
} else {
    (messages, 0)
};
```

Helper details:
- `message_dedup_key(msg: &serde_json::Value, uid_validity: Option<i64>) -> Option<String>`:
  1. If `msg.get("message_id").and_then(Value::as_str)` trimmed is non-empty → `Some(trimmed.to_owned())`.
  2. Else if `msg.get("uid").and_then(Value::as_u64)` is `Some(uid)` → `Some(format!("{}:{uid}", uid_validity.unwrap_or(0)))`.
  3. Else `None`.
- `message_dedup_metadata(msg: &serde_json::Value, folder: &str) -> String`:
  Serialize a small JSON object `{ "folder": folder, "subject": ..., "from": ..., "date": ... }` (truncating `subject`/`from` to 200 chars safely on char boundaries).

### Tests
Add tests (using a local mock HTTP server / `wiremock` or whatever pattern `crates/caviar-nodes/tests/` already uses for HTTP/Proton tests):
1. `skip_seen: false` (default) returns the same messages on repeated runs with `skipped_count: 0` and writes nothing to `dedup_keys`.
2. `skip_seen: true` returns messages on run 1 (`ok`, `count: 2`, `skipped_count: 0`), filters them on run 2 (`empty`, `count: 0`, `skipped_count: 2`), and lets a newly arrived message pass on run 3 (`ok`, `count: 1`, `skipped_count: 2`).
3. Two different `workflow_id`s have independent seen caches.
4. `ctx.bypass_dedup()` (`debug` mode) returns all messages with `skipped_count: 0` and does not write to `dedup_keys`.
5. Expired rows for that scope are pruned automatically on run, and `expires_at` is set to `max(lookback_hours * 2, 30 days)`.
6. Missing `message_id` falls back to `{uid_validity}:{uid}`.

---

## Part 3: Protocol, REST API & OpenAPI

### 1. `crates/caviar-protocol/src/jobs.rs`
Add:
```rust
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DedupScopeSummaryDto {
    pub scope: String,
    pub count: u64,
    pub last_created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DedupScopeClearResponse {
    pub deleted: u64,
}
```
Re-export from `crates/caviar-protocol/src/lib.rs` alongside `DedupEntryDto`.

### 2. `crates/caviar-server/src/jobs_api.rs`
Register two new routes in the router:
- `GET /dedup/scopes` (`list_dedup_scopes`):
  - Query struct `DedupScopesQuery { prefix: Option<String> }` (`IntoParams`).
  - Requires `RequireRead`.
  - Calls `DedupRepo::new(state.db.clone()).list_scopes(prefix, Utc::now()).await?`.
- `DELETE /dedup/{scope}` (`delete_dedup_scope`):
  - Path param `scope: String`.
  - Requires `RequireFull`.
  - Calls `DedupRepo::new(state.db.clone()).delete_scope(&scope).await?`.
  - Returns `Json(DedupScopeClearResponse { deleted })`.

### 3. `crates/caviar-server/src/workflows_api.rs`
In `delete_workflow`, after deleting the workflow, clear `format!("{PROTON_READER_DEDUP_PREFIX}{id}")` via `DedupRepo::new(state.db.clone()).delete_scope(...).await?`.

### 4. OpenAPI & TypeScript Schema
Regenerate `web/openapi.json` and `web/src/api/schema.d.ts` (follow the existing OpenAPI generation test/script in `crates/caviar-server/` and `web/package.json`).

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run typecheck)
```
