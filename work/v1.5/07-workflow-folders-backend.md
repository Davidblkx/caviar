# Task 07: Workflow Folders Backend & Global Name Uniqueness

## Dependencies
None.

## Goal
Add backend storage and REST API support for nested workflow folders (visual organization only; sub-workflows still reference by `workflow_id`) and enforce globally unique workflow names at the API layer:
1. SQLite migration **`0008_workflow_folders.sql`**: `workflow_folders` table (`id`, `name`, `parent_id`, `created_at`, `updated_at`) + `workflows.folder_id` column.
2. Folder CRUD endpoints under `/api/v1/workflow-folders`:
   - `GET /api/v1/workflow-folders` — list all folders (ordered by name).
   - `POST /api/v1/workflow-folders` — create folder (validates non-empty name, valid `parent_id` if given, no duplicate sibling name).
   - `PUT /api/v1/workflow-folders/{id}` — rename and/or move folder to a new `parent_id` (rejects self-parenting or cycles into descendants, rejects duplicate sibling name).
   - `DELETE /api/v1/workflow-folders/{id}` — atomically moves all workflows **and** subfolders inside the deleted folder up to the deleted folder's `parent_id` (or root `NULL`), auto-suffixing any subfolder name if it would collide with an existing sibling in the parent folder, then deletes the folder.
3. Lightweight move endpoint `PATCH /api/v1/workflows/{id}/folder` (so drag-and-drop and "Move to folder" in `WorkflowList` don't need to fetch & re-PUT the entire workflow graph!).
4. Add `folder_id: Option<Uuid>` to `WorkflowSummaryDto`, `WorkflowDto`, `WorkflowInput`, `WorkflowRecord`, and `WorkflowRow`.
5. Enforce case-insensitive global uniqueness of `workflows.name` on `POST /api/v1/workflows` and `PUT /api/v1/workflows/{id}` (returns `409 Conflict` with code `duplicate_workflow_name`), **without** adding a SQLite `UNIQUE` index on `workflows.name` so existing databases with duplicate drafts never fail migration.

---

## Part 1: SQLite Migration (`crates/caviar-storage/migrations/0008_workflow_folders.sql`)

Create `crates/caviar-storage/migrations/0008_workflow_folders.sql`:

```sql
-- Nested folders for visually organizing workflows. Workflow references (for_each,
-- invoke_workflow) remain by workflow_id. Deleting a folder reparents its direct
-- workflows and subfolders to the deleted folder's parent_id in application code;
-- ON DELETE SET NULL acts as a safe fallback.

CREATE TABLE workflow_folders (
    id         TEXT PRIMARY KEY NOT NULL,
    name       TEXT NOT NULL,
    parent_id  TEXT REFERENCES workflow_folders (id) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_workflow_folders_parent ON workflow_folders (parent_id);

ALTER TABLE workflows
    ADD COLUMN folder_id TEXT REFERENCES workflow_folders (id) ON DELETE SET NULL;

CREATE INDEX idx_workflows_folder ON workflows (folder_id);
```

---

## Part 2: Protocol DTOs (`crates/caviar-protocol/src/workflows.rs`)

1. Add `folder_id` to `WorkflowSummaryDto`, `WorkflowDto`, and `WorkflowInput`:
   ```rust
   /// Optional folder for visual organization (`None` = root).
   #[serde(default, skip_serializing_if = "Option::is_none")]
   pub folder_id: Option<Uuid>,
   ```
   (On `WorkflowInput`, omit `skip_serializing_if` or keep `#[serde(default)]` so explicit `folder_id: null` clearly moves a workflow back to root.)
2. Add folder DTOs:
   ```rust
   #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
   pub struct WorkflowFolderDto {
       pub id: Uuid,
       pub name: String,
       #[serde(default, skip_serializing_if = "Option::is_none")]
       pub parent_id: Option<Uuid>,
       pub created_at: DateTime<Utc>,
       pub updated_at: DateTime<Utc>,
   }

   #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
   pub struct WorkflowFolderInput {
       pub name: String,
       #[serde(default)]
       pub parent_id: Option<Uuid>,
   }

   #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
   pub struct MoveWorkflowFolderRequest {
       /// Target folder ID, or `null` to move the workflow to root.
       #[serde(default)]
       pub folder_id: Option<Uuid>,
   }
   ```

---

## Part 3: Storage Layer (`crates/caviar-storage/src/workflows.rs` & `crates/caviar-core/src/workflow.rs`)

### 1. Update `WorkflowRow` & `WorkflowRepo` (`crates/caviar-storage/src/workflows.rs`)
- Add `pub folder_id: Option<Uuid>` to `WorkflowRow`, include `folder_id` in `COLUMNS`, `from_row`, `create`, and `update`.
- Add helper methods on `WorkflowRepo`:
  - `pub async fn name_exists(&self, name: &str, exclude_id: Option<Uuid>) -> Result<bool, StorageError>`
    - Query:
      ```sql
      SELECT EXISTS(
          SELECT 1 FROM workflows
          WHERE lower(trim(name)) = lower(trim(?1))
            AND (?2 IS NULL OR id != ?2)
      )
      ```
  - `pub async fn set_folder(&self, id: Uuid, folder_id: Option<Uuid>, now: DateTime<Utc>) -> Result<bool, StorageError>`
    - `UPDATE workflows SET folder_id = ?, updated_at = ? WHERE id = ?`

### 2. Add `WorkflowFolderRow` & `WorkflowFolderRepo` (`crates/caviar-storage/src/workflows.rs`)
```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowFolderRow {
    pub id: Uuid,
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
```
Methods on `WorkflowFolderRepo`:
- `list(&self) -> Result<Vec<WorkflowFolderRow>, StorageError>` — `ORDER BY name COLLATE NOCASE, id`.
- `get(&self, id: Uuid) -> Result<Option<WorkflowFolderRow>, StorageError>`.
- `exists(&self, id: Uuid) -> Result<bool, StorageError>`.
- `sibling_name_exists(&self, parent_id: Option<Uuid>, name: &str, exclude_id: Option<Uuid>) -> Result<bool, StorageError>`
  - Case-insensitive trimmed check within the same `parent_id` (`(parent_id IS NULL AND ?1 IS NULL) OR parent_id = ?1`).
- `is_descendant(&self, ancestor_id: Uuid, candidate_id: Uuid) -> Result<bool, StorageError>`
  - Walk parent links starting from `candidate_id` up to root (guarded by a visited set / max hops to be safe); returns `true` if `ancestor_id` is encountered (including `ancestor_id == candidate_id`).
- `create(&self, row: &WorkflowFolderRow) -> Result<(), StorageError>`.
- `update(&self, id: Uuid, name: &str, parent_id: Option<Uuid>, now: DateTime<Utc>) -> Result<bool, StorageError>`.
- `delete_and_reparent(&self, id: Uuid, now: DateTime<Utc>) -> Result<bool, StorageError>`:
  - Runs inside `caviar_storage::begin_write(&self.pool).await?`:
    1. Load the folder's `parent_id`; if missing return `Ok(false)`.
    2. Move all direct workflows:
       `UPDATE workflows SET folder_id = ?1, updated_at = ?2 WHERE folder_id = ?3`
    3. Load all direct child subfolders (`SELECT id, name FROM workflow_folders WHERE parent_id = ?1`) and existing sibling names in `parent_id` (`SELECT lower(trim(name)) FROM workflow_folders WHERE ((?1 IS NULL AND parent_id IS NULL) OR parent_id = ?1) AND id != ?2`).
    4. For each direct child subfolder:
       - If its lowercased trimmed name collides with an existing sibling in `parent_id` (or an already-moved child), append ` (2)`, ` (3)`, … until unique in that parent.
       - `UPDATE workflow_folders SET parent_id = ?1, name = ?2, updated_at = ?3 WHERE id = ?4`.
    5. `DELETE FROM workflow_folders WHERE id = ?1`.
    6. Commit and return `Ok(true)`.

### 3. Update `WorkflowRecord` (`crates/caviar-core/src/workflow.rs`)
- Add `pub folder_id: Option<Uuid>` to `WorkflowRecord` and wire it in `from_row` and `into_row`.
- Update all struct literal test helpers constructing `WorkflowRecord` / `WorkflowRow` (the same locations that set `input_type_id: None`):
  - `crates/caviar-core/tests/dag_validation.rs`
  - `crates/caviar-core/tests/engine_integration.rs`
  - `crates/caviar-nodes/tests/common/mod.rs`
  - `crates/caviar-server/tests/catalog_api_test.rs`
  - `crates/caviar-server/tests/finance_api_test.rs`
  - `crates/caviar-server/tests/packages_api_test.rs`
  - `crates/caviar-storage/src/workflows.rs` (unit tests)

---

## Part 4: HTTP API (`crates/caviar-server/src/workflows_api.rs`)

### 1. Update Workflow Handlers
- Add `folder_repo(state: &AppState) -> WorkflowFolderRepo`.
- Validate `folder_id` on `create_workflow` and `update_workflow` via `check_folder_id`: if `Some(fid)` and `!folder_repo.exists(fid).await?`, return `422 invalid_input` (`"folder_id refers to unknown folder {fid}"`).
- Validate workflow name uniqueness on `create_workflow` (`exclude_id = None`) and `update_workflow` (`exclude_id = Some(id)`):
  - If `repo(&state).name_exists(&record.name, exclude_id).await?`, return:
    ```rust
    Err(ApiError::new(
        StatusCode::CONFLICT,
        "duplicate_workflow_name",
        format!("A workflow named `{}` already exists", record.name),
    ))
    ```
- Wire `folder_id` into `build_record`, `summary`, and `workflow_dto`.
- Add `PATCH /workflows/{id}/folder` (`move_workflow_folder`, `RequireFull`):
  - Validates `req.folder_id` exists if `Some`.
  - Calls `repo(&state).set_folder(id, req.folder_id, time::now()).await?`; returns `404` if workflow not found.
  - Returns `200 OK` with updated `WorkflowSummaryDto`.

### 2. Add Folder Endpoints
Register on `workflows_api::routes()`:
- `GET /workflow-folders` (`RequireRead`) → `200 Vec<WorkflowFolderDto>`
- `POST /workflow-folders` (`RequireFull`) → `201 WorkflowFolderDto`
  - Trims `name`; rejects empty (`422`).
  - Checks `parent_id` exists if `Some` (`422`).
  - Checks `!folder_repo.sibling_name_exists(parent_id, &name, None)` else `409 duplicate_folder_name`.
- `PUT /workflow-folders/{id}` (`RequireFull`) → `200 WorkflowFolderDto`
  - Verifies folder exists (`404`).
  - Trims `name`; rejects empty (`422`).
  - If `parent_id == Some(id)` or `folder_repo.is_descendant(id, parent_id).await?` → `422 invalid_input` (`"cannot move a folder into itself or one of its subfolders"`).
  - Verifies `parent_id` exists if `Some` (`422`).
  - Checks `!folder_repo.sibling_name_exists(parent_id, &name, Some(id))` else `409 duplicate_folder_name`.
  - Updates and returns `WorkflowFolderDto`.
- `DELETE /workflow-folders/{id}` (`RequireFull`) → `204 No Content` (or `404` if not found) via `delete_and_reparent`.

Regenerate OpenAPI & TypeScript client types:
```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)
```

---

## Tests to Write

1. **Storage unit tests (`crates/caviar-storage/src/workflows.rs`)**:
   - Create nested folders `Root → Finance → Invoices`, put workflow W in `Invoices` and subfolder `Archive` in `Invoices`.
   - Delete `Invoices` → verify W's `folder_id` becomes `Finance.id` and `Archive.parent_id` becomes `Finance.id`.
   - Delete `Finance` → verify both W and `Archive` move to `None` (root).
   - Sibling name collision on delete-reparent: `Finance` has subfolder `Sub` AND `Root` already has `Sub` → deleting `Finance` moves `Sub` to root renamed `"Sub (2)"`.
   - `is_descendant` detects self and multi-level descendants.
2. **HTTP integration tests (`crates/caviar-server/tests/workflows_jobs_api_test.rs`)**:
   - Folder CRUD (`POST`, `GET`, `PUT` rename & reparent, `DELETE` reparenting workflows & subfolders).
   - Cycle prevention on `PUT /workflow-folders/{id}` (moving parent into child or self → `422`).
   - Duplicate sibling folder name → `409`; same folder name under different parents → `201`.
   - Create workflow in a folder, move workflow with `PATCH /workflows/{id}/folder` to another folder and back to `null` (root), reject unknown `folder_id` (`422`).
   - Global workflow name uniqueness (case-insensitive): creating or renaming a workflow to an existing name (even in a different folder!) → `409 duplicate_workflow_name`; saving a workflow keeping its own name → `200`.

---

## Files to Touch
- `crates/caviar-storage/migrations/0008_workflow_folders.sql` (new)
- `crates/caviar-protocol/src/workflows.rs`
- `crates/caviar-storage/src/workflows.rs`
- `crates/caviar-core/src/workflow.rs`
- `crates/caviar-server/src/workflows_api.rs`
- Test fixtures constructing `WorkflowRow` / `WorkflowRecord` (listed in Part 3)
- `crates/caviar-server/tests/workflows_jobs_api_test.rs`
- `web/openapi.json` (generated)
- `web/src/api/schema.d.ts` (generated)

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun install --frozen-lockfile && bun --bun run gen:api && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
