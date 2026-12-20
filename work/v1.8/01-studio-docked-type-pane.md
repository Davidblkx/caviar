# Task 01: Non-Modal Docked Type Pane in Workflow Studio (#1)

## Dependencies
- None (frontend-only, builds on v1.7 workflow-scoped types).

## Goal
Eliminate the modal drawer interruption when editing Complex Types in Workflow Studio by introducing a **non-modal `DockedTypePane`** that stays open alongside `NodeInspector`:
1. **Refactor `web/src/features/types/TypeFormDrawer.tsx`**:
   - Extract the form state, validation, fields/options editors, JSON Schema preview, and submit logic into an exported **`TypeFormBody`** component (or hook + body) that renders a `<form>` without the `Drawer` modal portal.
   - Keep `TypeFormDrawer` as a thin wrapper around `Drawer` + `TypeFormBody` so all existing callers outside Studio (`TypesPage`, `WorkflowSettingsModal`, `JsonImportDrawer`, etc.) behave identically.
   - Add an optional `onOpenNestedType?: (typeId: string) => void` prop to `TypeFormBody` / `KindOptions` so any `struct` or `enum_ref` field (including inside `array` items) renders a small pencil/jump icon button next to the `<select>` when a referenced type is selected.
2. **Build `web/src/features/workflows/components/DockedTypePane.tsx`**:
   - Non-modal side panel (`w-[420px] shrink-0 border-l border-subtle bg-surface` on wide screens; fills the right-hand `aside` on narrow screens) hosting `TypeFormBody`.
   - Manages a **breadcrumb stack** (`CustomType` / `"new"`) so clicking a nested type's jump button pushes it onto the stack (`Invoice › LineItem`), and clicking any breadcrumb crumb (or Back) returns cleanly.
   - Handles create (`useCreateCustomType`) and update (`useUpdateCustomType`) mutations with toast feedback.
     - **Important**: Saving an *existing* type keeps the pane open (updating the edited type in place rather than closing the pane!) so the user can keep iterating alongside the node prompt. Creating a *new* type invokes an optional `onCreated(created)` callback (so `TypePicker` can auto-select it) and transitions the pane to editing the newly created type.
     - Show a dirty dot / unsaved warning only if the user clicks a breadcrumb or closes with unsaved edits (simple `window.confirm` if dirty, or clean no-op if pristine).
3. **Wire into `WorkflowStudioPage.tsx`, `studioContext.ts`, `TypePicker.tsx`, and `StudioTypesDrawer.tsx`**:
   - Expose `openTypeEditor(target: DockedTypeTarget)` via `StudioContext` (or props):
     ```ts
     export type DockedTypeTarget =
       | { mode: "edit"; typeId: string }
       | { mode: "new"; defaultKind?: CustomTypeKind; lockKind?: boolean; onCreated?: (t: CustomType) => void };
     ```
   - **Layout in `WorkflowStudioPage.tsx`**:
     - **Wide screens (`wide`, `>= 1280px`)**: Render `DockedTypePane` immediately to the left of `NodeInspector` (`Canvas | DockedTypePane | NodeInspector`), so both are visible and interactive at the same time.
     - **Narrow screens (`< 1280px`)**: Inside the right-hand `aside`, show a compact two-tab header (`Node` | `Type`) whenever `dockedType` is open, letting the user switch between `NodeInspector` and `DockedTypePane` without losing unsaved state (keep both mounted or preserve state).
   - **Keyboard shortcut**: `Alt+T` (when not inside a modal):
     - If `DockedTypePane` is open on narrow screens, toggle between `Node` and `Type` tabs.
     - If `DockedTypePane` is open on wide screens, focus the first editable input in `DockedTypePane` (or toggle focus back to `NodeInspector` if focus is already inside `DockedTypePane`).
     - If `DockedTypePane` is closed and the selected node has a bound type (`output_type_id`, `input.output_type_id`, or first `enum_type_id` in `gemini_decision.questions`), open that type in `DockedTypePane`.
   - **Route Studio edits to `DockedTypePane`**:
     - In `TypePicker.tsx`: read optional `openTypeEditor` from `useStudio()`. When present (inside Studio, and **not** inside a modal like `WorkflowSettingsModal` — pass a prop `preferModal?: boolean` or check `openTypeEditor` only when not overridden), clicking the Edit (pencil) or New (`+`) button calls `openTypeEditor(...)` instead of opening the modal `TypeFormDrawer`.
     - In `StudioTypesDrawer.tsx`: clicking a type name, Edit button, or New button calls `onOpenTypeEditor(...)` and closes `StudioTypesDrawer` so the user lands directly in the non-modal `DockedTypePane` beside `NodeInspector`.

---

## Part 1: Extract `TypeFormBody` in `web/src/features/types/TypeFormDrawer.tsx`

### Refactoring Plan
1. Extract the inner form state and JSX from `TypeFormDrawer` into an exported component:
   ```ts
   export interface TypeFormBodyProps {
     type: CustomType | null;
     defaultKind?: CustomTypeKind;
     lockKind?: boolean;
     defaultFolderId?: string | null;
     workflowId?: string;
     typesById: TypesById;
     busy: boolean;
     error: unknown;
     onSave: (body: CustomTypeInput) => void;
     onCancel?: () => void;
     /** Optional callback to jump into a referenced nested struct/enum type. */
     onOpenNestedType?: (typeId: string) => void;
     /** Optional callback notified whenever dirty state changes. */
     onDirtyChange?: (dirty: boolean) => void;
     /** Optional form id so an external footer button (like Drawer's footer) can submit it. */
     formId?: string;
     /** Whether to render inline footer buttons (false when wrapped in Drawer, true when docked). */
     showFooter?: boolean;
     /** Label for the cancel/close button when `showFooter` is true. */
     cancelLabel?: string;
   }
   ```
   - Compute `dirty` by comparing the current normalized `body` against the initial snapshot (for edit: existing type's fields/enum_values/name/description/folder_id; for new: whether name or any field/option has been typed). Notify `onDirtyChange?.(dirty)` in an effect.
   - Keep `TypeFormDrawer` passing `formId` (or using `Drawer`'s `<form onSubmit>`), preserving the exact existing visual appearance and Enter-to-submit behavior on `/types` and modals.
2. **Nested type jump button in `KindOptions`**:
   - Thread `onOpenNestedType?: (typeId: string) => void` into `KindOptions` (including the recursive call for `array` items!).
   - When `kind.kind === "struct" || kind.kind === "enum_ref"`, wrap the `<select>` in a `flex items-center gap-1` and, when `onOpenNestedType` is provided and `kind.type_id` is non-empty and exists in `choices[kind.kind]`, render a compact icon button (`Pencil` or `ArrowUpRight`, `title="Open referenced type"`, `aria-label="Open referenced type"`) that calls `onOpenNestedType(kind.type_id)`.

---

## Part 2: Create `web/src/features/workflows/components/DockedTypePane.tsx`

### Props & State
```ts
export interface DockedTypeEntry {
  mode: "edit" | "new";
  typeId?: string;
  defaultKind?: CustomTypeKind;
  lockKind?: boolean;
  onCreated?: (t: CustomType) => void;
}

export interface DockedTypePaneProps {
  workflowId: string;
  /** Breadcrumb stack; the last item is currently active. */
  stack: DockedTypeEntry[];
  onPush: (entry: DockedTypeEntry) => void;
  onPopTo: (index: number) => void;
  /** Replace the top entry (e.g., after creating a new type, switch top entry to editing it). */
  onReplaceTop: (entry: DockedTypeEntry) => void;
  onClose: () => void;
  /** Optional className for container sizing (wide side-by-side vs narrow tabbed). */
  className?: string;
}
```

### Behavior Details
1. **Header**:
   - Breadcrumb bar showing each item in `stack` separated by `ChevronRight`:
     - Edit entry: `typeQualifiedName(t, foldersById)` (or `"Deleted type"` if missing from `typesById`).
     - New entry: `"New type"`.
     - Clicking any earlier crumb calls `onPopTo(idx)` (prompting `window.confirm("Discard unsaved type edits?")` if `dirty`).
   - Right side of header: Close (`X`) button (also checks `dirty` before closing).
2. **Body**:
   - Renders `TypeFormBody` keyed by `${current.mode}:${current.typeId ?? "new"}:${activeType?.updated_at ?? ""}` (wait: be careful not to reset unsaved edits if `updated_at` changes from our own save — actually keying by `${stack.length}:${current.mode}:${current.typeId ?? "new"}:${activeType?.updated_at ?? ""}` IS desirable after save because our save succeeds and resets dirty state to match the saved server version!).
   - If `current.mode === "edit"` and `!activeType` (e.g. type was deleted externally), show a clean empty/warning message with a Back / Close button.
   - `onOpenNestedType={(typeId) => { if (!dirty || window.confirm("Discard unsaved type edits?")) onPush({ mode: "edit", typeId }); }}`.
3. **Save behavior**:
   - **Edit**: calls `update.mutate({ id: activeType.id, body })`. On success, shows a success toast (`Type ${name} saved`) and **keeps the pane open** (does NOT close!).
   - **New**: calls `create.mutate(body)`. On success, shows a success toast (`Type ${name} created`), calls `current.onCreated?.(created)`, and calls `onReplaceTop({ mode: "edit", typeId: created.id })` so the user can immediately keep editing the newly created type.
4. **Footer**:
   - Sticky bottom bar inside the pane (`border-t border-subtle px-4 py-2.5 flex items-center justify-between`):
     - Left: subtle status (`Unsaved changes` amber dot when `dirty`, or `Saved` muted text when pristine).
     - Right: `Close` button + `Save` / `Create` primary submit button (disabled when `!dirty && mode === "edit"` or `busy`).

---

## Part 3: Studio Context, `WorkflowStudioPage`, `TypePicker`, & `StudioTypesDrawer`

### 1. `web/src/features/workflows/studioContext.ts`
Add optional `onOpenTypeEditor` to `StudioContextValue`:
```ts
export interface StudioContextValue {
  // ...existing fields...
  /** Open a type (or new type form) in Studio's non-modal DockedTypePane. */
  onOpenTypeEditor?: (entry: DockedTypeEntry) => void;
}
```

### 2. `web/src/features/workflows/WorkflowStudioPage.tsx`
- Add state:
  ```ts
  const [typeStack, setTypeStack] = useState<DockedTypeEntry[]>([]);
  const [narrowRightTab, setNarrowRightTab] = useState<"node" | "type">("node");
  ```
- Helper `openTypeEditor(entry: DockedTypeEntry)`:
  - Sets `typeStack([entry])` (replacing the root of the stack), opens the right pane (`setInspectorOpen(true)`), and sets `setNarrowRightTab("type")`.
- Pass `onOpenTypeEditor: openTypeEditor` in the `studio` context value.
- **Layout**:
  - When `wide` (`>= 1280px`):
    - Render `DockedTypePane` as an `<aside className="flex w-[420px] shrink-0 flex-col border-l border-subtle bg-surface">` immediately before the `NodeInspector` `<aside>` whenever `typeStack.length > 0`.
  - When `!wide` (`< 1280px`):
    - Keep the single right-hand overlay `<aside>` (`inspectorOpen && (selected || typeStack.length > 0)`).
    - When `typeStack.length > 0`, show a compact tab bar at the top of the `<aside>`:
      - Tab 1: `Node` (showing selected node's label/id or `"Node"`)
      - Tab 2: `Type` (showing active type name or `"New type"`)
    - Render `NodeInspector` or `DockedTypePane` based on `narrowRightTab`.
- **Keyboard shortcut (`Alt+T`)**:
  - Inside `onKeyDown` (only when `!document.querySelector("[aria-modal='true']")`):
    - Check `e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && e.key.toLowerCase() === "t"`.
    - `e.preventDefault()`.
    - If `typeStack.length > 0`:
      - On `!wide`: toggle `narrowRightTab` between `"node"` and `"type"`.
      - On `wide`: toggle DOM focus between `DockedTypePane` container ref and `NodeInspector` container ref (focusing the first `input, select, textarea` inside the target pane).
    - If `typeStack.length === 0` and `selected`:
      - Resolve the selected node's primary bound type ID:
        1. `selected.data.output_type_id` (if string and in `typesById`), else
        2. `typeof selected.data.input.output_type_id === "string"` (if in `typesById`), else
        3. For `gemini_decision`, the first question in `selected.data.input.questions` with a string `enum_type_id` in `typesById`.
      - If found, call `openTypeEditor({ mode: "edit", typeId })`.
- **Auto-switch tab on node click (narrow screens)**:
  - In ReactFlow `onNodeClick`, set `setInspectorOpen(true)` and `setNarrowRightTab("node")` so clicking a node on a narrow screen shows that node right away.

### 3. `web/src/features/types/TypePicker.tsx`
- Add optional prop `preferModal?: boolean` (default `false`).
- Read `const { onOpenTypeEditor } = useStudio();`.
- When `!preferModal && onOpenTypeEditor`:
  - Clicking Edit (pencil) calls `onOpenTypeEditor({ mode: "edit", typeId: selected.id })`.
  - Clicking New (`+`) calls `onOpenTypeEditor({ mode: "new", defaultKind: filterKind, lockKind: true, onCreated: (t) => onChange(t.id) })`.
- In `WorkflowSettingsModal.tsx` (which is already a modal dialog), pass `preferModal` to `TypePicker` so editing the workflow's input type from inside the settings modal still opens `TypeFormDrawer` cleanly on top of the modal.

### 4. `web/src/features/workflows/components/StudioTypesDrawer.tsx`
- Accept optional `onOpenTypeEditor?: (entry: DockedTypeEntry) => void`.
- When `onOpenTypeEditor` is provided:
  - Clicking a type name / Edit button calls `onOpenTypeEditor({ mode: "edit", typeId: t.id })` and `onClose()`.
  - Clicking `New` calls `onOpenTypeEditor({ mode: "new" })` and `onClose()`.
- Pass `onOpenTypeEditor={openTypeEditor}` from `WorkflowStudioPage.tsx`.

---

## Verification

1. Run frontend checks:
   ```bash
   (cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
   ```
2. Manual / browser verification:
   - On a wide viewport (`>= 1280px`), select a `gemini` node with an output type, click the pencil icon in `TypePicker` → `DockedTypePane` opens **next to** `NodeInspector` without a backdrop; both prompt and type fields are simultaneously editable.
   - Click Save in `DockedTypePane` → toast confirms save, pane stays open, `NodeInspector` remains untouched.
   - Click the jump button on a nested struct or enum field → breadcrumb updates (`Parent › Child`); clicking `Parent` returns to the parent type.
   - Open `StudioTypesDrawer`, click Edit on a type → drawer closes and `DockedTypePane` opens side-by-side.
   - Press `Alt+T` → focuses/opens the docked type pane and toggles back to `NodeInspector`.
   - Resize to `< 1280px` → right panel shows `Node | Type` tabs; `Alt+T` switches tabs.
   - Open `/types` page and `WorkflowSettingsModal` → `TypeFormDrawer` modal continues to work unchanged.
