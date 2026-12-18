# Task 03: Type Folders Backend & Per-Folder Type Name Uniqueness (#14)

## Dependencies
None.

## Goal
Add backend storage, validation, and REST API support for nested type folders—mirroring workflow folders (`work/v1.5/07-workflow-folders-backend.md`), with one key difference: **types may share the same name across different folders** (e.g., `email/result` and `finance/result`), while remaining unique (case-insensitively) within the same folder. All references to types (`workflows.input_type_id`, node `output_type_id`, `gemini`, `gemini_decision`, nested `Struct`/`EnumRef`) already use `Uuid`, so moving or renaming types/folders never breaks workflows:
1. SQLite migration **`0010_type_folders.sql`**: create `type_folders` table and rebuild `custom_types` (using the `-- no-transaction` + `PRAGMA foreign_keys = OFF` pattern from `0005`) to drop the global `UNIQUE` constraint on `custom_types.name` and add `folder_id`.
2. Storage layer `crates/caviar-storage/src/type_folders.rs`: `TypeFolderRow`, `TypeFolderRepo` (`list`, `get`, `create_checked`, `update_checked`, `delete_and_reparent`).
   - Deleting a folder atomically moves direct types and subfolders up to `parent_id` (or root).
   - Colliding subfolder names get ` (2)`, ` (3)`, … (matching `workflow_folders`).
   - Colliding type names get `_2`, `_3`, … (valid type identifier `[A-Za-z0-9_-]`, truncated to fit `MAX_NAME_LEN = 64`), moving non-colliding items first.
3. Update `custom_types` storage (`crates/caviar-storage/src/custom_types.rs`) and service (`crates/caviar-core/src/custom_types.rs`):
   - Add `folder_id: Option<Uuid>` to `CustomTypeDto` and `CustomTypeInput`.
   - Enforce **case-insensitive per-folder uniqueness** in `validate_custom_type`, `validate_batch`, and `move_folder`.
   - Validate `folder_id` exists in `type_folders` on create, batch create, update, and move.
   - Add `CustomTypeService::move_folder(id, folder_id)` and `CustomTypeService::notify_changed()`.
4. REST endpoints in `crates/caviar-server/src/types_api.rs`:
   - `GET /api/v1/type-folders`, `POST /api/v1/type-folders`, `PUT /api/v1/type-folders/{id}`, `DELETE /api/v1/type-folders/{id}`
   - `PATCH /api/v1/types/{id}/folder`
   - Emit SSE `DomainChanged { domain: "types" }` on type folder writes so clients live-refresh both types and type folders.

---

## Part 1: SQLite Migration (`crates/caviar-storage/migrations/0010_type_folders.sql`)

**CRITICAL**: `custom_types.name` currently has a column-level `UNIQUE` constraint (from `0006_custom_types.sql`), AND `workflows.input_type_id` has `REFERENCES custom_types (id) ON DELETE SET NULL`. Dropping `custom_types` with foreign keys enabled would wipe every workflow's `input_type_id`! Follow the exact `-- no-transaction` table-rebuild pattern from `crates/caviar-storage/migrations/0005_invoice_undefined_status.sql`:

Create `crates/caviar-storage/migrations/0010_type_folders.sql`:
```sql
-- no-transaction
-- Nested folders for organizing Complex Types, with per-folder name uniqueness instead
-- of global name uniqueness.
--
-- SQLite cannot drop the column-level UNIQUE constraint on `custom_types.name`, so the
-- table is rebuilt. `workflows.input_type_id` references `custom_types (id) ON DELETE SET NULL`,
-- so `PRAGMA foreign_keys = OFF` must run outside a transaction before rebuilding the table
-- (the documented SQLite table-rebuild procedure, matching migration 0005).

PRAGMA foreign_keys = OFF;

BEGIN IMMEDIATE;

CREATE TABLE type_folders (
    id         TEXT PRIMARY KEY NOT NULL,
    name       TEXT NOT NULL,
    parent_id  TEXT REFERENCES type_folders (id) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_type_folders_parent ON type_folders (parent_id);

CREATE TABLE custom_types_new (
    id               TEXT PRIMARY KEY NOT NULL,
    name             TEXT NOT NULL,
    description      TEXT NOT NULL DEFAULT '',
    kind             TEXT NOT NULL DEFAULT 'struct' CHECK (kind IN ('struct', 'enum')),
    fields_json      TEXT NOT NULL,
    enum_values_json TEXT NOT NULL DEFAULT '[]',
    folder_id        TEXT REFERENCES type_folders (id) ON DELETE SET NULL,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
);

INSERT INTO custom_types_new (
    id, name, description, kind, fields_json, enum_values_json, folder_id, created_at, updated_at
)
SELECT
    id, name, description, kind, fields_json, enum_values_json, NULL, created_at, updated_at
FROM custom_types;

DROP TABLE custom_types;
ALTER TABLE custom_types_new RENAME TO custom_types;

CREATE INDEX idx_custom_types_folder ON custom_types (folder_id);

COMMIT;

PRAGMA foreign_keys = ON;
```

Update `crates/caviar-storage/tests/migrations_test.rs`:
- Add `"type_folders"` (in alphabetical order, between `"stored_files"` and `"users"`) to `expected` in `all_tables_exist`.

---

## Part 2: Protocol DTOs (`crates/caviar-protocol/src/types.rs`)

1. Add `folder_id` to `CustomTypeDto`:
   ```rust
   /// Optional folder (`None` = root).
   #[serde(default, skip_serializing_if = "Option::is_none")]
   pub folder_id: Option<Uuid>,
   ```
2. Add `folder_id` to `CustomTypeInput` (with `#[serde(default)]` and **without** `skip_serializing_if` so explicit `"folder_id": null` moves a type back to root; also update the doc comment on `name` from `unique.` to `unique within its folder (case-insensitive).`):
   ```rust
   /// Optional folder (`None` = root).
   #[serde(default)]
   pub folder_id: Option<Uuid>,
   ```
3. Add folder DTOs (mirroring `WorkflowFolderDto` / `WorkflowFolderInput` / `MoveWorkflowFolderRequest` in `workflows.rs`):
   ```rust
   #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
   pub struct TypeFolderDto {
       pub id: Uuid,
       pub name: String,
       /// Parent folder (`None` = root).
       #[serde(default, skip_serializing_if = "Option::is_none")]
       pub parent_id: Option<Uuid>,
       pub created_at: DateTime<Utc>,
       pub updated_at: DateTime<Utc>,
   }

   #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
   pub struct TypeFolderInput {
       pub name: String,
       #[serde(default)]
       pub parent_id: Option<Uuid>,
   }

   #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
   pub struct MoveTypeFolderRequest {
       /// Target folder ID, or `null` to move the type to root.
       #[serde(default)]
       pub folder_id: Option<Uuid>,
   }
   ```

---

## Part 3: Storage Layer (`crates/caviar-storage/`)

### 1. New module `crates/caviar-storage/src/type_folders.rs` (export in `crates/caviar-storage/src/lib.rs`)
Mirror `crates/caviar-storage/src/workflow_folders.rs` closely (reusing `FolderWriteError` from `crate::workflow_folders` and `name_key` from `crate::workflows` so there is zero duplicated error mapping):

- `pub struct TypeFolderRow { pub id: Uuid, pub name: String, pub parent_id: Option<Uuid>, pub created_at: DateTime<Utc>, pub updated_at: DateTime<Utc> }`
- Free helpers taking `&mut SqliteConnection`:
  - `list_in`, `get_in`, `exists_in`, `create_in`, `update_in`
- Pure helpers:
  - `sibling_name_exists_in(folders: &[TypeFolderRow], parent_id: Option<Uuid>, name: &str, exclude_id: Option<Uuid>) -> bool` (Unicode-safe case-insensitive trimmed `name_key`)
  - `is_descendant_in(folders: &[TypeFolderRow], ancestor: Uuid, candidate: Uuid) -> bool` (cycle-safe with `HashSet`)
  - `claim_folder_name(name: &str, taken: &mut HashSet<String>) -> String` — appends ` (2)`, ` (3)`, …
  - **`claim_type_name(name: &str, taken: &mut HashSet<String>) -> String`**:
    Because valid type names match `[A-Za-z0-9_-]` with max length **64** (`MAX_TYPE_NAME_LEN = 64`), spaces/parentheses are invalid!
    ```rust
    const MAX_TYPE_NAME_LEN: usize = 64;

    /// `name`, or `name_2`, `name_3`… (truncated to fit 64 chars) until not in `taken`.
    fn claim_type_name(name: &str, taken: &mut HashSet<String>) -> String {
        let base = name.trim();
        if taken.insert(name_key(base)) {
            return base.to_owned();
        }
        let mut n = 2usize;
        loop {
            let suffix = format!("_{n}");
            let max_base = MAX_TYPE_NAME_LEN.saturating_sub(suffix.len());
            let prefix: String = base.chars().take(max_base).collect();
            let candidate = format!("{prefix}{suffix}");
            if taken.insert(name_key(&candidate)) {
                return candidate;
            }
            n += 1;
        }
    }
    ```
- `pub struct TypeFolderRepo { pool: SqlitePool }` with:
  - `list`, `get`, `create_checked`, `update_checked` (exact same atomic semantics as `WorkflowFolderRepo`)
  - **`delete_and_reparent(&self, id: Uuid, now: DateTime<Utc>) -> Result<bool, StorageError>`**:
    Inside `crate::begin_write(&self.pool).await?`:
    1. Load all `type_folders` ordered by `name COLLATE NOCASE, id`; find `parent_id` of `id`, returning `Ok(false)` if missing.
    2. **Reparent direct types** with `_2` collision suffixing:
       - Load all `custom_types` (`id, name, folder_id`) ordered by `name COLLATE NOCASE, id` (or call `crate::custom_types::list(&mut tx)`).
       - Build `taken_types: HashSet<String>` of `name_key(&t.name)` for all types currently in `parent_id` (`t.folder_id == parent_id`).
       - Partition direct child types (`t.folder_id == Some(id)`) into `(colliding, free)` based on `taken_types.contains(&name_key(&t.name))`.
       - Iterate `free.into_iter().chain(colliding)` so non-colliding types keep their exact names before any generated `_2` can steal them:
         - `let next_name = claim_type_name(&ty.name, &mut taken_types);`
         - `UPDATE custom_types SET folder_id = ?, name = ?, updated_at = ? WHERE id = ?`
    3. **Reparent direct child subfolders** (exact same logic as `workflow_folders.rs`, moving non-colliding subfolders first and using `claim_folder_name` with ` (2)`).
    4. `DELETE FROM type_folders WHERE id = ?`
    5. `tx.commit().await?; Ok(true)`

### 2. Update `crates/caviar-storage/src/custom_types.rs`
- Update `COLUMNS` to include `folder_id`:
  `"id, name, description, kind, fields_json, enum_values_json, folder_id, created_at, updated_at"`
- Update `from_row` to parse optional `folder_id` via `parse_uuid("custom_types.folder_id", ...)`.
- Update `list` SQL ordering to `ORDER BY name COLLATE NOCASE, id`.
- Update `create` and `update` SQL + bindings + returned `CustomTypeDto` to read/write `folder_id`.
- Add `set_folder(conn: &mut SqliteConnection, id: Uuid, folder_id: Option<Uuid>, now: DateTime<Utc>) -> Result<bool, StorageError>`:
  `UPDATE custom_types SET folder_id = ?, updated_at = ? WHERE id = ?`
- Remove unused `get_by_name` free function and `CustomTypeRepo::get_by_name` (it assumed global uniqueness and has zero production callers).
- Update unit tests in `crates/caviar-storage/src/custom_types.rs` (replacing the removed `get_by_name` and global-unique assertions with a test verifying two types with the same name in different folders succeed).

---

## Part 4: Core Service (`crates/caviar-core/src/custom_types.rs`)

1. Add a helper:
   ```rust
   fn type_name_key(name: &str) -> String {
       name.trim().to_lowercase()
   }
   ```
2. Preserve `folder_id: input.folder_id` in `clean()` and `candidate()`.
3. Update `validate_custom_type(candidate: &CustomTypeDto, types: &[CustomTypeDto]) -> Res<()>`:
   - Check uniqueness **within the same `folder_id`**, **case-insensitively**:
     ```rust
     let wanted = type_name_key(&candidate.name);
     if let Some(other) = types.iter().find(|t| {
         t.id != candidate.id
             && t.folder_id == candidate.folder_id
             && type_name_key(&t.name) == wanted
     }) {
         return Err(DomainError::Conflict(format!(
             "a type named `{}` already exists in this folder",
             other.name
         )));
     }
     ```
4. Update `validate_batch(batch: &[CustomTypeDto], existing: &[CustomTypeDto]) -> Res<()>`:
   - Scope duplicate checks to `(ty.folder_id, type_name_key(&ty.name))` both within `batch` and against `existing`:
     ```rust
     let mut names: HashSet<(Option<Uuid>, String)> = HashSet::new();
     for ty in batch {
         let key = (ty.folder_id, type_name_key(&ty.name));
         if !names.insert(key.clone()) {
             return Err(DomainError::Conflict(format!(
                 "duplicate type name `{}` in batch",
                 ty.name
             )));
         }
         if existing
             .iter()
             .any(|t| t.folder_id == ty.folder_id && type_name_key(&t.name) == key.1)
         {
             return Err(DomainError::Conflict(format!(
                 "a type named `{}` already exists in this folder",
                 ty.name
             )));
         }
     }
     ```
5. Validate `folder_id` inside `begin_write` transactions:
   - Add helper:
     ```rust
     async fn check_folder_exists(
         conn: &mut sqlx::SqliteConnection,
         folder_id: Option<Uuid>,
     ) -> Res<()> {
         if let Some(fid) = folder_id
             && !caviar_storage::type_folders::exists_in(conn, fid).await?
         {
             return Err(invalid(format!("folder_id refers to unknown folder {fid}")));
         }
         Ok(())
     }
     ```
   - Call `check_folder_exists(&mut tx, input.folder_id).await?` in `create` and `update`.
   - In `create_batch`, check every unique `Some(fid)` across `batch` (collect into a `HashSet<Uuid>` and verify each exists).
   - Also preserve `folder_id: ty.folder_id` when building `CustomTypeInput` inside `create_batch` loop!
6. Add `pub async fn move_folder(&self, id: Uuid, folder_id: Option<Uuid>) -> Res<CustomTypeDto>`:
   - Inside `begin_write(&self.pool).await?`:
     1. `check_folder_exists(&mut tx, folder_id).await?;`
     2. `let all = db::list(&mut tx).await?;`
     3. Find `current` by `id` or return `Err(DomainError::NotFound("type"))`.
     4. If another type in `folder_id` has the same `type_name_key(&current.name)` (`t.id != id && t.folder_id == folder_id && type_name_key(&t.name) == type_name_key(&current.name)`), return `Err(DomainError::Conflict(format!("a type named `{}` already exists in this folder", other.name)))`.
     5. Call `db::set_folder(&mut tx, id, folder_id, time::now()).await?;`
     6. Fetch updated `dto = db::get(&mut tx, id).await?.ok_or(DomainError::NotFound("type"))?;`
     7. `tx.commit().await?;`
     8. `self.changed();`
     9. `Ok(dto)`
7. Expose `pub fn notify_changed(&self) { self.changed(); }` so `types_api.rs` broadcasts SSE `DomainChanged { domain: "types" }` when type folders change.
8. Remove unused `CustomTypeService::get_by_name`.
9. Update struct literals constructing `CustomTypeDto` in tests:
   - `crates/caviar-core/src/custom_types.rs` (unit tests)
   - `crates/caviar-nodes/src/gemini.rs` (`invoice_type` test helper)

---

## Part 5: HTTP API (`crates/caviar-server/src/types_api.rs`)

Add to `types_api::routes()`:
- `PATCH /types/{id}/folder` (`move_type_folder`, `RequireFull`):
  - Parses `id`, calls `state.types.move_folder(id, req.folder_id).await?`, returns `200 Json<CustomTypeDto>`.
- `GET /type-folders` (`list_type_folders`, `RequireRead`) → `200 Json<Vec<TypeFolderDto>>`.
- `POST /type-folders` (`create_type_folder`, `RequireFull`) → `201 (StatusCode::CREATED, Json<TypeFolderDto>)`:
  - Trims `input.name`; rejects empty with `422 invalid_input`.
  - Calls `TypeFolderRepo::new(state.db.clone()).create_checked(name, input.parent_id, time::now()).await` mapping `FolderWriteError` with the exact same error mapping as `workflows_api.rs` (`DuplicateName` → `409 duplicate_folder_name`, `UnknownParent`/`Cycle` → `422 invalid_input`, `NotFound` → `404`).
  - Calls `state.types.notify_changed()`.
- `PUT /type-folders/{id}` (`update_type_folder`, `RequireFull`) → `200 Json<TypeFolderDto>`:
  - Trims `input.name`; rejects empty with `422`.
  - Calls `update_checked(...)`, maps `FolderWriteError`, calls `state.types.notify_changed()`.
- `DELETE /type-folders/{id}` (`delete_type_folder`, `RequireFull`) → `204 StatusCode::NO_CONTENT` (or `404` if not found):
  - Calls `delete_and_reparent(id, time::now()).await?`.
  - Calls `state.types.notify_changed()`.

Regenerate OpenAPI & TypeScript client types:
```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)
```

---

## Tests to Write

1. **Migration test (`crates/caviar-storage/tests/migrations_test.rs`)**:
   - Update `all_tables_exist` to include `"type_folders"`.
   - Verify `workflows.input_type_id` FK still clears on type deletion (`ON DELETE SET NULL`) after migration `0010`.
2. **Storage unit tests (`crates/caviar-storage/src/type_folders.rs`)**:
   - Nested folders `Root → Email → Sub`, move types & subfolders up on delete.
   - **Type name collision on delete-reparent**:
     - Root has `Result` (struct) and `Email` has `result` (struct, case-insensitive match!) AND `result_2` (struct): deleting `Email` moves `result_2` keeping `"result_2"` and renames `result` to `"result_3"`.
     - Long 64-char type name colliding on delete-reparent is truncated cleanly to fit `<= 64` chars with `_2` suffix.
   - Subfolder collision on delete-reparent (`Sub` → `Sub (2)`).
   - `is_descendant` detects self and multi-level descendants.
3. **Core unit tests (`crates/caviar-core/src/custom_types.rs`)**:
   - Same type name (`result`) in two different folders passes `validate_custom_type` and `validate_batch`.
   - Case-insensitive duplicate (`Result` vs `result`) in the same folder fails with `DomainError::Conflict`.
4. **HTTP integration tests (`crates/caviar-server/tests/types_api_test.rs`)**:
   - Type folder CRUD (`POST`, `GET`, `PUT` rename/reparent, `DELETE` reparenting types & subfolders).
   - Cycle prevention on `PUT /type-folders/{id}` (`422`), duplicate sibling folder name (`409 duplicate_folder_name`), same folder name under different parents (`201`).
   - Create `email/result` and `finance/result` (same name in different folders) → both `201`!
   - Case-insensitive duplicate `email/Result` in `email` → `409`.
   - Batch create with `folder_id` set (and cross-folder batch with same name in different folders → `201`).
   - `PATCH /types/{id}/folder`: move type to another folder (`200`), move back to `null` root (`200`), reject unknown folder (`422`), reject move when target folder already has a type with the same case-insensitive name (`409`).
   - Deleting folder `email` when root already has `result` reparents `email/result` to root renamed `result_2` (valid type name, same `id`, workflow/nested references intact!).

---

## Files to Touch
- `crates/caviar-storage/migrations/0010_type_folders.sql` (new)
- `crates/caviar-storage/src/lib.rs`
- `crates/caviar-storage/src/type_folders.rs` (new)
- `crates/caviar-storage/src/custom_types.rs`
- `crates/caviar-storage/tests/migrations_test.rs`
- `crates/caviar-protocol/src/types.rs`
- `crates/caviar-core/src/custom_types.rs`
- `crates/caviar-nodes/src/gemini.rs` (test helper)
- `crates/caviar-server/src/types_api.rs`
- `crates/caviar-server/tests/types_api_test.rs`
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
