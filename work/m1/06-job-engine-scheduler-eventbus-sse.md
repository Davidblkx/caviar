# M1.6 — Durable Job Runner, Cron Scheduler, Transactional Event Bus & SSE Hub

## Goal
Build the heart of Caviar v1.0: SQLite job/history/dedup repositories, workflow snapshotting, transactional event dispatch with loop protection, the Tokio bounded worker loop (retries, `on_error`, `WaitingUser`, `WaitingTime`, crash recovery, DLQ retry modes), cron scheduler, and SSE real-time stream (`GET /api/v1/stream`).

## Prerequisites
- M1.5

## Files to Create / Modify
- **Modify**: `crates/caviar-protocol/src/lib.rs`, `crates/caviar-storage/src/lib.rs`, `crates/caviar-core/src/lib.rs`, `crates/caviar-server/src/lib.rs`, `crates/caviar-server/src/main.rs`
- **Create**:
  - `crates/caviar-protocol/src/jobs.rs`
  - `crates/caviar-protocol/src/sse.rs`
  - `crates/caviar-storage/src/jobs.rs` (JobRepo + JobHistoryRepo)
  - `crates/caviar-storage/src/dedup.rs` (DedupRepo)
  - `crates/caviar-core/src/sse.rs` (broadcast hub for SSE events)
  - `crates/caviar-core/src/event_bus.rs` (transactional dispatcher + loop guard)
  - `crates/caviar-core/src/engine.rs` (JobRunner worker loop + CronScheduler + crash recovery)
  - `crates/caviar-server/src/sse_api.rs` (`GET /api/v1/stream`)
  - `crates/caviar-core/tests/engine_integration.rs`

## Detailed Specification

1. **Repositories (`crates/caviar-storage/src/jobs.rs` & `dedup.rs`)**:
   - `JobRepo`:
     - `insert_in_tx(tx: &mut SqliteConnection, job: &NewJob) -> Result<()>` (CRITICAL: accepts a transaction connection so event bus & domain mutations commit atomically!)
     - `reset_running_to_ready() -> Result<u64>` (crash recovery on startup).
     - `claim_next_ready(now: DateTime<Utc>) -> Result<Option<JobRecord>>` (atomically finds earliest `ready` job OR `waiting_retry`/`waiting_time` job with `next_run_at <= now`, updates `status = 'running'`, returns it).
     - `get(id)`, `list(filter)` (filter by status, workflow_id, pagination), `count_waiting_user() -> Result<i64>`.
     - `update_step_in_tx(tx, ...)` (advances `current_node_id`, resets `attempt = 0`, appends trace, updates `results_json`, sets `status = 'ready'`).
     - `set_waiting_user_in_tx(tx, id, prompt_json, trace_json)`.
     - `set_waiting_time(id, wake_at, next_node_id, results_json, trace_json)`.
     - `set_waiting_retry(id, attempt, next_run_at, last_error, trace_json)`.
     - `set_failed_in_tx(tx, id, last_error, trace_json)`.
     - `resume_waiting_user(id, resume_payload_json) -> Result<bool>` (only succeeds if currently `waiting_user`; transitions to `ready`).
     - `retry_failed_step(id)` (resets `status = 'ready'`, `attempt = 0`, `last_error = None` using existing snapshot).
     - `restart_failed_on_latest(id, latest_snapshot_json, entry_node_id)` (resets `current_node_id`, `results_json = '{}'`, `trace_json = '[]'`, `attempt = 0`, `status = 'ready'`).
     - `archive_to_history_in_tx(tx, job_id, final_status, output_json, last_error)` (inserts `job_history` + deletes from `jobs` atomically!).
     - `list_history(filter)` & `get_history(id)`.
   - `DedupRepo`:
     - `check_and_insert(scope, key, metadata_json, expires_at) -> Result<bool>` (returns `true` if new & inserted, `false` if already present and not expired; prunes expired row if matching key expired).
     - `list(scope?, limit, offset)`, `delete(scope, key)`.

2. **Transactional Event Bus (`crates/caviar-core/src/event_bus.rs`)**:
   - `EventDispatcher`:
     - `pub async fn dispatch_in_tx(&self, tx: &mut SqliteConnection, events: &[EmittedEvent], parent: Option<EventOrigin>) -> Result<Vec<Uuid>, EngineError>`:
       - `EventOrigin { correlation_id: Uuid, event_depth: u8, source_workflow_id: Option<Uuid> }`.
       - Computes `next_depth = parent.map_or(0, |p| p.event_depth + 1)`.
       - Reads `max_event_depth` from `ConfigStore` (default `5`). If `next_depth > max_event_depth`, logs warning and skips spawning (does not fail the transaction!).
       - For each event, loads `Active` workflows subscribed to `event.name` (from `tx`).
       - Loop guard: skips spawning if `workflow.id` already ran under the same `correlation_id` (check `jobs` + `job_history` for `(correlation_id, workflow_id)`).
       - Snapshots `workflow.definition` into `NewJob { id: Uuid::now_v7(), trigger_kind: Event, trigger_source: event.name, correlation_id, event_depth: next_depth, input: event.data, ... }` and calls `JobRepo::insert_in_tx`.
     - After transaction commits, caller calls `dispatcher.notify_worker()` (`tokio::sync::Notify::notify_waiters()`).

3. **Worker Loop & Execution Semantics (`crates/caviar-core/src/engine.rs`)**:
   - Startup: calls `JobRepo::reset_running_to_ready()`.
   - Worker loop (runs until `CancellationToken` cancelled):
     - Acquires permit from `Semaphore` (sized from `engine.max_concurrent_jobs`, dynamically respected or updated on config change).
     - Calls `claim_next_ready(Utc::now())`.
     - If `None`: waits on `tokio::select! { _ = notify.notified() => {}, _ = tokio::time::sleep(Duration::from_secs(5)) => {}, _ = cancel.cancelled() => break }`.
     - If `Some(job)`: spawns task holding the permit, executes **one node step** (`execute_single_step`):
       1. Deserialize `job.workflow_snapshot_json` → find `current_node_id`.
       2. Look up `Node` in `NodeRegistry`.
       3. Resolve `WorkflowNode.input` via `interpolate::resolve_value`. If interpolation fails → treat as `NodeOutcome::Fail`.
       4. Run `node.run(&ctx, resolved_input).await`, recording start/end timestamps & duration into a `NodeTraceEntry`.
       5. Handle `NodeOutcome`:
          - `Next { branch, value, events }`:
            - Record `results[node_id] = { branch, value }`.
            - Look up `next_id = step.branches.get(&branch)`.
            - In ONE SQLite transaction:
              - Dispatch `events` via `EventDispatcher::dispatch_in_tx`.
              - If `Some(next_id)` → `JobRepo::update_step_in_tx(..., next_id)`.
              - Else (unconnected terminal branch) → `JobRepo::archive_to_history_in_tx(..., Completed, value, None)`.
            - Commit → notify worker, apply workspace retention policy on completion, broadcast SSE event.
          - `Complete { value, events }`: same terminal path as unconnected branch.
          - `WaitUser { prompt }`:
            - In ONE SQLite transaction: `set_waiting_user_in_tx` + dispatch `system.job.waiting_user` event!
            - Commit → notify worker + broadcast SSE `job.waiting_user`.
          - `WaitUntil { wake_at, branch, value }`:
            - Advance `results[node_id]`, set `current_node_id` to branch target (or mark ready to complete if unconnected), set `status = 'waiting_time'` and `next_run_at = wake_at`.
          - `Retry { reason, after }`:
            - Compute effective `RetryPolicy` (`step.retry_override.unwrap_or_else(|| node.default_retry_policy())`).
            - If `job.attempt + 1 <= policy.max_attempts`: compute `delay = after.unwrap_or_else(|| policy.delay_for_attempt(job.attempt + 1))`, call `set_waiting_retry`.
            - Else: fall through to permanent failure handler below!
          - `Fail { reason }` (or retries exhausted):
            - If `step.branches.get("on_error")` is `Some(err_target)`:
              - Store `results[node_id] = { branch: "on_error", value: rr_value!({ error: reason, node_id, attempts: job.attempt }) }` and advance to `err_target`!
            - Else:
              - In ONE SQLite transaction: `set_failed_in_tx` + dispatch `system.job.failed` event!
              - Commit → notify worker + broadcast SSE `job.failed` (workspace preserved for DLQ inspection!).
   - **Cron Scheduler**:
     - Supervised Tokio task waking every 15s (or next-due instant), checking `Active` workflows with `cron`, firing at most once per cron minute (tracks last-fired minute per workflow in memory or `trigger_source`), creating jobs with `trigger_kind = Cron`.
   - **Graceful Shutdown**: cancels `CancellationToken`, awaits in-flight spawned tasks up to 15 seconds.

4. **SSE Hub & Route (`crates/caviar-core/src/sse.rs` + `crates/caviar-server/src/sse_api.rs`)**:
   - `SseHub` wrapping `tokio::sync::broadcast::Sender<SseEvent>` (capacity 256).
   - `SseEvent`: `JobUpdated`, `JobStep`, `JobWaitingUser`, `JobArchived`, `DomainChanged`.
   - `GET /api/v1/stream` (`RequireRead`): returns `axum::response::Sse` streaming JSON events with 15s keep-alive pings (`KeepAlive::default()`).

## Edge Cases & Gotchas
- When a `WaitingUser` job resumes, clear `resume_payload_json` after the node finishes that step so a subsequent node doesn't accidentally read stale resume data!
- Guard `system.job.failed` and `system.job.waiting_user` with the same `event_depth` + self-retrigger loop protection so a broken notification workflow subscribed to `system.job.failed` can NEVER infinite-loop!
- Workspace retention: `delete_on_success` deletes immediately on `Completed`/`Cancelled`; `keep_24h` lets periodic cleanup sweep remove workspaces after 24h; `keep_always` never deletes automatically.

## Tests Required
- `crates/caviar-core/tests/engine_integration.rs` (using lightweight mock `Node`s + in-memory SQLite):
  1. Multi-step linear & branching DAG executes end-to-end and archives to `job_history` + cleans workspace.
  2. Transient `NodeOutcome::Retry` retries and succeeds on attempt 2; exhausted retries transition to `Failed` (workspace preserved) and emit `system.job.failed`.
  3. Permanent `Fail` with wired `on_error` edge routes cleanly to the error-handler node instead of failing the job.
  4. `WaitUser` pauses job, emits `system.job.waiting_user`, resumes with `resume_payload`, and completes.
  5. `WaitUntil` pauses in `WaitingTime` and resumes once due.
  6. Editing a workflow while a job is paused in `WaitingUser` does NOT break the paused job (uses `workflow_snapshot_json`).
  7. Failed job manual retry: `step` uses old snapshot; `latest` restarts from entry node on updated workflow.
  8. Transactional event dispatch spawns subscribed workflow job; self-triggering cycle is blocked by loop guard & `max_event_depth`.
  9. Startup crash recovery resets stuck `running` job to `ready` and finishes it cleanly.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M1.6** in `work/index.md`.
