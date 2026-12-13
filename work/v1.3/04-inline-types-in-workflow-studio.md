# Task 04: Add, Import & Edit Types Inside Workflow Studio

## Dependencies
- Task 03 (`JsonImportDrawer` in `web/src/features/types/JsonImportDrawer.tsx`).

## Goal
Eliminate tab-switching when authoring workflows by letting users create, import from JSON, or edit Complex Types directly inside Workflow Studio through:
1. A reusable `TypePicker` component with inline **`+ New`**, **`From JSON`**, and **`Edit`** actions (used in `NodeInspector` and `WorkflowSettingsModal`).
2. A **"Types"** slide-over drawer accessible from the Studio top toolbar, pinning types used by the current workflow at the top.

---

## Part 1: Reusable `TypePicker` Component (`web/src/features/types/TypePicker.tsx`)

Create `web/src/features/types/TypePicker.tsx`:

```ts
export interface TypePickerProps {
  /** Currently selected CustomType ID, or null/empty for none. */
  value: string | null;
  onChange: (typeId: string | null) => void;
  /** Label for the empty option (default: "None"). */
  emptyLabel?: string;
  /** Accessible label for the <select>. */
  ariaLabel?: string;
  /** Optional className for the wrapper. */
  className?: string;
}
```

### Behavior
- Uses `useCustomTypes()`, `useTypesById()`, `useCreateCustomType()`, `useUpdateCustomType()`, and `useToast()` internally so any consumer gets full inline create/import/edit for free!
- Renders a compact horizontal row:
  - `<select>` listing all global types sorted by name (`emptyLabel` first; if `value` is set to an ID not found in `types.data`, render a fallback `<option value={value}>Deleted type</option>` so nothing is silently lost).
  - Compact icon buttons right beside the `<select>`:
    - **Edit (`Pencil`)** — visible/enabled when `selectedType` exists; opens `TypeFormDrawer` for `selectedType`.
    - **New (`Plus`)** — opens `TypeFormDrawer` in create mode; on success, calls `onChange(created.id)` so the new type is automatically selected!
    - **From JSON (`Braces` or `FileJson`)** — opens `JsonImportDrawer`; on success (`created`), calls `onChange(created[0].id)` so the new root type is automatically selected!
- Because `TypeFormDrawer` and `JsonImportDrawer` render via `Drawer` (fixed overlay), verify z-index / stacking works cleanly even when `TypePicker` is rendered inside `WorkflowSettingsModal` (e.g., if `WorkflowSettingsModal` uses `z-40`/`z-50`, ensure `Drawer` renders above it or uses a portal if needed — check `web/src/components/Drawer.tsx` and `WorkflowSettingsModal.tsx`).

---

## Part 2: Adopt `TypePicker` in `NodeInspector` & `WorkflowSettingsModal`

1. **`web/src/features/workflows/components/NodeInspector.tsx`**:
   - Update `OutputTypeField` (currently lines ~334–370) to use `TypePicker` instead of a bare `<select>`.
   - Update Gemini's `output_type_id` structured input (currently lines ~173–203) to use `TypePicker` as well (keeping `node.data.input.output_type_id` and `node.data.output_type_id` in sync exactly as before).
   - Keep existing helper text (`"Variable hints under parsed.*"`, `"Enforces JSON schema"`, etc.) intact.
2. **`web/src/features/workflows/components/WorkflowSettingsModal.tsx`**:
   - Replace the `<select>` for `draft.input_type_id` (around lines 80–90) with `TypePicker` (`emptyLabel="None (free-form JSON)"`).
   - Verify that creating/editing a type from inside `WorkflowSettingsModal` does **not** close or reset `WorkflowSettingsModal`'s unsaved `draft` state.

---

## Part 3: Studio Toolbar **"Types"** Slide-Over Drawer

Create `web/src/features/workflows/components/StudioTypesDrawer.tsx`:

### Props
```ts
export interface StudioTypesDrawerProps {
  /** Type IDs currently referenced by this workflow (input_type_id + all nodes' output_type_id / gemini input.output_type_id). */
  usedTypeIds: Set<string>;
  onClose: () => void;
}
```

### Behavior
- Uses `Drawer` (slide-over from the right) with title `"Types"`.
- Top action bar inside the drawer:
  - Search `<input>` filtering types by name or field name.
  - **`+ New`** button (opens `TypeFormDrawer`).
  - **`From JSON`** button (opens `JsonImportDrawer`).
- Renders two sections (when `usedTypeIds.size > 0`):
  1. **Used in this workflow** — pinned at the top so the user can jump straight to the types relevant to the workflow they're editing.
  2. **All other types** — remaining global types sorted alphabetically.
- Each type row shows:
  - Type name (clickable to edit in `TypeFormDrawer`) + optional description.
  - Compact field chips (`name: kind`, matching `TypesPage.tsx`).
  - Edit (`Pencil`) icon button.
- Note: Keep delete on the main `TypesPage` (or include delete with confirm if straightforward — optional, edit/create/import are the core workflows here).

### Wire into `web/src/features/workflows/WorkflowStudioPage.tsx`
- Compute `usedTypeIds` with `useMemo` from:
  - `meta.input_type_id` (if set)
  - For each node in `nodes`: `node.data.output_type_id`, plus for `node.data.node_key === "gemini"` `node.data.input.output_type_id` (if string).
- Add a **`Types`** button (e.g. `variant="ghost"` or `variant="secondary"`, `Braces` or `Shapes` icon) in the Studio top toolbar (next to Settings / Save / Run).
- Clicking toggles `typesDrawerOpen`, rendering `{typesDrawerOpen && <StudioTypesDrawer usedTypeIds={usedTypeIds} onClose={() => setTypesDrawerOpen(false)} />}`.
- Verify that creating or editing a type inside Studio does **not** discard unsaved canvas/node edits, and immediately updates the variable picker hints (via React Query `"types"` cache invalidation).

---

## Files to Touch
- **Create**: `web/src/features/types/TypePicker.tsx`
- **Create**: `web/src/features/workflows/components/StudioTypesDrawer.tsx`
- **Edit**: `web/src/features/workflows/components/NodeInspector.tsx`
- **Edit**: `web/src/features/workflows/components/WorkflowSettingsModal.tsx`
- **Edit**: `web/src/features/workflows/WorkflowStudioPage.tsx`
- **Check/Edit if needed**: `web/src/components/Drawer.tsx` (z-index stacking when opened over a modal)

## Verification
```bash
cd web && npm run typecheck && npm run lint && npm run build
```
Manual smoke test:
1. Open a workflow in Studio, select a node, click `+` next to Output Type → create a type → verify it is auto-selected and appears in downstream variable hints.
2. Click the pencil icon next to the selected type → add a field → save → verify downstream variable hints update without losing unsaved workflow edits.
3. Open Workflow Settings → use `TypePicker` to import a type from JSON → verify it auto-selects as `input_type_id` and `WorkflowSettingsModal` stays open with draft intact.
4. Click **Types** in the Studio toolbar → verify types used by the workflow are pinned at the top.
