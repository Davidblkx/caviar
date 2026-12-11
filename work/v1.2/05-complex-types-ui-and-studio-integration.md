# Task 05: Complex Types UI, Typed Manual Run Form & Workflow Studio Integration

## Dependencies
- **Task 04** (`04-complex-types-backend-and-api.md`) must be completed first.

## Goal
Build the frontend experience for Complex Types:
1. A **Types** management page/drawer to create, edit, and delete global structs.
2. **Typed Manual Run & Debug Run forms**: when a workflow has an `input_type_id`, render a structured form instead of raw JSON (with a toggle to switch to raw JSON if needed).
3. **Workflow Studio integration**:
   - Assign an `Input type` to a workflow and an `Output type` to nodes.
   - Custom structured field editors for **`Transform`** and **`AwaitInput`** nodes (so users don't have to hand-write JSON for `fields`).
   - Rich **Variable Picker hints** (`$input.<field>`, `<node>.<field>`, nested dot paths) derived from Complex Types and `transform` fields.

---

## Part 1: Types API Hooks & Management UI (`web/src/features/types/`)

1. Create `web/src/features/types/typesApi.ts`:
   - TanStack Query hooks wrapping `/api/v1/types`: `useCustomTypes()`, `useCreateCustomType()`, `useUpdateCustomType()`, `useDeleteCustomType()`.
2. Create `web/src/pages/TypesPage.tsx` (and add a `"Types"` navigation item in the sidebar/router, e.g. `/types`, alongside Workflows / Jobs / Finance / Settings):
   - Table/grid listing all global types (`name`, `description`, field count, field summary badges, Edit / Delete actions).
   - **Type Form Drawer** (`web/src/features/types/TypeFormDrawer.tsx`):
     - `Name` (required), `Description` (optional).
     - Dynamic field builder list (add, remove, reorder up/down):
       - `name` (identifier input)
       - `field_type` selector: `String`, `Integer`, `Number`, `Boolean`, `Enum` (comma-separated or chip list of values), `Array` (nested item type selector: primitive / enum / struct), `Struct` (dropdown of existing types excluding self to avoid cycles)
       - `required` checkbox
       - `description` input
     - Live collapsible **JSON Schema preview** (optional nice-to-have via `GET /api/v1/types/{id}/schema` or local preview).

---

## Part 2: Typed Manual Run & Debug Run Forms

1. Create reusable component `web/src/features/types/TypedObjectForm.tsx`:
   - Props: `typeId: string`, `typesById: Map<string, CustomTypeDto>`, `value: Record<string, unknown>`, `onChange: (next: Record<string, unknown>) => void`.
   - Recursively renders form controls for each `TypeFieldSpec`:
     - `string` → `<input type="text">` (or textarea if description hints multiline)
     - `integer` → `<input type="number" step="1">`
     - `number` → `<input type="number" step="any">`
     - `boolean` → `<input type="checkbox">`
     - `enum` → `<select>` with options
     - `struct` → nested bordered fieldset with struct title + recursive fields
     - `array` → list of item editors with `+ Add item` and remove buttons
   - Displays field `description` as subtle helper text and `*` for `required` fields.
   - Coerces values to proper JS types (`number`, `boolean`, etc.) so the emitted JSON matches the schema.
2. Update `web/src/features/workflows/components/ManualRunModal.tsx` and `web/src/features/workflows/components/DebugRunModal.tsx`:
   - Fetch workflow's `input_type_id` (passed as a prop from `WorkflowList`, `WorkflowStudioPage`, etc.) and custom types via `useCustomTypes()`.
   - If `input_type_id` is set and found:
     - Default to **Form** mode rendering `<TypedObjectForm />`.
     - Include a `Form / Raw JSON` toggle so power users can still paste raw JSON when needed.
     - Validate required fields before submitting.
   - Keep `FileDropZone` intact below the form/JSON editor.

---

## Part 3: Workflow Studio Integration

1. **Workflow Input Type selector** (`web/src/pages/WorkflowStudioPage.tsx` or workflow metadata bar/settings drawer):
   - Add an `Input type` `<select>` (`None` + all global types) that updates `workflow.input_type_id` and persists on Save.
2. **Node Output Type selector** (`web/src/features/workflows/components/NodeInspector.tsx`):
   - Allow selecting an optional `Output type` (`node.output_type_id`) in `NodeInspector` (for `transform`, `openrouter`, `gemini`, `await_input`, or any node).
3. **Custom `Transform` Field Editor** (`web/src/features/workflows/components/TransformFieldsEditor.tsx`):
   - In `NodeInspector.tsx`, when `entry.key === "transform" && field.name === "fields"`, render `TransformFieldsEditor` instead of raw `JsonEditor` (with a `Raw JSON` toggle fallback):
     - If `node.output_type_id` is set: render one pre-labeled row per field of the selected struct (showing field name, type badge, required `*`, description, and an expression/template text input with `{ } Var` `VariablePickerPopover`!).
     - Even without `output_type_id`: render an ergonomic key → value/expression row list (`+ Add field`, delete row, each value having `{ } Var` picker) so users never have to hand-escape JSON quotes!
4. **Custom `AwaitInput` Field Editor** (`web/src/features/workflows/components/AwaitInputFieldsEditor.tsx`):
   - In `NodeInspector.tsx`, when `entry.key === "await_input" && field.name === "fields"`, render `AwaitInputFieldsEditor` (with `Raw JSON` toggle fallback):
     - Includes an **"Import from Type"** / **"Bind Type"** dropdown that populates `fields` from a chosen Complex Type's scalar/enum fields (and sets `node.output_type_id`).
     - Renders an editable list of form fields (`name`, `label`, `field_type`: text/number/bool/select, `required`, `options` for select, `default` with `{ } Var` picker).
5. **Variable Picker & Graph Hints** (`web/src/features/workflows/graphUtils.ts` & `web/src/features/workflows/components/VariablePickerPopover.tsx`):
   - Add a helper `expandTypeFields(typeId, typesById, prefix, depth)` that recursively flattens a `CustomTypeDto` into `NodeField[]` dot paths (e.g. `customer.name`, `customer.email`, `items`) with type and description!
   - Update `useVariableGroups` in `VariablePickerPopover.tsx`:
     - Under **Trigger input (`$input`)**: if the workflow has `input_type_id`, include all expanded fields (`$input.<field>`, `$input.<nested>.<field>`).
     - Under **Previous node (`$`)** and **Ancestor nodes**:
       - If an upstream node has `output_type_id` set:
         - For `openrouter` / `gemini` nodes: expose `parsed.<field>` paths under the `ok` branch!
         - For `transform` / `await_input` / other nodes: expose `<field>` paths directly on the branch!
       - For `transform` nodes *without* `output_type_id`: inspect `Object.keys(node.input.fields)` in `branchesFor` (`graphUtils.ts:104-134`) so downstream nodes still get variable hints for all transform keys!

---

## Files to Touch
- `web/src/features/types/typesApi.ts` (new)
- `web/src/features/types/TypeFormDrawer.tsx` (new)
- `web/src/features/types/TypedObjectForm.tsx` (new)
- `web/src/pages/TypesPage.tsx` (new)
- `web/src/App.tsx` / navigation layout (add `/types` route & nav link)
- `web/src/features/workflows/components/ManualRunModal.tsx`
- `web/src/features/workflows/components/DebugRunModal.tsx`
- `web/src/features/workflows/components/NodeInspector.tsx`
- `web/src/features/workflows/components/TransformFieldsEditor.tsx` (new)
- `web/src/features/workflows/components/AwaitInputFieldsEditor.tsx` (new)
- `web/src/features/workflows/components/VariablePickerPopover.tsx`
- `web/src/features/workflows/graphUtils.ts`
- `web/src/pages/WorkflowStudioPage.tsx`

## Verification
```bash
cd web && npm run build
```
Manual smoke test checklist:
- Create a nested type (e.g. `InvoiceItem` + `InvoiceData` with `items: Array<InvoiceItem>` and an `Enum` field) on `/types`.
- Assign `InvoiceData` as a workflow's Input Type and open Manual Run → verify typed form renders and submits valid JSON.
- Assign a type to a `Transform` node and `AwaitInput` node → verify field-by-field editor renders and downstream node's `{ } Var` picker suggests all fields and nested dot paths.
