# Task 02: Workflow-Scoped Types — HTTP API, Atomic Workflow Duplication & OpenAPI (#15)

## Dependencies
- **Task 01** (`01-workflow-types-backend-core.md`) — provides `workflow_id` on types, `list_filtered`, `promote_to_global`, `TypeListQuery`, `PromoteTypeRequest`, `DuplicateWorkflowRequest`, and `input_type_name` on `WorkflowSummaryDto`.

## Goal
Expose workflow-scoped types and atomic workflow duplication through the REST API and regenerate the OpenAPI / TypeScript client:
1. Update `crates/caviar-server/src/types_api.rs`:
   - `GET /api/v1/types` accepts `TypeListQuery` (`workflow_id`, `local_only`), returning global types by default.
   - Add `POST /api/v1/types/{id}/promote` (`PromoteTypeRequest` → `200 Vec<CustomTypeDto>`).
2. Update `crates/caviar-server/src/workflows_api.rs`:
   - Add `POST /api/v1/workflows/{id}/duplicate` (`DuplicateWorkflowRequest` → `201 WorkflowDto`) that atomically clones the workflow, clones all its workflow-local types with fresh UUIDs, remaps nested `Struct`/`EnumRef` references inside their `fields_json`, and remaps `input_type_id`, node `output_type_id`, `gemini.input.output_type_id`, and `gemini_decision.input.questions.*.enum_type_id` (leaving global type refs untouched).
   - Call `state.types.notify_changed()` in `delete_workflow` (so SSE drops cascade-deleted local types) and in `duplicate_workflow` (when local types were cloned).
   - Populate `input_type_name` on `WorkflowSummaryDto` (qualified `folder/name` for global types, bare `name` for local types) so `SubWorkflowPicker` displays any sub-workflow's input type even if it is local.
3. Regenerate `web/openapi.json` and `web/src/api/schema.d.ts`.
4. Add thorough HTTP integration tests in `types_api_test.rs` and `workflows_jobs_api_test.rs`.

---

## Part 1: Types API (`crates/caviar-server/src/types_api.rs`)

1. Update `list_types`:
   ```rust
   /// Lists Complex Types. Returns global types by default; pass `workflow_id` to include
   /// that workflow's local types (or `local_only=true` for only its local types).
   #[utoipa::path(get, path = "/types", tag = TAG, params(TypeListQuery),
       responses((status = 200, body = Vec<CustomTypeDto>)))]
   async fn list_types(
       State(state): State<AppState>,
       _: RequireRead,
       ApiQuery(query): ApiQuery<TypeListQuery>,
   ) -> Result<Json<Vec<CustomTypeDto>>, ApiError> {
       Ok(Json(state.types.list_filtered(&query).await?))
   }
   ```
2. Add `promote_type`:
   ```rust
   /// Promotes a workflow-local type (and any nested local types it depends on) to global.
   #[utoipa::path(post, path = "/types/{id}/promote", tag = TAG, params(("id" = Uuid, Path)),
       request_body = PromoteTypeRequest,
       responses(
           (status = 200, body = Vec<CustomTypeDto>),
           (status = 404, body = ApiErrorResponse),
           (status = 409, description = "Name collision in target global folder", body = ApiErrorResponse),
           (status = 422, description = "Already global or unknown folder", body = ApiErrorResponse),
       ))]
   async fn promote_type(
       State(state): State<AppState>,
       _: RequireFull,
       Path(id): Path<String>,
       ApiJson(req): ApiJson<PromoteTypeRequest>,
   ) -> Result<Json<Vec<CustomTypeDto>>, ApiError> {
       let promoted = state
           .types
           .promote_to_global(parse_id(&id)?, req.folder_id)
           .await?;
       Ok(Json(promoted))
   }
   ```
   Register `.routes(routes!(promote_type))` in `types_api::routes()`.

---

## Part 2: Workflows API (`crates/caviar-server/src/workflows_api.rs`)

### 1. Resolve `input_type_name` on `WorkflowSummaryDto`
Add a small helper that builds a `HashMap<Uuid, String>` of `type_id -> display_name` (loading `custom_types` and `type_folders` once per `list_workflows` / single lookup on `move_workflow_folder`):
- For a global type inside folder(s), format as `"email/result"` (walk `type_folders.parent_id` cycle-safely with a `HashSet`, join with `"/"`, append `/{name}`).
- For a root global type or workflow-local type (`folder_id == None`), format as `ty.name`.
- Populate `input_type_name: record.input_type_id.and_then(|id| names.get(&id).cloned())` in `summary(...)`.

### 2. Notify SSE on `delete_workflow`
In `delete_workflow`: after deleting the workflow, call `state.types.notify_changed();` so connected clients invalidate `["types"]` and drop cascade-deleted local types.

### 3. Atomic `POST /api/v1/workflows/{id}/duplicate`
Implement a helper (in `crates/caviar-core/src/custom_types.rs` or `crates/caviar-server/src/workflows_api.rs`) that runs inside a single `caviar_storage::begin_write(&state.db).await?` transaction:

1. Load source workflow row by `id` (`workflows::get_in(&mut tx, id)`), returning `404` if missing, and parse its `WorkflowRecord`.
2. Determine the duplicate's name:
   - If `req.name` is provided and non-empty after trim: use it and check case-insensitive uniqueness against existing workflow names (returning `409 duplicate_workflow_name` if taken).
   - If `req.name` is omitted/blank: generate a unique name starting from `format!("Copy of {}", src.name)` (`"Copy of X"`, `"Copy of X (2)"`, …) using the same case-insensitive `name_key` check.
3. Allocate `new_wf_id = Uuid::now_v7()`.
4. Load source workflow's local types (`custom_types::list_for_workflow(&mut tx, id, true).await?`):
   - Allocate a fresh UUID for every local type: `id_map: HashMap<Uuid, Uuid>`.
5. Clone the workflow's `definition` and remap all local type UUIDs via `id_map`:
   - `new_input_type_id = src.input_type_id.map(|tid| id_map.get(&tid).copied().unwrap_or(tid))`
   - For every node in `new_def.nodes.values_mut()`:
     - `node.output_type_id = node.output_type_id.map(|tid| id_map.get(&tid).copied().unwrap_or(tid));`
     - If `node.node_key == "gemini"`: rewrite string `node.input["output_type_id"]` if it parses as a UUID present in `id_map`.
     - If `node.node_key == "gemini_decision"`: if `node.input["questions"]` is an array of maps, for each question rewrite string `q["enum_type_id"]` if it parses as a UUID present in `id_map`.
6. **Insert order (respecting FKs)**:
   - First insert the new workflow row with `id = new_wf_id`, `status = WorkflowStatus::Inactive`, `folder_id = src.folder_id`, `input_type_id = None` (temporarily `None` so inserting local types with `workflow_id = new_wf_id` succeeds under `PRAGMA foreign_keys = ON`!).
   - Insert every cloned local type with `id = id_map[&old.id]`, `workflow_id = Some(new_wf_id)`, `folder_id = None`, and `fields` remapped with `remap_kind(&mut f.field_type, &id_map)` (export `remap_kind` or a small `clone_local_type_input` helper from `caviar-core::custom_types`!).
   - If `new_input_type_id.is_some()`, update the new workflow row's `input_type_id = new_input_type_id`.
7. Validate `new_record` with `validate_workflow` (same as `create_workflow` so status/validation_errors stay consistent), commit transaction.
8. If `!id_map.is_empty()`, call `state.types.notify_changed()`.
9. Return `(StatusCode::CREATED, Json(workflow_dto(new_record)))`.

Register `.routes(routes!(duplicate_workflow))` in `workflows_api::routes()`.

---

## Part 3: Regenerate OpenAPI & TypeScript Schema

```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)
```

---

## Tests to Write

1. **`crates/caviar-server/tests/types_api_test.rs`**:
   - Create global type `Result` and local types `Result` on workflow A and workflow B.
   - `GET /api/v1/types` returns only global `Result`.
   - `GET /api/v1/types?workflow_id=A` returns global `Result` + A's `Result` (not B's).
   - `GET /api/v1/types?workflow_id=A&local_only=true` returns only A's `Result`.
   - `POST /api/v1/types` with both `workflow_id` and `folder_id` → `422`.
   - `PATCH /api/v1/types/{local_id}/folder` → `422`.
   - `POST /api/v1/types/{outer_id}/promote` promotes local `Outer` + nested local `Inner` atomically into target global folder; verify both now have `workflow_id == None` and `folder_id == Some(target)`.
   - `POST /api/v1/types/{id}/promote` returns `409` if destination folder already has a type with a colliding name (and leaves all local types untouched).
2. **`crates/caviar-server/tests/workflows_jobs_api_test.rs`**:
   - `POST /api/v1/workflows/{id}/duplicate`:
     - Workflow has local struct `Input` (as `input_type_id`), local struct `Nested` referenced by local struct `Output` (as `gemini.output_type_id` and node `output_type_id`), local enum `Status` (as `gemini_decision` `questions[0].enum_type_id`), plus a global struct `Shared` referenced by another node.
     - Duplicate succeeds (`201`), creates inactive copy with unique name `"Copy of ..."`.
     - Copy has freshly minted UUIDs for `Input`, `Nested`, `Output`, `Status` (all owned by copy's `workflow_id`), `Output.fields` points to copy's `Nested`, workflow `input_type_id` / node `output_type_id` / `gemini.output_type_id` / `gemini_decision` `enum_type_id` all point to copy's new UUIDs, while `Shared` still points to the original global UUID!
     - Deleting the original workflow deletes its local types without affecting the duplicate's local types or `input_type_id`!
   - `GET /api/v1/workflows` includes `input_type_name` for both global (e.g. `"email/Input"`) and local (`"LocalInput"`) input types.
   - `PUT /api/v1/workflows/{id}` rejecting another workflow's local type as `input_type_id` (`422`).

---

## Files to Touch
- `crates/caviar-core/src/custom_types.rs` (export `remap_kind` or clone helper)
- `crates/caviar-server/src/types_api.rs`
- `crates/caviar-server/src/workflows_api.rs`
- `crates/caviar-server/tests/types_api_test.rs`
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
