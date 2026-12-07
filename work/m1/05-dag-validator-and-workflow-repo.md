# M1.5 — DAG Workflow Validator, Repository & Node/Event Catalogs

## Goal
Implement `WorkflowDefinition`, static DAG & expression validator, SQLite `WorkflowRepository`, the `EventCatalog` (built-in system/domain events + custom events discovered from workflows), and the `GET /api/v1/nodes/catalog` and `GET /api/v1/events/catalog` endpoints.

## Prerequisites
- M1.4

## Files to Create / Modify
- **Modify**: `crates/caviar-protocol/src/lib.rs`, `crates/caviar-storage/src/lib.rs`, `crates/caviar-core/src/lib.rs`, `crates/caviar-server/src/lib.rs`
- **Create**:
  - `crates/caviar-protocol/src/workflows.rs`
  - `crates/caviar-storage/src/workflows.rs`
  - `crates/caviar-core/src/workflow.rs` (definitions + DAG validator)
  - `crates/caviar-core/src/events.rs` (event catalog + built-in event schemas)
  - `crates/caviar-server/src/catalog_api.rs`
  - `crates/caviar-core/tests/dag_validation.rs`

## Detailed Specification

1. **Workflow Definition (`crates/caviar-core/src/workflow.rs`)**:
   - `WorkflowStatus`: `Active | Inactive | Invalid`.
   - `NodeUiPosition`: `{ x: f64, y: f64 }`.
   - `WorkflowNode`: `{ id: String, label: String, node_key: String, input: RRValue, branches: HashMap<String, String>, retry_override: Option<RetryPolicy>, ui: NodeUiPosition }`.
   - `WorkflowDefinition`: `{ entry_node_id: Option<String>, nodes: HashMap<String, WorkflowNode> }`.
   - `WorkflowRecord`: `{ id: Uuid, name: String, description: String, status: WorkflowStatus, validation_errors: Vec<ValidationIssue>, cron: Option<String>, subscribed_events: Vec<String>, definition: WorkflowDefinition, created_at, updated_at }`.
   - `ValidationIssue`: `{ node_id: Option<String>, field: Option<String>, message: String }`.

2. **Static DAG Validator (`validate_workflow`)**:
   - Checks:
     1. Workflow has at least 1 node.
     2. Every `node.id` matches its map key and is a valid identifier (`[a-zA-Z_][a-zA-Z0-9_-]*`, not starting with `$`).
     3. Entry node resolution:
        - If `entry_node_id` is `Some(id)`, verify `id` exists in `nodes`.
        - Else if there are nodes with `node_key == "start"`: must be exactly 1.
        - Else count nodes with in-degree `0`: must be exactly 1.
        - Returns the resolved `entry_node_id` on success.
     4. Every `node_key` exists in `NodeRegistry`.
     5. Every required `NodeField` of that node is present and non-`None` in `node.input`.
     6. Template syntax in `node.input` passes `validate_template`.
     7. For `node_key == "switch"`, every `case.expr` passes `parse_expr`.
     8. Every key in `node.branches` is either `"on_error"` or exists in `registered_node.branches(&node.input)`.
     9. Every target value in `node.branches` exists in `definition.nodes` and is not a self-loop.
     10. **Cycle detection**: Kahn's topological sort / DFS confirms the graph is a strict DAG (zero cycles).
     11. If `cron` is `Some(expr)`, validate 5-field cron expression using the `cron` (or `croner`) crate (add to workspace `Cargo.toml` here!).
     12. Subscribed events: no empty strings; warn/error if subscribing to a reserved prefix (`system.*`, `finance.*`, `packages.*`) that isn't in the built-in event catalog!
   - **Startup Audit**: `audit_workflows_on_startup(repo, registry, catalog)`: loads all workflows; any `Active` workflow that fails validation is automatically marked `Invalid` with its `validation_errors_json` persisted and logged at `WARN` level.

3. **Event Catalog (`crates/caviar-core/src/events.rs`)**:
   - `EventCatalogEntry`: `{ name: String, category: String ("system" | "finance" | "packages" | "custom"), description: String, payload_fields: Vec<NodeField> }`.
   - Built-in entries (with exact payload `NodeField` schemas):
     - `system.job.waiting_user`, `system.job.failed`, `system.proton.auth_error`
     - `finance.invoice.created`, `finance.invoice.updated`, `finance.invoice.paid`, `finance.invoice.deleted`
     - `finance.ledger.created`, `finance.ledger.updated`, `finance.ledger.deleted`
     - `finance.budget.created`, `finance.budget.updated`
     - `packages.package.created`, `packages.package.updated`, `packages.package.delivered`, `packages.package.deleted`
   - Dynamic discovery: scans saved workflows' `emit_event` nodes (`input.events`) to append any custom event names so the UI can autocomplete custom events across workflows too!

4. **Repository (`crates/caviar-storage/src/workflows.rs`)**:
   - `WorkflowRepo`: `create`, `update`, `get(id)`, `list()`, `delete(id)`, `list_active_by_event(event_name)`, `list_active_with_cron()`, `set_status_and_errors(id, status, errors)`.

5. **Catalog Endpoints (`crates/caviar-server/src/catalog_api.rs`)**:
   - `GET /api/v1/nodes/catalog` (`RequireRead`) → returns all registered nodes (key, name, category, description, inputs, default branches, default retry policy).
   - `GET /api/v1/events/catalog` (`RequireRead`) → returns built-in + discovered custom events with payload schemas.

## Edge Cases & Gotchas
- Choose a lightweight, well-maintained 5-field cron parser crate (e.g. `croner` supports standard 5-field cron `min hour dom month dow` directly, unlike `cron` crate which requires 6–7 fields!). Double-check the crate's 5-field support in unit tests.
- Saving a draft workflow with validation issues MUST succeed when `status` is `Inactive` or `Invalid`, storing `validation_errors_json`; only activating (`status = Active`) rejects invalid graphs with `422 Unprocessable Entity`.

## Tests Required
- `dag_validation.rs`:
  1. Valid linear & branching DAG passes (both with explicit `Start`/`End` and implicit start/end).
  2. Direct cycle (`A -> B -> A`) and self-loop (`A -> A`) fail validation.
  3. Unknown `node_key`, unknown branch key, missing required input, invalid `Switch` expr, invalid `{{` template, invalid 5-field cron, and unknown `system.nonexistent` subscription all return targeted `ValidationIssue`s.
  4. Multiple root nodes without `entry_node_id` fail; setting `entry_node_id` resolves cleanly.
  5. `audit_workflows_on_startup` flips a broken `Active` workflow to `Invalid`.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M1.5** in `work/index.md`.
