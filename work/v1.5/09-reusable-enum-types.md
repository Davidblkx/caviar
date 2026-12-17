# Task 09: Standalone Reusable Enum Types

## Dependencies
None. (Uses SQLite migration `0009`; if implemented before Task 07's `0008`, keep migration numbering `0008_workflow_folders.sql` and `0009_enum_types.sql` aligned with `work/v1.5/index.md`.)

## Goal
Extend Caviar's Complex Types system (`custom_types`) to support **standalone reusable Enum types** (each option having a `value` and an optional `description`) alongside existing Struct types:
1. SQLite migration **`0009_enum_types.sql`**: adds `kind` (`'struct'` | `'enum'`, default `'struct'`) and `enum_values_json` (`'[]'`) to `custom_types`.
2. Protocol & validation (`caviar-protocol`, `caviar-storage`, `caviar-core`, `caviar-server`):
   - `CustomTypeKind::Struct` (default) and `CustomTypeKind::Enum`.
   - `EnumOptionSpec { value: String, description: String }` on enum types.
   - `TypeFieldKind::EnumRef { type_id: Uuid }` so any Struct field (or array item) can reference a reusable Enum type (in addition to existing inline `TypeFieldKind::Enum { values }`).
   - Compiles `EnumRef` to `{ "type": "string", "enum": [...] }` in JSON Schema (enabling Gemini structured output to reuse the exact same Enum type!) and to `PromptFieldType::Select` in `await_input`.
   - Enforces kind safety: `workflows.input_type_id`, `gemini.output_type_id`, and `TypeFieldKind::Struct` must refer to a `struct` type; `TypeFieldKind::EnumRef` (and Task 11's `gemini_decision`) must refer to an `enum` type.
   - Prevents deleting an Enum type while any Struct still references it via `EnumRef`.
3. Frontend (`web/src/features/types/`):
   - Support creating/editing both **Struct** and **Enum** types in `TypeFormDrawer.tsx` (with a repeatable `Value` + `Description` editor for Enum types).
   - Support `EnumRef` in Struct field pickers.
   - Add `filterKind?: "struct" | "enum"` to `TypePicker.tsx` (default `"struct"` for workflow input / node output / Gemini output, `"enum"` for Task 12's `gemini_decision` editor) and display kind badges in `StudioTypesDrawer.tsx` / `TypesPage.tsx`.

---

## Part 1: SQLite Migration (`crates/caviar-storage/migrations/0009_enum_types.sql`)

Create `crates/caviar-storage/migrations/0009_enum_types.sql`:

```sql
-- Reusable standalone Enum types alongside Struct types in `custom_types`.
-- Existing rows default to `kind = 'struct'` and `enum_values_json = '[]'`.

ALTER TABLE custom_types
    ADD COLUMN kind TEXT NOT NULL DEFAULT 'struct' CHECK (kind IN ('struct', 'enum'));

ALTER TABLE custom_types
    ADD COLUMN enum_values_json TEXT NOT NULL DEFAULT '[]';
```

---

## Part 2: Protocol DTOs (`crates/caviar-protocol/src/types.rs`)

1. Add `CustomTypeKind` and `EnumOptionSpec`:
   ```rust
   #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
   #[serde(rename_all = "snake_case")]
   pub enum CustomTypeKind {
       #[default]
       Struct,
       Enum,
   }

   impl CustomTypeKind {
       pub fn as_str(self) -> &'static str {
           match self {
               Self::Struct => "struct",
               Self::Enum => "enum",
           }
       }
   }

   impl std::str::FromStr for CustomTypeKind {
       type Err = String;
       fn from_str(s: &str) -> Result<Self, Self::Err> {
           match s {
               "struct" => Ok(Self::Struct),
               "enum" => Ok(Self::Enum),
               other => Err(format!("unknown CustomTypeKind `{other}`")),
           }
       }
   }

   /// One option of a standalone reusable Enum type.
   #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
   pub struct EnumOptionSpec {
       pub value: String,
       /// Optional guidance/description (used by `gemini_decision` choice criteria and docs).
       #[serde(default)]
       pub description: String,
   }
   ```
2. Add `EnumRef` variant to `TypeFieldKind`:
   ```rust
   /// Reference to a standalone reusable Enum type.
   EnumRef {
       type_id: Uuid,
   },
   ```
3. Extend `CustomTypeDto` and `CustomTypeInput` (both backwards-compatible with `#[serde(default)]`):
   ```rust
   pub struct CustomTypeDto {
       pub id: Uuid,
       pub name: String,
       pub description: String,
       #[serde(default)]
       pub kind: CustomTypeKind,
       #[serde(default)]
       pub fields: Vec<TypeFieldSpec>,
       #[serde(default)]
       pub enum_values: Vec<EnumOptionSpec>,
       pub created_at: DateTime<Utc>,
       pub updated_at: DateTime<Utc>,
   }

   pub struct CustomTypeInput {
       pub name: String,
       #[serde(default)]
       pub description: String,
       #[serde(default)]
       pub kind: CustomTypeKind,
       #[serde(default)]
       pub fields: Vec<TypeFieldSpec>,
       #[serde(default)]
       pub enum_values: Vec<EnumOptionSpec>,
   }
   ```

---

## Part 3: Storage (`crates/caviar-storage/src/custom_types.rs`)

Update `crates/caviar-storage/src/custom_types.rs`:
- Read and write `kind` and `enum_values_json` in `COLUMNS` (or SELECT/INSERT/UPDATE queries) and `from_row`.
- Parse `kind` via `parse::<CustomTypeKind>()` and `enum_values_json` via `serde_json::from_str::<Vec<EnumOptionSpec>>`.
- Update `insert` and `update` to bind `input.kind.as_str()` and serialized `enum_values_json`.

---

## Part 4: Core Validation, JSON Schema & Prompt Compiler (`crates/caviar-core/src/custom_types.rs`)

Update `crates/caviar-core/src/custom_types.rs`:

### 1. `referenced_type` & Reference Tracking
- Update `referenced_type(kind: &TypeFieldKind)` to return `Option<(Uuid, CustomTypeKind)>` (or a small helper `referenced_type_with_kind`):
  - `TypeFieldKind::Struct { type_id }` → `Some((*type_id, CustomTypeKind::Struct))`
  - `TypeFieldKind::EnumRef { type_id }` → `Some((*type_id, CustomTypeKind::Enum))`
  - `TypeFieldKind::Array { items }` → recurse on `items`
  - Otherwise → `None`
- Also update `rewrite_refs` (used by `POST /types/batch`) so `EnumRef { type_id }` is rewritten alongside `Struct { type_id }`!

### 2. `clean(input: CustomTypeInput)`
- Validate `name` with `is_type_name(&name)` as before.
- Branch on `input.kind`:
  - **`CustomTypeKind::Struct`**:
    - Reject if `input.fields.is_empty()` (`"a struct type needs at least one field"`).
    - Validate each field as before.
    - Force `enum_values: Vec::new()` (or reject if non-empty).
  - **`CustomTypeKind::Enum`**:
    - Reject if `input.enum_values.is_empty()` (`"an enum type needs at least one option"`).
    - Validate each option: trim `value` and `description`; reject empty `value`; reject duplicate `value` (exact match).
    - Force `fields: Vec::new()`.

### 3. `validate_custom_type` & `validate_batch`
- When checking a field's `referenced_type_with_kind`:
  - Verify `target = by_id.get(&type_id)` exists (`"field `{}` refers to unknown type {type_id}"`).
  - Verify `target.kind == expected_kind`:
    - If a `struct` field points at an `enum` type → `"field `{}` expects a struct type, but `{}` is an enum"`.
    - If an `enum_ref` field points at a `struct` type → `"field `{}` expects an enum type, but `{}` is a struct"`.
- When updating an existing type (`PUT /types/{id}`):
  - Reject changing `kind` if any other type references it (or always reject changing `kind` on update once created — rejecting kind changes when `existing.kind != candidate.kind` is cleanest and avoids breaking existing workflows/struct refs!).
- In `delete(id)`:
  - Existing reference check uses `references(&other.fields)` — since `referenced_type` now includes `EnumRef`, deleting an Enum type still referenced by any Struct automatically returns `409 Conflict` listing the referencing type(s)!

### 4. JSON Schema Compilation & `await_input` Conversion
- In `compile_kind` (JSON Schema compiler):
  - `TypeFieldKind::EnumRef { type_id }`: look up `ty` in `by_id`; emit:
    ```rust
    let values: Vec<&str> = ty.enum_values.iter().map(|v| v.value.as_str()).collect();
    json!({ "type": "string", "enum": values })
    ```
    (If the field itself has an empty description and `ty.description` is non-empty, or options have descriptions, you can optionally append option guidance into the field's schema `"description"`, while keeping `"enum": [...]` strictly the option `value` strings!)
  - In `compile_schema(type_id)`:
    - If `ty.kind == CustomTypeKind::Enum`, compile to `{ "type": "string", "enum": [...] }` (with optional `"description"`).
    - Add a helper on `CustomTypeService`: `pub async fn compile_struct_schema(&self, id: Uuid) -> Res<Value>` (or validate `ty.kind == CustomTypeKind::Struct` in `gemini` node's `output_type_id` check so selecting an Enum as a Gemini struct output fails clearly, and validate `ty.kind == CustomTypeKind::Struct` in `workflows_api.rs::check_input_type`!).
- In `to_prompt_fields` (used by `await_input`):
  - `TypeFieldKind::EnumRef { type_id }` → `(PromptFieldType::Select, enum_values.iter().map(|v| v.value.clone()).collect())` (resolving from `by_id`).
- Add a clean helper on `CustomTypeService`:
  - `pub async fn get_enum_options(&self, id: Uuid) -> Res<Vec<EnumOptionSpec>>` — loads the type, verifies `kind == CustomTypeKind::Enum`, and returns its `enum_values` (used directly by Task 11's `gemini_decision`!).

---

## Part 5: OpenAPI & Frontend (`web/src/features/types/` & Studio)

1. Regenerate OpenAPI schema and TypeScript types:
   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   (cd web && bun --bun run gen:api)
   ```
2. Update `web/src/features/types/typeModel.ts`:
   - Add `"enum_ref"` to `KINDS` (`{ kind: "enum_ref", label: "Enum type" }`).
   - Update `blankKind`, `compileSchema`, `expandTypeFields`, and `typesContaining` to handle `CustomType.kind === "enum"` and `TypeFieldKind` `{ kind: "enum_ref", type_id }`.
3. Update `web/src/features/types/TypeFormDrawer.tsx`:
   - Accept optional `defaultKind?: "struct" | "enum"` prop (defaults to `"struct"`).
   - For new types (`!type`), show a clean 2-button toggle at top: **Struct (object)** vs **Enum (options list)**.
   - For existing types (`type !== null`), display a read-only pill (`Struct` or `Enum`) so `kind` cannot be accidentally flipped.
   - When `kind === "enum"`:
     - Render an **Options** editor: list of rows with `Value` input (`font-mono`), `Description` input (`optional guidance for AI classification`), reorder Up/Down, Delete, and **"+ Add option"** button.
     - Validate non-empty unique values, at least 1 option (with a helpful hint: *"Add at least 2 options to use with Gemini Decision"*).
     - Live JSON Schema preview shows `{ "type": "string", "enum": [...] }`.
   - When `kind === "struct"`:
     - Filter `structChoices` to `t.kind === "struct"` (excluding self/ancestors).
     - Add `enumChoices` filtered to `t.kind === "enum"` for the `"enum_ref"` field kind dropdown.
4. Update `web/src/features/types/TypePicker.tsx`:
   - Add optional prop `filterKind?: "struct" | "enum" | "all"` (default `"struct"`, so all existing callers — Workflow Input Type, Node Output Type, Gemini Output Type — only show Structs and never accidentally offer an Enum!).
   - When `filterKind === "enum"`:
     - Filter dropdown options to `t.kind === "enum"`.
     - Hide the "New type from JSON" button (JSON inference is for structs).
     - Pass `defaultKind="enum"` to `TypeFormDrawer` when clicking "+ New type"!
5. Update `web/src/features/types/TypedObjectForm.tsx`:
   - Handle `field_type.kind === "enum_ref"` by rendering a `<select>` populated with `typesById.get(field_type.type_id)?.enum_values` (showing `value` and optional description).
6. Update `web/src/features/workflows/components/StudioTypesDrawer.tsx` (and `web/src/features/types/TypesPage.tsx` if present):
   - Show a compact `Struct` / `Enum` pill badge next to each type's name and display option count (`5 options`) for enums vs field count (`4 fields`) for structs.

---

## Tests to Write

1. **Core unit tests (`crates/caviar-core/src/custom_types.rs`)**:
   - Creating a valid `Enum` type with values + descriptions; rejecting empty options, blank value, duplicate value.
   - Struct referencing an `Enum` via `EnumRef`: compiles JSON Schema to `{ "type": "string", "enum": [...] }` and `to_prompt_fields` to `Select`.
   - Kind mismatch rejected: `Struct { type_id: enum_id }` → `Invalid`; `EnumRef { type_id: struct_id }` → `Invalid`.
   - Updating a type cannot flip `kind` (`struct` ↔ `enum`).
   - Deleting an `Enum` type referenced by a `Struct` returns `Conflict`.
2. **HTTP integration tests (`crates/caviar-server/tests/types_api_test.rs`)**:
   - `POST /api/v1/types` creating an `enum` type (`PackageStatus`), then creating a `struct` type with an `enum_ref` field pointing to it, verifying `GET /api/v1/types/{id}/schema` contains `"enum": [...]`.
   - `POST /api/v1/workflows` with `input_type_id` pointing to an `enum` type → `422`.
   - `DELETE /api/v1/types/{enum_id}` while referenced by a struct → `409`; after removing the reference → `204`.

---

## Files to Touch
- `crates/caviar-storage/migrations/0009_enum_types.sql` (new)
- `crates/caviar-protocol/src/types.rs`
- `crates/caviar-storage/src/custom_types.rs`
- `crates/caviar-core/src/custom_types.rs`
- `crates/caviar-server/src/workflows_api.rs`
- `crates/caviar-nodes/src/gemini.rs` (reject non-struct `output_type_id`)
- `crates/caviar-server/tests/types_api_test.rs`
- `web/openapi.json` (generated)
- `web/src/api/schema.d.ts` (generated)
- `web/src/features/types/typeModel.ts`
- `web/src/features/types/TypeFormDrawer.tsx`
- `web/src/features/types/TypePicker.tsx`
- `web/src/features/types/TypedObjectForm.tsx`
- `web/src/features/workflows/components/StudioTypesDrawer.tsx`
- Any Types list page (`web/src/features/types/` or `web/src/pages/` if applicable)

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun install --frozen-lockfile && bun --bun run gen:api && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
