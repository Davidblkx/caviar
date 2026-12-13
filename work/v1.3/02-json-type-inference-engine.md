# Task 02: Pure JSON-to-Types Inference Engine (`jsonInfer.ts`)

## Dependencies
- Task 01 (`BatchCreateTypesRequest` & `BatchCreateTypeItem` in `web/src/api/types.ts`).

## Goal
Build a pure, well-documented TypeScript module `web/src/features/types/jsonInfer.ts` (no React imports) that parses a JSON string (single object or array of sample objects), infers a root Complex Type plus any nested inner structs, records warnings for ambiguous cases, and converts the user-reviewed drafts into a `BatchCreateTypesRequest` ready for `POST /api/v1/types/batch`.

---

## Data Structures (`web/src/features/types/jsonInfer.ts`)

```ts
import type {
  BatchCreateTypesRequest,
  CustomType,
  TypeFieldKind,
  TypeFieldSpec,
} from "../../api/types.ts";
import { FIELD_NAME_RE, TYPE_NAME_RE, type TypesById } from "./typeModel.ts";

export interface DraftField extends TypeFieldSpec {
  /** Stable client-side key for React lists. */
  key: string;
  /** Optional human-readable hint when inference was ambiguous (e.g. null value, empty array, renamed key). */
  warning?: string;
}

export interface InferredTypeDraft {
  /** Placeholder UUID used for internal Struct references before saving. */
  clientId: string;
  /** Suggested or user-edited type name (PascalCase by default). */
  name: string;
  description: string;
  /** True for the top-level root type (cannot be switched to "reuse existing"). */
  isRoot: boolean;
  /**
   * Optional ID of an existing global CustomType to reuse instead of creating this inner type.
   * When set, parent struct fields pointing at `clientId` are rewritten to `reuseTypeId` and
   * this draft is omitted from the batch request.
   */
  reuseTypeId: string | null;
  fields: DraftField[];
}

export type InferResult =
  | { ok: true; drafts: InferredTypeDraft[] }
  | { ok: false; error: string };
```

---

## Inference Rules (`inferTypesFromJson(rawJson: string, rootName: string, existingTypes: TypesById): InferResult`)

### 1. Parsing & Root Validation
- Parse with `JSON.parse(rawJson)`. On failure, return `{ ok: false, error: "Invalid JSON: ..." }`.
- Accepted root shapes:
  - A **plain JSON object** (`typeof v === "object" && v !== null && !Array.isArray(v)`) with at least 1 key.
  - A **non-empty JSON array of plain objects** (e.g., multiple sample outputs from history). Merge all elements as samples of the same root struct: any key present in *all* elements defaults to `required: true`; keys missing in at least one element default to `required: false`.
- Reject primitives, `null`, empty objects `{}`, empty arrays `[]`, or arrays containing non-objects with a clear `{ ok: false, error }`.

### 2. Naming & Sanitization Helpers
- `suggestTypeName(rawKey: string, singularize?: boolean): string`
  - Converts `snake_case`, `kebab-case`, `camelCase`, or spaces into `PascalCase` (e.g., `shipping_address` → `ShippingAddress`, `line-items` → `LineItems`).
  - When `singularize` is `true` (for array-of-objects keys), apply simple, predictable singularization:
    - `*ies` (len > 3) → `*y` (e.g., `categories` → `Category`)
    - `*ses` / `*xes` / `*ches` / `*shes` → drop `es` (e.g., `addresses` → `Address`)
    - `*s` (not `*ss`, len > 2) → drop `s` (e.g., `line_items` → `LineItem`)
  - Clamp to 64 chars and ensure it matches `TYPE_NAME_RE` (fallback `"Item"` / `"Record"`).
- `allocateUniqueName(base: string, taken: Set<string>): string`
  - If `base` is not in `taken`, add and return `base`. Otherwise try `${base}2`, `${base}3`, etc.
  - Seed `taken` with all existing type names from `existingTypes` so suggested names never collide with existing global types by default!
- `sanitizeFieldName(rawKey: string, usedInStruct: Set<string>): { name: string; renamedFrom?: string }`
  - Replace invalid characters with `_`, prefix `_` if it starts with a digit, collapse repeated `_`, fallback to `"field"` if empty.
  - Deduplicate against `usedInStruct` (`name_2`, `name_3`, ...).
  - If the result differs from `rawKey`, record `renamedFrom: rawKey` so the field gets a warning (`Renamed from "${rawKey}" to match identifier rules`).

### 3. Value-to-Kind Inference (`inferKind`)
Given one or more sample values for a field (from a single object or merged across an array of objects):
- Filter out `undefined` (missing key in some samples) and `null`:
  - If any sample was `undefined` or `null`, set `required = false`.
  - If **all** samples are `null`: return `{ kind: "string" }` with `required: false` and warning `"Value was null — defaulted to string; verify type"`.
- **Single primitive kind**:
  - All `string` → `{ kind: "string" }`
  - All `boolean` → `{ kind: "boolean" }`
  - All `number`:
    - If every number satisfies `Number.isInteger(n)` → `{ kind: "integer" }`
    - Otherwise → `{ kind: "number" }`
- **Mixed primitives** (e.g. string + number across array samples):
  - Default to `{ kind: "string" }` with warning `"Mixed value types across samples — defaulted to string"`.
- **Plain objects**:
  - Merge all object samples into an inner `InferredTypeDraft` (with `isRoot: false`, `reuseTypeId: null`, fresh `clientId: crypto.randomUUID()`, suggested name from the field key).
  - If the object has 0 keys (`{}`), don't create an invalid 0-field struct; instead default the field to `{ kind: "string" }` with warning `"Empty object {} cannot be a struct — defaulted to string"`.
  - Otherwise, return `{ kind: "struct", type_id: childDraft.clientId }`.
- **Arrays**:
  - Flatten elements across all array samples.
  - If 0 elements total (`[]`): return `{ kind: "array", items: { kind: "string" } }` with warning `"Empty array — defaulted to string[]; verify item type"`.
  - If elements are plain objects: merge all non-null object elements into an inner `InferredTypeDraft` (passing `singularize = true` for its suggested name) and return `{ kind: "array", items: { kind: "struct", type_id: childDraft.clientId } }`.
  - If elements are primitives or nested arrays: recursively infer the item kind and return `{ kind: "array", items }`.
- **Order of returned `drafts`**:
  - Root type first (`drafts[0]`, `isRoot: true`), followed by extracted inner structs in breadth-first or encounter order.
- **Depth guard**:
  - Respect `MAX_DEPTH` (`16`, from `typeModel.ts`). Beyond max depth, fall back to `{ kind: "string" }` with a warning.

---

## Batch Payload Builder & Validation Helpers

Export two pure helpers for the UI (`JsonImportDrawer.tsx`):

1. `validateDrafts(drafts: InferredTypeDraft[], existingTypes: TypesById): Record<string, string[]>`
   - Validates every active draft (i.e. `draft.reuseTypeId === null`):
     - `name` trimmed matches `TYPE_NAME_RE`.
     - `name` does not collide with another active draft's name or an existing type in `existingTypes`.
     - `fields.length >= 1`.
     - Every field name matches `FIELD_NAME_RE` and is unique within the draft.
     - Enum fields have at least 1 non-empty value; struct fields have a non-empty `type_id`.
   - Returns a map of `clientId → error messages[]` (empty map means valid).

2. `buildBatchPayload(drafts: InferredTypeDraft[]): BatchCreateTypesRequest`
   - Collects `reuseMap: Map<string, string>` for every draft where `draft.reuseTypeId !== null` (`draft.clientId → draft.reuseTypeId`).
   - Drops any draft that has `reuseTypeId !== null` **and** any inner draft that is no longer referenced by any active draft (e.g., if the user switched a parent inner struct to reuse an existing type, its orphaned sub-structs shouldn't be created!).
   - Rewrites `TypeFieldKind::Struct { type_id }` (recursively through `Array { items }`) using `reuseMap`.
   - Returns `{ items: activeDrafts.map(...) }` preserving root-first order (`items[0]` is always the root type).

3. `suggestRootName(hint?: string): string`
   - Exported helper used by Task 05 (e.g., `"parse_invoice"` → `"ParseInvoiceOutput"`, or `"MyType"` if empty).

---

## Files to Touch
- **Create**: `web/src/features/types/jsonInfer.ts`

## Verification
Since `web/` uses TypeScript + ESLint + Vite without a separate JS test runner, verify:
1. Run a quick Node sanity check against `jsonInfer.ts` (if Node supports `--experimental-strip-types` or via a small inline verification) covering:
   - Flat object with strings, ints, floats, booleans, `null`
   - Nested object + array of objects with optional fields
   - Root array of sample objects
   - Empty array `[]` and empty object `{}` warnings
   - Invalid field key sanitization (`"unit-price"` → `"unit_price"`)
   - `buildBatchPayload` rewriting `reuseTypeId` and pruning orphaned grandchildren
2. Run standard frontend checks:
   ```bash
   cd web && npm run typecheck && npm run lint && npm run build
   ```
