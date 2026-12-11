# Task 04: Complex Types ("Structs") — Backend, Storage, JSON Schema Compiler & API

## Dependencies
None.

## Goal
Introduce a global **Complex Types** registry stored in SQLite so users can define named structs (with fields, types, required flags, descriptions, enums, arrays, and nested structs), assign them as a workflow's input type or a node's output type, compile them to standard JSON Schema (for Gemini `responseJsonSchema` in Task 06), and manage them via `/api/v1/types`.

---

## Part 1: SQLite Migration (`0006_custom_types.sql`)

Create `crates/caviar-storage/migrations/0006_custom_types.sql`:

```sql
CREATE TABLE custom_types (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL UNIQUE,
    description TEXT NOT NULL DEFAULT '',
    fields_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_custom_types_name ON custom_types (name);

ALTER TABLE workflows
    ADD COLUMN input_type_id TEXT REFERENCES custom_types(id) ON DELETE SET NULL;
```

---

## Part 2: Protocol DTOs (`crates/caviar-protocol`)

Create `crates/caviar-protocol/src/types.rs` (exported from `crates/caviar-protocol/src/lib.rs`) with `utoipa::ToSchema` derives:

```rust
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TypeFieldKind {
    String,
    Integer,
    Number,
    Boolean,
    Enum { values: Vec<String> },
    Array { items: Box<TypeFieldKind> },
    Struct { type_id: Uuid },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, ToSchema)]
pub struct TypeFieldSpec {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub required: bool,
    pub field_type: TypeFieldKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, ToSchema)]
pub struct CustomTypeDto {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub fields: Vec<TypeFieldSpec>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, ToSchema)]
pub struct CustomTypeInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub fields: Vec<TypeFieldSpec>,
}
```

### Workflow & Node DTO Additions (`crates/caviar-protocol/src/workflows.rs` & `crates/caviar-core/src/workflow.rs`)
1. Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub input_type_id: Option<Uuid>` to:
   - `WorkflowSummaryDto`
   - `WorkflowDetailDto`
   - `WorkflowInput` (or `CreateWorkflowRequest` / `UpdateWorkflowRequest`)
2. Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub output_type_id: Option<Uuid>` to:
   - `WorkflowNode` (`crates/caviar-core/src/workflow.rs:50-67`)
   - `WorkflowNodeDto` (`crates/caviar-protocol/src/workflows.rs`)
   *(Stored seamlessly inside `workflows.definition_json` — no extra column needed for nodes, backwards-compatible via `#[serde(default)]`!)*

---

## Part 3: Storage Repository (`crates/caviar-storage`)

Create `crates/caviar-storage/src/custom_types.rs` (exported in `crates/caviar-storage/src/lib.rs`):
- `CustomTypeRepo` with:
  - `list(&self) -> Result<Vec<CustomTypeDto>, StorageError>` (ordered by `name ASC`)
  - `get(&self, id: Uuid) -> Result<Option<CustomTypeDto>, StorageError>`
  - `get_by_name(&self, name: &str) -> Result<Option<CustomTypeDto>, StorageError>`
  - `create(&self, id: Uuid, input: &CustomTypeInput, now: DateTime<Utc>) -> Result<CustomTypeDto, StorageError>`
  - `update(&self, id: Uuid, input: &CustomTypeInput, now: DateTime<Utc>) -> Result<Option<CustomTypeDto>, StorageError>`
  - `delete(&self, id: Uuid) -> Result<bool, StorageError>`
- Update `crates/caviar-storage/src/workflows.rs`:
  - Add `input_type_id: Option<String>` to `WorkflowRow`.
  - Read and write `input_type_id` in `list`, `get`, `create`, `update`.

---

## Part 4: Validation & JSON Schema Compiler (`crates/caviar-core`)

Create `crates/caviar-core/src/custom_types.rs` (wired into `DomainServices` / `crates/caviar-core/src/domain.rs` so both HTTP routes and workflow nodes like `Gemini` can load and compile types!):

1. **Validation (`validate_custom_type`)**:
   - Type `name`: non-empty, valid identifier (letters, digits, `_`, `-`, max 64 chars), unique.
   - `fields`: at least 1 field; no duplicate field names; each field `name` matches `[a-zA-Z_][a-zA-Z0-9_]*`.
   - `Enum { values }`: non-empty list, non-empty strings, no duplicates.
   - `Struct { type_id }`: referenced `type_id` must exist.
   - **Cycle detection**: DFS across all `Struct { type_id }` references (including inside `Array { items }`). Reject direct self-reference (`A → A`) and transitive cycles (`A → B → A`) with `DomainError::Invalid`.
   - **Delete guard**: Before deleting a type `id`, check if any *other* `custom_type` references `id` in its fields; if so, return `DomainError::Conflict("type is referenced by another type: ...")`. (Workflows referencing `id` via `input_type_id` have `ON DELETE SET NULL`.)
2. **JSON Schema Compiler (`compile_type_to_json_schema`)**:
   ```rust
   pub fn compile_type_to_json_schema(
       root_id: Uuid,
       types_by_id: &HashMap<Uuid, CustomTypeDto>,
   ) -> Result<serde_json::Value, DomainError>
   ```
   - Compiles a `CustomTypeDto` into a self-contained standard JSON Schema (inlining nested structs, max depth guard e.g. 16):
     - `String` → `{ "type": "string" }`
     - `Integer` → `{ "type": "integer" }`
     - `Number` → `{ "type": "number" }`
     - `Boolean` → `{ "type": "boolean" }`
     - `Enum { values }` → `{ "type": "string", "enum": values }`
     - `Array { items }` → `{ "type": "array", "items": compile_kind(items) }`
     - `Struct { type_id }` → `{ "type": "object", "properties": { ... }, "required": [...], "additionalProperties": false }`
   - Include `"description"` on every property and struct when non-empty.
   - This output is directly usable as Gemini's `generationConfig.responseJsonSchema`!
3. **Helper for `AwaitInput` (`to_prompt_input_fields`)**:
   - Converts top-level scalar/enum fields of a `CustomTypeDto` into `Vec<PromptInputField>` (`String -> Text`, `Integer | Number -> Number`, `Boolean -> Bool`, `Enum { values } -> Select { options: values }`).

---

## Part 5: REST API (`crates/caviar-server`)

Create `crates/caviar-server/src/types_api.rs` and mount under `/api/v1/types` in `crates/caviar-server/src/lib.rs` (or `main.rs` router):
- `GET /api/v1/types` → `Vec<CustomTypeDto>`
- `POST /api/v1/types` → `201 Created` `CustomTypeDto`
- `GET /api/v1/types/{id}` → `CustomTypeDto`
- `PUT /api/v1/types/{id}` → `CustomTypeDto`
- `DELETE /api/v1/types/{id}` → `204 No Content`
- `GET /api/v1/types/{id}/schema` → compiled JSON Schema (`serde_json::Value`) — handy for debugging & UI preview!
- Update `crates/caviar-server/src/workflows_api.rs` to pass `input_type_id` on create/update/get/list.
- Register all new routes and schemas in OpenAPI (`utoipa`) and regenerate `web/openapi.json` and `web/src/api/schema.d.ts`.

---

## Files to Touch
- `crates/caviar-storage/migrations/0006_custom_types.sql`
- `crates/caviar-protocol/src/types.rs`, `crates/caviar-protocol/src/lib.rs`, `crates/caviar-protocol/src/workflows.rs`
- `crates/caviar-storage/src/custom_types.rs`, `crates/caviar-storage/src/lib.rs`, `crates/caviar-storage/src/workflows.rs`
- `crates/caviar-core/src/custom_types.rs`, `crates/caviar-core/src/domain.rs`, `crates/caviar-core/src/workflow.rs`, `crates/caviar-core/src/lib.rs`
- `crates/caviar-server/src/types_api.rs`, `crates/caviar-server/src/workflows_api.rs`, `crates/caviar-server/src/lib.rs` (router + OpenAPI)
- `web/openapi.json` & `web/src/api/schema.d.ts` (generated)

## Tests & Verification
Add unit tests in `crates/caviar-core/src/custom_types.rs` and integration tests for `/api/v1/types`:
- CRUD round-trip for a struct with primitives, enum, array of primitives, array of nested struct, and nested struct.
- Reject self-referential and transitive cycles (`A → B → A`).
- Reject deleting a type referenced by another type.
- Verify `compile_type_to_json_schema` produces valid JSON Schema with `properties`, `required`, `description`, `enum`, `items`, and `additionalProperties: false`.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api && npm run build
```
