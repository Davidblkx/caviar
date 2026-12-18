# Task 01: Workflow-Scoped Types — Migration, Storage, Core Validation & Runtime Scoping (#15)

## Dependencies
None.

## Goal
Extend `custom_types` so a type can be scoped to a single workflow (`workflow_id: Some(wf_id)`) instead of cluttering global types, while preserving strict isolation, safe cascade deletion, atomic promotion to global, and runtime enforcement:
1. SQLite migration **`0011_workflow_scoped_types.sql`**: add `workflow_id TEXT REFERENCES workflows (id) ON DELETE CASCADE` and index on `custom_types`.
2. Protocol DTO updates (`crates/caviar-protocol/src/types.rs` & `workflows.rs`):
   - Add `workflow_id: Option<Uuid>` to `CustomTypeDto` and `CustomTypeInput`.
   - Add `TypeListQuery`, `PromoteTypeRequest`, `DuplicateWorkflowRequest`, and `input_type_name: Option<String>` on `WorkflowSummaryDto`.
3. Storage layer (`crates/caviar-storage/`):
   - Wire `workflow_id` through `custom_types.rs` and add `list_for_scope` (`global`, `workflow_and_global`, `local_only`) and `set_scope` helpers.
   - Fix `type_folders::delete_and_reparent` to ignore workflow-local types (`t.workflow_id.is_none()`) so root folder deletion never collides with local types.
   - Update `workflows::validate_workflow_refs_in` to enforce `input_type_id` belongs to global (`workflow_id == None`) or the **same** workflow (`Some(wf_id)`).
4. Core service (`crates/caviar-core/src/custom_types.rs`) & runtime nodes (`crates/caviar-nodes/`):
   - Enforce scope invariants: local types cannot have `folder_id`; name uniqueness scoped to `(workflow_id, folder_id, name_key)`; reference hierarchy (Global → Global only; Local(W) → Global or Local(W)); `move_folder` rejects local types.
   - Add `CustomTypeService::promote_to_global(id, folder_id)` that atomically promotes `id` and all transitive nested local types it depends on into `folder_id`.
   - Add workflow-scoped runtime lookups (`compile_struct_schema_for_workflow`, `get_enum_options_for_workflow`) and call them from `gemini` and `gemini_decision` with `ctx.workflow_id`.

---

## Part 1: SQLite Migration (`crates/caviar-storage/migrations/0011_workflow_scoped_types.sql`)

Create `crates/caviar-storage/migrations/0011_workflow_scoped_types.sql`:
```sql
-- Optional workflow ownership for Complex Types.
-- NULL = global type (may live in `type_folders` and be shared across workflows).
-- Non-NULL = local to one workflow (cannot have a `folder_id`; deleted with the workflow).

ALTER TABLE custom_types
    ADD COLUMN workflow_id TEXT REFERENCES workflows (id) ON DELETE CASCADE;

CREATE INDEX idx_custom_types_workflow ON custom_types (workflow_id);
```

*(Because no table-level constraint is dropped, `ALTER TABLE ADD COLUMN` works cleanly without rebuilding `custom_types`. Mutual FKs between `workflows.input_type_id ON DELETE SET NULL` and `custom_types.workflow_id ON DELETE CASCADE` are safe and must be tested in `migrations_test.rs`.)*

---

## Part 2: Protocol DTOs (`crates/caviar-protocol/src/types.rs` & `workflows.rs`)

### 1. `crates/caviar-protocol/src/types.rs`
- On `CustomTypeDto`:
  ```rust
  /// Owning workflow for workflow-local types (`None` = global).
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub workflow_id: Option<Uuid>,
  ```
- On `CustomTypeInput`:
  ```rust
  /// Owning workflow for workflow-local types (`None` = global). Cannot be combined with `folder_id`.
  #[serde(default)]
  pub workflow_id: Option<Uuid>,
  ```
- Add query & promote DTOs:
  ```rust
  /// Query parameters for `GET /api/v1/types`.
  ///
  /// - No `workflow_id`: returns global types (`workflow_id IS NULL`).
  /// - `workflow_id` set (default `local_only = false`): returns global types plus that workflow's local types.
  /// - `workflow_id` set with `local_only = true`: returns only that workflow's local types.
  #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema, utoipa::IntoParams)]
  #[into_params(parameter_in = Query)]
  pub struct TypeListQuery {
      pub workflow_id: Option<Uuid>,
      #[serde(default)]
      pub local_only: bool,
  }

  /// Body of `POST /api/v1/types/{id}/promote`.
  #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
  pub struct PromoteTypeRequest {
      /// Target global folder (`None` = root).
      #[serde(default)]
      pub folder_id: Option<Uuid>,
  }
  ```

### 2. `crates/caviar-protocol/src/workflows.rs`
- On `WorkflowSummaryDto`:
  ```rust
  /// Qualified name of `input_type_id` (e.g. `email/result` or `Result`), if set.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub input_type_name: Option<String>,
  ```
- Add `DuplicateWorkflowRequest`:
  ```rust
  /// Optional body of `POST /api/v1/workflows/{id}/duplicate`.
  #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
  pub struct DuplicateWorkflowRequest {
      /// Explicit name for the duplicate; if omitted, auto-generates a unique `"Copy of <name>"`.
      #[serde(default)]
      pub name: Option<String>,
  }
  ```

---

## Part 3: Storage Layer (`crates/caviar-storage/`)

### 1. `crates/caviar-storage/src/custom_types.rs`
- Add `workflow_id` to `COLUMNS`, `from_row`, `create`, and `update` (note: `update` keeps `workflow_id` intact—changing scope happens via `promote_to_global`, or `set_scope` inside a transaction).
- Add filtered list helpers:
  - `pub async fn list_global(conn: &mut SqliteConnection) -> Result<Vec<CustomTypeDto>, StorageError>` (`WHERE workflow_id IS NULL ORDER BY name COLLATE NOCASE, id`)
  - `pub async fn list_for_workflow(conn: &mut SqliteConnection, workflow_id: Uuid, local_only: bool) -> Result<Vec<CustomTypeDto>, StorageError>`
    - When `local_only`: `WHERE workflow_id = ?`
    - Otherwise: `WHERE workflow_id IS NULL OR workflow_id = ?`
  - Keep existing `pub async fn list(conn)` returning every type (used internally inside write transactions for global reference checks and `delete`).
- Add `pub async fn set_scope(conn: &mut SqliteConnection, id: Uuid, workflow_id: Option<Uuid>, folder_id: Option<Uuid>, now: DateTime<Utc>) -> Result<bool, StorageError>`:
  - `UPDATE custom_types SET workflow_id = ?, folder_id = ?, updated_at = ? WHERE id = ?`
- Expose matching pool methods on `CustomTypeRepo` (`list_global`, `list_for_workflow`).

### 2. `crates/caviar-storage/src/type_folders.rs`
- **Bug prevention**: In `TypeFolderRepo::delete_and_reparent`, filter `types` to global types only (`t.workflow_id.is_none()`) when computing `taken` for `parent_id` and when selecting types to reparent! Otherwise deleting a top-level folder (`parent_id == None`) would see workflow-local types (which also have `folder_id == None`) as colliding names.

### 3. `crates/caviar-storage/src/workflows.rs`
- Add `InputTypeWrongWorkflow(Uuid)` variant to `WorkflowWriteError`:
  `#[error("`input_type_id` belongs to a different workflow")] InputTypeWrongWorkflow(Uuid)`
- Update `validate_workflow_refs_in(conn, wf_id: Uuid, input_type_id: Option<Uuid>, folder_id: Option<Uuid>)`:
  - When `input_type_id` is `Some(tid)`, load `ty = custom_types::get(conn, tid).await?`:
    - Missing → `UnknownInputType(tid)`
    - `ty.kind != Struct` → `InputTypeNotStruct(ty.name)`
    - `ty.workflow_id.is_some() && ty.workflow_id != Some(wf_id)` → `InputTypeWrongWorkflow(tid)`
  - Update `create_checked` (pass `row.id`) and `update_checked` (pass `row.id`) accordingly. Note: on `create_checked`, a brand-new `row.id` has no local types yet, so `ty.workflow_id != Some(row.id)` automatically rejects any other workflow's local type while allowing global types!
- Update `crates/caviar-server/src/workflows_api.rs` (`map_write_err`) to map `WorkflowWriteError::InputTypeWrongWorkflow` → `422 invalid_input` (and initialize `input_type_name: None` temporarily if Task 02 wires the resolved label, or wire it here—keeping the workspace compiling cleanly at the end of Task 01!).

---

## Part 4: Core Service (`crates/caviar-core/src/custom_types.rs`) & Runtime Nodes

### 1. Scope Validation Rules (`crates/caviar-core/src/custom_types.rs`)
- In `clean(input)`:
  - If `input.workflow_id.is_some() && input.folder_id.is_some()`, return `Err(invalid("workflow-local types cannot belong to a global folder"))`.
  - Preserve `workflow_id: input.workflow_id`.
- Add `check_workflow_exists(conn, workflow_id: Option<Uuid>) -> Res<()>`:
  - If `Some(wid)` and `caviar_storage::workflows::get_in(conn, wid).await?.is_none()`, return `Err(invalid(format!("`workflow_id` refers to unknown workflow {wid}")))`.
  - *(Ensure `caviar_storage::workflows::get_in` or `exists_in` is `pub` in `caviar-storage/src/workflows.rs`.)*
- Update `check_name_is_free(id, name, workflow_id, folder_id, types)`:
  - Compare `t.id != id && t.workflow_id == workflow_id && t.folder_id == folder_id && type_name_key(&t.name) == wanted`.
  - Conflict message:
    - If `workflow_id.is_some()`: `"a type named `{}` already exists in this workflow"`
    - Else: `"a type named `{}` already exists in this folder"`
- Update `validate_batch`:
  - Deduplicate keys by `(ty.workflow_id, ty.folder_id, type_name_key(&ty.name))` both within `batch` and against `existing`.
- Update `check_reference(owner_workflow_id: Option<Uuid>, label, kind, by_id)`:
  - After checking `target` exists and matches expected `kind`, enforce scope hierarchy:
    ```rust
    match (owner_workflow_id, target.workflow_id) {
        (_, None) => {} // anyone may reference a global type
        (Some(owner), Some(target_wf)) if owner == target_wf => {} // same-workflow local ref
        (None, Some(_)) => {
            return Err(invalid(format!(
                "field `{label}` cannot reference workflow-local type `{}` from a global type",
                target.name
            )));
        }
        (Some(_), Some(_)) => {
            return Err(invalid(format!(
                "field `{label}` cannot reference type `{}` from a different workflow",
                target.name
            )));
        }
    }
    ```
- In `CustomTypeService::update(id, input)`:
  - Preserve immutability of `workflow_id` on `PUT /types/{id}`: if `input.workflow_id != current.workflow_id`, return `Err(invalid("cannot change a type's workflow scope via update; use promote instead"))` — OR allow `input.workflow_id` omitted (`None`)? **Be careful**: `PUT` is full replacement; keeping `if current.workflow_id != input.workflow_id` explicit guarantees an accidental PUT without `workflow_id` never silently promotes a local type! (Document clearly so frontend `TypeFormDrawer` always sends `workflow_id: type.workflow_id ?? null`.)
- In `CustomTypeService::move_folder(id, folder_id)`:
  - If `current.workflow_id.is_some()`, return `Err(invalid("workflow-local types cannot be moved into global folders; promote the type to global first"))`.
- Add `CustomTypeService::list_filtered(&self, query: &TypeListQuery) -> Res<Vec<CustomTypeDto>>`:
  - `query.workflow_id == None` → `db::list_global`
  - `query.workflow_id == Some(wid)` → `db::list_for_workflow(conn, wid, query.local_only)`

### 2. Atomic `CustomTypeService::promote_to_global(&self, id: Uuid, folder_id: Option<Uuid>) -> Res<Vec<CustomTypeDto>>`
Inside `begin_write(&self.pool).await?`:
1. Load `all = db::list(&mut tx).await?`.
2. Find `root` by `id` or return `Err(DomainError::NotFound("type"))`.
3. If `root.workflow_id.is_none()`, return `Err(invalid("type is already global"))`.
4. `check_folder_exists(&mut tx, folder_id).await?;`
5. Collect the **transitive closure** of local types that `root` depends on (DFS/BFS following `references(&ty.fields)` where `target.workflow_id == root.workflow_id`, preserving deterministic order with `root` first and visited set to guard against loops):
   - Call this list `to_promote: Vec<&CustomTypeDto>`.
6. Check for name collisions in destination `(workflow_id = None, folder_id)`:
   - Existing global types in `folder_id`: build `existing_keys` of `type_name_key(&t.name)` for `t.workflow_id.is_none() && t.folder_id == folder_id`.
   - For each `ty` in `&to_promote`:
     - If `existing_keys.contains(&type_name_key(&ty.name))`, return `Err(DomainError::Conflict(format!("a global type named `{}` already exists in this folder", ty.name)))`.
   - *(Since all types in `to_promote` came from the same workflow, their names are already mutually distinct!)*
7. For each `ty` in `&to_promote`:
   - `db::set_scope(&mut tx, ty.id, None, folder_id, now).await?;`
8. Re-fetch promoted DTOs in `to_promote` order, commit tx, call `self.notify_changed()`, return `Ok(promoted)`.

### 3. Runtime Scope Checks in `caviar-core` & `caviar-nodes`
- In `crates/caviar-core/src/custom_types.rs`:
  - Add helper `check_visible_in_workflow(what: &str, ty: &CustomTypeDto, workflow_id: Option<Uuid>) -> Res<()>`:
    - If `ty.workflow_id.is_some() && ty.workflow_id != workflow_id`, return `Err(invalid(format!("{what} refers to type `{}` from a different workflow", ty.name)))`.
  - Add `compile_struct_schema_for_workflow(&self, what: &str, id: Uuid, workflow_id: Uuid) -> Res<Value>` and `get_enum_options_for_workflow(&self, what: &str, id: Uuid, workflow_id: Uuid) -> Res<Vec<EnumOptionSpec>>` (keeping existing methods for non-workflow callers if any).
- In `crates/caviar-nodes/src/gemini.rs`: call `ctx.domain.types.compile_struct_schema_for_workflow("`output_type_id`", id, ctx.workflow_id).await`.
- In `crates/caviar-nodes/src/gemini_decision.rs`: pass `ctx.workflow_id` into `resolve_questions` and call `types.get_enum_options_for_workflow(&what, type_id, workflow_id).await`.
- Update any test struct literals constructing `CustomTypeDto` / `WorkflowSummaryDto` (`crates/caviar-core/src/custom_types.rs`, `crates/caviar-nodes/src/gemini.rs`, `crates/caviar-server/src/workflows_api.rs`).

---

## Tests to Write

1. **Migration test (`crates/caviar-storage/tests/migrations_test.rs`)**:
   - Create workflow `W`, create local type `T` (`workflow_id = W`), set `W.input_type_id = T`, delete `W` → succeeds cleanly and `T` is cascade-deleted.
2. **Storage unit tests (`crates/caviar-storage/src/type_folders.rs` & `custom_types.rs`)**:
   - Deleting a top-level global type folder containing `Result` does **not** collide with a workflow-local type named `Result`.
   - `list_global` excludes local types; `list_for_workflow(w, false)` returns global + `w`'s local types (excluding another workflow `w2`'s local types); `list_for_workflow(w, true)` returns only `w`'s local types.
3. **Core unit tests (`crates/caviar-core/src/custom_types.rs`)**:
   - Two workflows can both have a local type named `Result`, and global root can also have `Result`.
   - Local type cannot have `folder_id`.
   - Global type referencing a local type → `Invalid`; Local(A) referencing Local(B) → `Invalid`; Local(A) referencing Global or Local(A) → `Ok`.
   - `promote_to_global` on local `Outer` (nesting local `Inner` and global `Shared`) atomically promotes both `Outer` and `Inner` into target folder, leaving `Shared` untouched.
   - `promote_to_global` rolls back completely with `Conflict` if `Inner`'s name already exists in the target folder.
   - `compile_struct_schema_for_workflow` and `get_enum_options_for_workflow` allow global + same-workflow local types and reject another workflow's local types.

---

## Files to Touch
- `crates/caviar-storage/migrations/0011_workflow_scoped_types.sql` (new)
- `crates/caviar-protocol/src/types.rs`
- `crates/caviar-protocol/src/workflows.rs`
- `crates/caviar-storage/src/custom_types.rs`
- `crates/caviar-storage/src/type_folders.rs`
- `crates/caviar-storage/src/workflows.rs`
- `crates/caviar-storage/tests/migrations_test.rs`
- `crates/caviar-core/src/custom_types.rs`
- `crates/caviar-nodes/src/gemini.rs`
- `crates/caviar-nodes/src/gemini_decision.rs`
- `crates/caviar-server/src/workflows_api.rs` (compile-safe mapping for `InputTypeWrongWorkflow` and `input_type_name: None`)

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
