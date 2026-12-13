# Task 01: Atomic Batch Type Creation API (`POST /api/v1/types/batch`)

## Dependencies
None.

## Goal
Add an atomic `POST /api/v1/types/batch` endpoint so the JSON-to-Type importer can create a root Complex Type together with any number of nested inner structs in a single SQLite transaction, with full validation (name uniqueness, valid references, cycle detection) and a single SSE `domain.changed` broadcast. Also regenerate OpenAPI types and expose a `useBatchCreateCustomTypes` React Query mutation hook.

---

## Part 1: Protocol DTOs (`crates/caviar-protocol/src/types.rs`)

Add the following DTOs (and export them from `crates/caviar-protocol/src/types.rs` / `lib.rs` as needed):

```rust
/// One type inside a batch creation request.
///
/// `client_id` is an arbitrary unique placeholder UUID chosen by the caller. Other items
/// in the same batch may reference it via `TypeFieldKind::Struct { type_id }`; the server
/// allocates fresh UUIDs for every created type and rewrites those references before
/// persisting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BatchCreateTypeItem {
    pub client_id: Uuid,
    #[serde(flatten)]
    pub input: CustomTypeInput,
}

/// Body of `POST /types/batch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BatchCreateTypesRequest {
    pub items: Vec<BatchCreateTypeItem>,
}
```

Note on `#[serde(flatten)]` with `utoipa::ToSchema`:
- Verify that `cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json` produces a clean schema for `BatchCreateTypeItem`. If `utoipa` has any issue flattening `CustomTypeInput`, explicitly list `client_id`, `name`, `description`, `fields` on `BatchCreateTypeItem` instead (prefer whichever produces clean `schema.d.ts` TypeScript types).

---

## Part 2: Core Service Logic (`crates/caviar-core/src/custom_types.rs`)

Add `pub async fn create_batch(&self, req: BatchCreateTypesRequest) -> Res<Vec<CustomTypeDto>>` on `CustomTypeService`.

### Validation & Execution Rules
1. **Non-empty & bounded**:
   - Reject empty `req.items` with `DomainError::Invalid("batch must contain at least one type")`.
   - Reject overly large batches (e.g., `req.items.len() > 64`) with `DomainError::Invalid("batch may contain at most 64 types")`.
2. **Unique `client_id`s & ID remapping**:
   - Check that no two items share the same `client_id`; if so, return `DomainError::Invalid("duplicate client_id in batch")`.
   - Allocate a fresh `Uuid::new_v4()` for each `client_id` and store `id_map: HashMap<Uuid, Uuid>`.
3. **Clean & rewrite references**:
   - For each item, run the existing `clean(input)` helper to validate/trim type name, description, field names, and enums.
   - Recursively rewrite `TypeFieldKind::Struct { type_id }` (including inside `TypeFieldKind::Array { items }`): if `id_map.get(&type_id)` returns `Some(new_id)`, replace `type_id` with `*new_id`.
4. **In-batch name uniqueness**:
   - Check for duplicate names within the batch (case-sensitive, matching the SQLite `UNIQUE` constraint on `custom_types.name`). Return `DomainError::Conflict(format!("duplicate type name `{name}` in batch"))`.
5. **Single SQLite write transaction (`begin_write`)**:
   - Load all existing types inside the transaction (`db::list_in_tx(&mut *tx)` or equivalent — check how `CustomTypeService::create` / `update` currently reads/writes in `crates/caviar-storage/src/custom_types.rs`).
   - Check that none of the batch names collide with an existing type's name; if so, return `DomainError::Conflict(format!("type `{name}` already exists"))`.
   - Build a combined `HashMap<Uuid, CustomTypeDto>` containing all existing types + placeholder DTOs for all batch items (using their newly allocated server UUIDs).
   - For every batch item, validate that:
     - Every referenced `Struct { type_id }` exists in the combined map (otherwise `DomainError::Invalid`).
     - No cycles exist in the combined graph (using the existing cycle-detection logic — rejects self-references `A → A` and multi-node cycles `A → B → A` within the batch with `DomainError::Invalid`).
   - Insert every batch item into `custom_types` in the same transaction with a shared `now = Utc::now()`.
   - Commit the transaction.
6. **Broadcast & return**:
   - Publish one `SseEvent::DomainChanged { domain: DOMAIN.into() }` via `self.sse`.
   - Return `Ok(created)` in the **exact same order** as `req.items` (so callers know `created[0]` corresponds to `req.items[0]`).

---

## Part 3: REST API (`crates/caviar-server/src/types_api.rs`)

Add `POST /types/batch` to `types_api::routes()`:

```rust
pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_types, create_type))
        .routes(routes!(batch_create_types))
        .routes(routes!(get_type, update_type, delete_type))
        .routes(routes!(type_schema))
}
```

Handler:
```rust
/// Creates multiple interdependent types in a single atomic transaction.
#[utoipa::path(post, path = "/types/batch", tag = TAG, request_body = BatchCreateTypesRequest,
    responses(
        (status = 201, body = Vec<CustomTypeDto>),
        (status = 409, description = "Name already used or duplicated in batch", body = ApiErrorResponse),
        (status = 422, description = "Invalid fields, unknown reference or cycle", body = ApiErrorResponse),
    ))]
async fn batch_create_types(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<BatchCreateTypesRequest>,
) -> Result<(StatusCode, Json<Vec<CustomTypeDto>>), ApiError> {
    let created = state.types.create_batch(req).await?;
    tracing::info!(count = created.len(), "custom types batch created");
    Ok((StatusCode::CREATED, Json(created)))
}
```

Make sure `/types/batch` is registered before `/types/{id}` (or verify Axum matches static `/types/batch` over `{id}` cleanly).

---

## Part 4: OpenAPI & Frontend Hook

1. Regenerate OpenAPI spec and TypeScript client types:
   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   cd web && npm run gen:api
   ```
2. Export `BatchCreateTypeItem` and `BatchCreateTypesRequest` aliases in `web/src/api/types.ts` (matching the existing `CustomType` / `CustomTypeInput` pattern).
3. Add `useBatchCreateCustomTypes()` in `web/src/features/types/typesApi.ts`:
   ```ts
   export function useBatchCreateCustomTypes() {
     const onSettled = useInvalidateTypes();
     return useMutation({
       mutationFn: (body: BatchCreateTypesRequest) =>
         call(api.POST("/api/v1/types/batch", { body })),
       onSettled,
     });
   }
   ```

---

## Tests to Write

In `crates/caviar-core/src/custom_types.rs` (or integration tests in `crates/caviar-server`):
1. **Parent + nested child + array-of-struct child**: Parent references child via `client_id`, child references grandchild via `client_id` — all 3 are created with fresh server UUIDs, references are rewritten to the real UUIDs, returned order matches input order, and `compile_type_to_json_schema` on the root succeeds.
2. **Mixed references (existing DB type + new batch type)**: Batch type references both a pre-existing DB type ID and a sibling `client_id`.
3. **Atomicity on conflict**: Batch of 2 types where the 2nd collides with an existing DB type name → returns `Conflict` and **0** types from the batch are persisted.
4. **In-batch cycle rejection**: `A → B → A` via `client_id`s → returns `Invalid` and **0** types are persisted.
5. **Duplicate `client_id` / empty batch / unknown `type_id`**: Returns `Invalid`.

---

## Files to Touch
- `crates/caviar-protocol/src/types.rs`
- `crates/caviar-core/src/custom_types.rs`
- `crates/caviar-storage/src/custom_types.rs` (only if a `*_in_tx` helper is needed)
- `crates/caviar-server/src/types_api.rs`
- `web/openapi.json` (generated)
- `web/src/api/schema.d.ts` (generated)
- `web/src/api/types.ts`
- `web/src/features/types/typesApi.ts`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api && npm run typecheck && npm run lint && npm run build
```
