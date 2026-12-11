# Task 08: Durable Sub-Workflow `for_each` Engine & Node

## Dependencies
None (cleanly independent; pairs naturally with Task 04 Complex Types when sub-workflows have an `input_type_id`, and Task 09 adds the Studio/Jobs UI).

## Goal
Enable durable, multi-step array iteration without breaking Caviar's DAG-only workflow model:
- Add a **`for_each`** flow node that takes an array and a target sub-workflow ID.
- When executed, the engine spawns one durable **child job** per array element, pauses the parent job in a new **`waiting_children`** status, and automatically resumes the parent job with ordered collected results once all children reach a terminal state.
- Support configurable error handling (`fail_fast` vs `collect_all`) and cycle/depth protection.

---

## Part 1: SQLite Migration (`0007_for_each_child_jobs.sql`)

Create `crates/caviar-storage/migrations/0007_for_each_child_jobs.sql`:

1. Inspect `crates/caviar-storage/migrations/0001_initial_schema.sql:61-84` and `0004_debug_jobs.sql` to match the exact `jobs` table schema and `CHECK` constraint rebuild pattern already used in `0004_debug_jobs.sql`.
2. Update `jobs`:
   - Add `'waiting_children'` to `status CHECK (...)`.
   - Add columns:
     - `parent_job_id TEXT REFERENCES jobs(id) ON DELETE SET NULL` (or plain `TEXT`, since completed/archived parents move to `job_history` — **use plain `TEXT` with an index**, matching `correlation_id`, so archiving a parent never hits FK errors!)
     - `parent_node_id TEXT`
     - `item_index INTEGER`
     - `child_error_policy TEXT` (stores `"fail_fast"` | `"collect_all"` on the parent while waiting)
   - Create index: `CREATE INDEX idx_jobs_parent ON jobs (parent_job_id, parent_node_id);`
3. Update `job_history`:
   - Add `parent_job_id TEXT`, `parent_node_id TEXT`, `item_index INTEGER` (matching `jobs`, so archived child jobs keep their parent link and parent jobs can still read child outcomes after children finish/archive!).
   - Create index: `CREATE INDEX idx_job_history_parent ON job_history (parent_job_id, parent_node_id);`

---

## Part 2: Protocol & Storage Updates

1. **`crates/caviar-protocol/src/jobs.rs`**:
   - Add `WaitingChildren` (`"waiting_children"`) to `JobStatus`.
   - Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub parent_job_id: Option<Uuid>` and `#[serde(default, skip_serializing_if = "Option::is_none")] pub item_index: Option<i64>` to `JobSummaryDto` and `JobDetailDto`.
2. **`crates/caviar-storage/src/jobs.rs`**:
   - Update `JobRow` and `JobHistoryRow` to include `parent_job_id`, `parent_node_id`, `item_index`, `child_error_policy`.
   - Add query helpers:
     - `list_children_in_tx(tx, parent_job_id, parent_node_id)` — returns status, `item_index`, `last_error`, and final output (`results_json` / `output_json`) across both `jobs` AND `job_history` (critical because completed children may be archived to `job_history`!).
     - `list_children(parent_job_id)` — for the API / UI in Task 09.
     - `cancel_pending_children_in_tx(tx, parent_job_id, parent_node_id)` — cancels non-terminal siblings when `fail_fast` triggers.

---

## Part 3: Engine Support (`crates/caviar-core`)

1. **`crates/caviar-core/src/node.rs`**:
   - Add `ChildErrorPolicy`:
     ```rust
     #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
     #[serde(rename_all = "snake_case")]
     pub enum ChildErrorPolicy {
         FailFast,
         CollectAll,
     }
     ```
   - Add `NodeOutcome::SpawnChildren`:
     ```rust
     SpawnChildren {
         workflow_id: Uuid,
         items: Vec<RRValue>,
         on_item_error: ChildErrorPolicy,
     }
     ```
2. **`crates/caviar-core/src/engine.rs`**:
   - **Handling `NodeOutcome::SpawnChildren`** in `execute_single_step`:
     - If `items.is_empty()`: immediately advance along `"ok"` with:
       `{ results: [], errors: [], total: 0, succeeded: 0, failed: 0 }`.
     - Otherwise, inside the step's SQLite transaction:
       1. Load target `workflow_id`. If missing or `status == invalid` → `fail_step` (`"target workflow not found or invalid"`).
       2. **Cycle & depth guard** (reusing existing lineage mechanism from `event_bus.rs`):
          - Check `ancestor_workflows` does not contain `workflow_id` (prevents `A → A` and `A → B → A` infinite recursion).
          - Check `job.event_depth + 1 <= max_event_depth`.
          - If violated → `fail_step` with a clear error message.
       3. For each `(idx, item)` in `items.into_iter().enumerate()`:
          - Insert a new `ready` child job for `workflow_id` with:
            - `trigger_kind = TriggerKind::SubJob` (or `Event` / add `SubJob` variant — check `TriggerKind` CHECK constraint in `0001_initial_schema.sql`! If `TriggerKind` has a CHECK constraint, add `'sub_job'` in `0007_for_each_child_jobs.sql` as well).
            - `input_json = item`
            - `correlation_id = parent.correlation_id`
            - `event_depth = parent.event_depth + 1`
            - `ancestor_workflows_json` = parent ancestors + `parent.workflow_id`
            - `parent_job_id = Some(parent.id)`
            - `parent_node_id = Some(step.id.clone())`
            - `item_index = Some(idx as i64)`
       4. Update parent job: `status = 'waiting_children'`, `child_error_policy = on_item_error`, record a trace entry (`outcome: "waiting_children"`), and commit.
   - **Child Completion Hook (`on_child_terminal_in_tx`)**:
     - Call from `complete_job`, `fail_job`, and `cancel_job` (in the same DB transaction!) whenever the finishing job has `parent_job_id = Some(pid)` and `parent_node_id = Some(nid)`:
       1. Load parent job; if parent is not in `waiting_children` (e.g. already failed/cancelled via `fail_fast`), return early.
       2. Load all sibling children for `(pid, nid)` across `jobs` and `job_history`.
       3. **If `FailFast` and this child failed/cancelled**:
          - Cancel remaining non-terminal sibling jobs.
          - Fail the parent step via `fail_step` (so parent's `on_error` branch works if wired, otherwise fails parent job with `"child job #{idx} failed: {last_error}"`).
          - Return.
       4. **Check if all children are in a terminal state** (`completed`, `failed`, `cancelled`):
          - If any child is still non-terminal (`ready`, `running`, `waiting_retry`, `waiting_time`, `waiting_user`, `waiting_children`), return and wait.
          - Once all children are terminal:
            - Sort children by `item_index ASC`.
            - Build:
              - `results`: array of length `total` (each completed child's final output value, or `null` if that child failed under `collect_all`)
              - `errors`: array of `{ index, job_id, error }` for failed/cancelled children
              - `total`, `succeeded`, `failed` (integers)
            - Write `StoredNodeResult { branch: "ok", value: { results, errors, total, succeeded, failed } }` into parent's `results_json`.
            - Advance parent's `current_node_id` to the target of `step.branches.get("ok")` (or complete parent job if `"ok"` is unwired).
            - Set parent `status = 'ready'` (or `completed` if unwired) and clear `child_error_policy`.
   - **Parent Cancellation**:
     - When a `waiting_children` parent job is manually cancelled, also cancel its non-terminal child jobs in the same transaction.

---

## Part 4: `ForEach` Node (`crates/caviar-nodes/src/flow.rs`)

Add `ForEach` node in `crates/caviar-nodes/src/flow.rs` and register in `crates/caviar-nodes/src/lib.rs`:
- `key`: `"for_each"`
- `name`: `"For each"`
- `category`: `NodeCategory::Flow`
- `description`: `"Runs a sub-workflow for each element of an array, waits for all child jobs to finish, and collects their outputs in order."`
- **Inputs**:
  - `items` (required `T::Array`): Array to iterate over
  - `workflow_id` (required `T::String`): UUID of the sub-workflow to run per item
  - `item_field` (optional `T::String`): If set, wraps each element as `{ <item_field>: item, index, total, ...context }`. If omitted: when `item` is a `Map`, merges `context` into it (without overwriting item keys); when `item` is a scalar/array, wraps as `{ item, index, total, ...context }`.
  - `context` (optional `T::Map`): Extra key-value fields merged into every child job's `$input`
  - `on_item_error` (optional `T::String`, default `"fail_fast"`): `"fail_fast"` or `"collect_all"`
- **Branches**:
  - `"ok"` outputting:
    - `results` (`T::Array`, required): Ordered outputs of all child jobs
    - `errors` (`T::Array`, required): List of `{ index, job_id, error }` for failed children
    - `total` (`T::Int`, required)
    - `succeeded` (`T::Int`, required)
    - `failed` (`T::Int`, required)

---

## Files to Touch
- `crates/caviar-storage/migrations/0007_for_each_child_jobs.sql`
- `crates/caviar-protocol/src/jobs.rs`
- `crates/caviar-storage/src/jobs.rs`
- `crates/caviar-core/src/node.rs`
- `crates/caviar-core/src/engine.rs`
- `crates/caviar-nodes/src/flow.rs`
- `crates/caviar-nodes/src/lib.rs`
- `crates/caviar-server/src/jobs_api.rs` (map `parent_job_id`, `item_index`, `WaitingChildren`)

## Tests & Verification
Add integration tests in `crates/caviar-core/src/engine.rs` (or `crates/caviar-nodes/src/flow.rs`):
- Empty array completes immediately with `{ results: [], errors: [], total: 0, succeeded: 0, failed: 0 }`.
- 3-item array spawns 3 child jobs, pauses parent in `waiting_children`, resumes parent with ordered `results` `[r0, r1, r2]` once all 3 complete.
- `on_item_error: "fail_fast"` cancels remaining children and fails parent (or follows parent's `on_error` branch).
- `on_item_error: "collect_all"` waits for all children, puts `null` in `results[failed_idx]` and populates `errors`.
- Self-recursion (`A → A`) and indirect cycle (`A → B → A`) are rejected cleanly.
- Cancelling a `waiting_children` parent cancels its active children.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api
```
