# Task 02: `notify` Workflow Node & UnifiedPush Wake-Up Delivery

## Dependencies
- [Task 01](./01-notifications-storage-and-api.md) (`NotificationService` and `push_devices` storage).

## Goal
Implement the built-in `notify` workflow node in `caviar-nodes` so workflows can create persisted mobile notifications and send best-effort UnifiedPush wake-up pings to registered Android devices, with integration tests and node reference documentation.

---

## Detailed Changes

### 1. `notify` Node Implementation (`crates/caviar-nodes/src/notifications.rs` & `lib.rs`)

1. Create `crates/caviar-nodes/src/notifications.rs`, export `pub mod notifications;` from `crates/caviar-nodes/src/lib.rs`, and register `Arc::new(notifications::Notify::new(http.clone()))` inside `register_io_external_nodes` (passing the shared `reqwest::Client`, right next to `Telegram`).
2. Node metadata:
   - `key()`: `"notify"`
   - `name()`: `"Notify"`
   - `category()`: `NodeCategory::IoExternal`
   - `description()`: `"Saves a notification in Caviar's inbox and sends a UnifiedPush wake-up ping to registered mobile devices."`
   - `default_retry_policy()`: `RetryPolicy::none()` (push delivery is best-effort; the notification is always saved once so retries would create duplicate inbox rows).
3. Inputs (`inputs()`):
   - `title` (required `T::String`): `"Notification title"`
   - `body` (required `T::String`): `"Notification message body"`
   - `severity` (optional `T::String`, default `"info"`): `"Severity: info, warning, error or action"`
   - `link_type` (optional `T::String`): `"Deep-link target type: job, invoice, package or event"`
   - `link_id` (optional `T::String`): `"Target record UUID (defaults to the current job when link_type is job)"`
4. Output branch (`branches()`):
   - Single branch `"ok"` (`"Sent"`, `"The notification was saved and wake-up pings were attempted"`) with output fields:
     - `notification_id` (`T::String`, required): `"Saved notification UUID"`
     - `delivered_count` (`T::Int`, required): `"Push endpoints that accepted the wake-up ping"`
     - `failed_count` (`T::Int`, required): `"Push endpoints that failed or timed out"`
5. Execution logic (`run(&self, ctx: &NodeContext, input: RRValue)`):
   - Parse and validate `title` and `body` (`req_str`, non-empty after trim).
   - Parse `severity` (default `NotificationSeverity::Info`, else `FromStr`, failing clearly on unknown values).
   - Parse `link_type` (optional `FromStr`, failing clearly on unknown values) and `link_id` (optional UUID string):
     - If `link_type` is `None` and `link_id` is `Some(_)`, fail with `"`link_id` requires `link_type`"`.
     - If `link_type` is `Some(NotificationLinkType::Job)` and `link_id` is `None`, default `link_id = Some(ctx.job_id)`.
     - If `link_type` is `Some(Invoice | Package | Event)` and `link_id` is `None`, fail with `"`link_id` is required when `link_type` is `<type>`"`.
   - Persist the notification via `ctx.domain.notifications.create(...)` (passing `job_id: Some(ctx.job_id)`). If persistence fails, return `NodeOutcome::fail(...)`.
   - Best-effort UnifiedPush wake-up delivery:
     - Load active endpoints via `ctx.domain.notifications.list_active_push_records().await`.
     - For each device, send an HTTP `POST` to `device.endpoint` with a **10-second timeout**, `Content-Type: application/json`, and minimal wake-up JSON payload:
       ```json
       { "type": "wake", "notification_id": "<uuid>" }
       ```
       (Never include `title` or `body` in the push payload so sensitive data never touches a third-party UnifiedPush distributor.)
     - Handle responses per device:
       - `2xx`: clear `last_error` if previously set, increment `delivered_count`.
       - `404 Not Found` or `410 Gone`: automatically prune dead registration via `ctx.domain.notifications.prune_push_device(device.id).await`, increment `failed_count`, log at `info`.
       - Any other HTTP status or transport error: record truncated error message via `ctx.domain.notifications.record_push_error(device.id, Some(&msg)).await`, increment `failed_count`, log at `warn` (without logging the full endpoint URL path).
     - Return `NodeOutcome::next("ok", ...)` with `notification_id`, `delivered_count`, and `failed_count` regardless of whether 0 devices were registered or some/all endpoints failed.

### 2. Tests (`crates/caviar-nodes/tests/notify_node.rs` or in `domain_nodes.rs`)

Using `wiremock::MockServer`:
1. **No registered devices**: `notify` succeeds (`ok`), inserts row in `notifications` with `delivered_count = 0`, `failed_count = 0`, and `job_id` set.
2. **UnifiedPush wake-up ping**: Register two devices pointing to `wiremock` endpoints; run `notify` with `severity: "action"` and `link_type: "job"` (omitting `link_id`):
   - Asserts `link_id` automatically defaults to `ctx.job_id`.
   - Asserts both endpoints receive `POST` with JSON `{"type":"wake","notification_id":"..."}` and **do not** contain the notification's `title` or `body` text.
   - Asserts `delivered_count == 2`, `failed_count == 0`.
3. **Dead endpoint pruning (`404` / `410`) & partial failure (`500`)**:
   - One device returns `200`, one returns `410 Gone`, one returns `500`:
   - Node still succeeds on `ok` with `delivered_count == 1`, `failed_count == 2`.
   - The `410` device is deleted from `push_devices`; the `500` device remains with `last_error` populated.
4. **Validation errors**:
   - Invalid `severity`, invalid `link_type`, `link_id` without `link_type`, `link_type: "invoice"` without `link_id`, or non-UUID `link_id` all fail cleanly without inserting a notification.

### 3. Documentation (`docs/nodes/notify.md` & `docs/nodes/README.md`)

1. Create `docs/nodes/notify.md` following the style of `docs/nodes/telegram.md`:
   - Inputs table (`title`, `body`, `severity`, `link_type`, `link_id`), output fields (`notification_id`, `delivered_count`, `failed_count`), privacy note explaining UnifiedPush wake-up pings, and a practical example (e.g., notifying before `await_validation` with `link_type: "job"` so tapping the notification opens the approval prompt directly in the Android app).
2. Add the `notify` row under **IO & External** in `docs/nodes/README.md` (and update the node count in `README.md` if it lists an explicit count, e.g., 35 → 36).

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
