# Task 03: JSON-to-Type Importer Drawer & Types Page Integration

## Dependencies
- Task 01 (`useBatchCreateCustomTypes` in `web/src/features/types/typesApi.ts`)
- Task 02 (`web/src/features/types/jsonInfer.ts`)

## Goal
Build `web/src/features/types/JsonImportDrawer.tsx` — a 2-step slide-over drawer where users paste JSON (or receive pre-filled JSON from Job History / Studio Debug), review & name the root type and any extracted inner structs, optionally reuse existing global types for inner structs, tweak fields, and create them all atomically. Wire an **"Import from JSON"** button into `web/src/pages/TypesPage.tsx`.

---

## Part 1: `JsonImportDrawer` Component (`web/src/features/types/JsonImportDrawer.tsx`)

### Props
```ts
export interface JsonImportDrawerProps {
  /** Pre-filled JSON text (e.g. from a node's output in Job History or Studio Debug). */
  initialJson?: string;
  /** Suggested root type name (e.g. "ParseInvoiceOutput"). */
  initialRootName?: string;
  /** Called after the batch is created; `created[0]` is always the root type. */
  onCreated?: (created: CustomType[]) => void;
  onClose: () => void;
}
```

### Behavior & UX

#### Step 1: Input JSON
- If `initialJson` is provided on mount:
  - Immediately run `inferTypesFromJson(initialJson, initialRootName ?? "ImportedType", typesById)`.
  - If inference succeeds, open directly on **Step 2 (Review & Name)** (with a **"← Back to JSON"** button so the user can still inspect or edit the pasted JSON).
  - If inference fails, stay on **Step 1** with the error shown.
- Otherwise, start on **Step 1**:
  - **Root type name** `<input>` (default `initialRootName ?? ""`, placeholder e.g. `InvoiceExtract`).
  - **JSON sample** `<textarea>` (monospace, ~12–14 rows, placeholder showing a small object example, helper text noting that a single JSON object or an array of sample objects are both supported).
  - Inline error message if JSON is invalid or not an object / array of objects.
  - Footer buttons: **Cancel**, **Analyze JSON** (primary).

#### Step 2: Review & Name Extracted Types
- Header summary: e.g. `"3 types to create (1 root, 2 inner)"` (dynamically updates when an inner type is switched to **"Reuse existing"**).
- Render one card per `InferredTypeDraft` (root first, clearly badged `Root`, followed by inner structs badged `Inner`):
  - **Card Header**:
    - Editable **Type name** `<input>` (disabled/hidden when `reuseTypeId` is set).
    - For non-root (`!draft.isRoot`) cards: a compact toggle or `<select>` allowing **"Create new"** vs **"Reuse existing: `<TypeName>`"** (lists all existing global `CustomType`s sorted alphabetically).
    - If an inner card is no longer referenced by any active draft (because its parent was switched to reuse an existing type), show it dimmed with a note `"Skipped (parent reuses existing type)"` or hide it.
  - **Card Body** (when creating new):
    - Optional short **Description** `<input>`.
    - Compact table/list of `draft.fields`:
      - Field **name** `<input>` (monospace)
      - Field **kind** `<select>` (`string`, `integer`, `number`, `boolean`, `enum`, `array`, `struct`)
        - For `enum`: comma-separated values input (matching `TypeFormDrawer.tsx` pattern)
        - For `array`: item kind picker
        - For `struct`: displays the linked draft type name (or lets user pick from active drafts + existing global types, excluding self to prevent cycles)
      - **Required** checkbox
      - **Remove field** trash icon button (disabled if only 1 field remains)
      - If `field.warning` is set, display a small amber/warning hint line right under the row (e.g. `Value was null — defaulted to string; verify type`).
    - Show per-card validation errors from `validateDrafts(drafts, typesById)` when the user has attempted to submit (or live for name collisions).
- **Footer**:
  - **← Back to JSON** (ghost button, returns to Step 1 preserving `rawJson`)
  - **Cancel**
  - **Create {N} type(s)** (primary button, shows spinner while `batchCreate.isPending`, disabled if `N === 0`)
- **On Submit**:
  - Validate with `validateDrafts(drafts, typesById)`. If any errors exist, mark `touched = true` and do not submit.
  - Build payload with `buildBatchPayload(drafts)` and call `useBatchCreateCustomTypes().mutate(payload)`.
  - Show `ErrorBanner` on API error (`409` / `422`).
  - On success:
    - Show toast: e.g. `Created ${created[0].name}` (or `Created ${created[0].name} (+${created.length - 1} inner)`).
    - Call `onCreated?.(created)` and `onClose()`.

### Visual Consistency
- Use Caviar's existing `Drawer`, `Button`, `ErrorBanner`, `Field`, `inputClass`, `textareaClass` from `web/src/components/Drawer.tsx` and `web/src/components/ui.tsx`.
- Follow the exact visual conventions of `web/src/features/types/TypeFormDrawer.tsx` (Tailwind utility classes, `text-[12px]`, `border-subtle`, `bg-elevated`, `text-bright`, `text-muted`).

---

## Part 2: Wire into `TypesPage.tsx` (`web/src/pages/TypesPage.tsx`)

- Add an **"Import from JSON"** button (e.g. `variant="secondary"` or `variant="ghost"` with `Braces` or `FileJson` icon from `lucide-react`) right next to **"New type"** in `PageHeader`'s `actions`.
- Track `const [importing, setImporting] = useState(false);`.
- Render `{importing && <JsonImportDrawer onClose={() => setImporting(false)} />}`.

---

## Files to Touch
- **Create**: `web/src/features/types/JsonImportDrawer.tsx`
- **Edit**: `web/src/pages/TypesPage.tsx`

## Verification
```bash
cd web && npm run typecheck && npm run lint && npm run build
```
Manual smoke test (if running dev server):
1. Go to **Types** → click **Import from JSON**.
2. Paste a nested JSON object with an array of objects, a `null` field, and an integer + float.
3. Verify Step 2 shows the root type + inner structs with warnings on `null`, rename an inner type, toggle one to reuse an existing type, click **Create**, and verify the new types appear immediately in the table.
