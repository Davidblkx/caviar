# Task 02: Inline Type Description Quick-Edit in NodeInspector (#1)

## Dependencies
- **Task 01** (`01-studio-docked-type-pane.md`) — provides `onOpenTypeEditor` in `StudioContext` and `DockedTypePane` for full structural edits.

## Goal
Make the most frequent LLM authoring loop—tweaking field or enum option comments/descriptions while reading the node prompt—require **zero context switches** by embedding a compact, collapsible **`InlineTypeFieldsEditor`** directly inside `NodeInspector`:
1. **New component `web/src/features/types/InlineTypeFieldsEditor.tsx`**:
   - Accepts a `CustomType` (either `struct` or `enum`), `typesById`, and optional `onOpenFullEditor?: () => void`.
   - Renders a compact collapsible panel (`details`/toggle header) showing:
     - Type kind summary (`4 fields` or `5 options`).
     - If `!type.workflow_id` (Global type): a subtle amber pill/badge **`Global · shared`** (`title="Global type — edits here affect every workflow using it"`).
     - Status indicator on the right: `Saving…`, `Saved` (fades out after ~1.8s), or inline error icon/message if the save failed.
     - Optional quick button (`Full edit`) that calls `onOpenFullEditor()` to open the type in `DockedTypePane`.
   - **Body (when expanded)**:
     - **For `struct` types**: lists each field row with:
       - Field name (`font-mono`, with `*` if required) and compact type label (`kindLabel(f.field_type, typesById, foldersById)`). If the field references a nested `struct` or `enum_ref` (or `array` of one), clicking its type label opens that nested type in `DockedTypePane` via `onOpenNestedType`.
       - An inline `<input>` (or compact auto-sizing text input) for `field.description` with placeholder `"Add description for LLM…"`.
     - **For `enum` types**: lists each enum option row with:
       - Option value (`font-mono text-bright`).
       - An inline `<input>` for `option.description` with placeholder `"Guidance for AI classification…"`.
   - **Auto-save on blur**:
     - Local draft map of descriptions keyed by field index (or name/value), synced whenever `type.updated_at` changes from external edits (such as saving in `DockedTypePane`).
     - On `onBlur` (or pressing `Enter` in an input), if the trimmed description actually changed compared to `type`, immediately fire `useUpdateCustomType().mutate({ id: type.id, body })` preserving every other property of `type` (`name`, `description`, `kind`, `workflow_id`, `folder_id`, all `fields` / `enum_values` intact—only updating the edited description(s)!).
     - Pressing `Escape` inside an inline description input reverts that input to the last saved value and blurs it.
     - Never send a `PUT` request if nothing changed on blur.
     - If the mutation fails, keep the user's draft text, show an inline error message (and toast via `errorMessage(e)`), so they don't lose what they typed.
2. **Embed in `NodeInspector.tsx` (`OutputTypeField`)**:
   - Right beneath `TypePicker` in `OutputTypeField`, when a valid `selectedType` is bound (`typesById.get(value)`), render `<InlineTypeFieldsEditor />`.
   - Default expanded for LLM nodes (`llm === true`, i.e. `gemini` and other `LLM_NODE_KEYS`) when the type has `<= 8` fields (collapsed by default if `> 8` fields or non-LLM nodes so the inspector stays tidy).
   - Wire `onOpenFullEditor` and `onOpenNestedType` to `useStudio().onOpenTypeEditor`.
3. **Embed in `DecisionQuestionsEditor.tsx` (`ChoiceSettings`)**:
   - In `ChoiceSettings` when `source === "enum"` and `enumType` is resolved, replace the read-only `TypeContents` chip preview with `<InlineTypeFieldsEditor />` (default expanded when `enumType.enum_values.length <= 8`), so decision enum option guidance is directly editable right inside the question card!
   - Keep the existing `enumType.enum_values.length < 2` validation warning below it.

---

## Implementation Details

### 1. `web/src/features/types/InlineTypeFieldsEditor.tsx`
```ts
export interface InlineTypeFieldsEditorProps {
  type: CustomType;
  typesById: TypesById;
  /** Whether the list starts expanded (defaults to true for small types). */
  defaultOpen?: boolean;
  /** Open this type in the full DockedTypePane. */
  onOpenFullEditor?: () => void;
  /** Open a referenced nested struct/enum type in DockedTypePane. */
  onOpenNestedType?: (typeId: string) => void;
}
```
- **Constructing the `CustomTypeInput` payload on blur**:
  ```ts
  const body: CustomTypeInput = {
    name: type.name,
    description: type.description,
    kind: type.kind,
    workflow_id: type.workflow_id ?? null,
    folder_id: type.workflow_id ? null : (type.folder_id ?? null),
    fields:
      type.kind === "struct"
        ? type.fields.map((f, idx) => ({
            ...f,
            description: (drafts[idx] ?? f.description ?? "").trim(),
          }))
        : [],
    enum_values:
      type.kind === "enum"
        ? type.enum_values.map((o, idx) => ({
            value: o.value,
            description: (drafts[idx] ?? o.description ?? "").trim(),
          }))
        : [],
  };
  ```
  - **Concurrency / rapid tabbing**: If the user edits field 1 and immediately presses `Tab` to edit field 2, `onBlur` on field 1 sends the full `drafts` snapshot (which includes field 1's new text and field 2's untouched text). Use a `useRef` or pass the latest `drafts` array so rapid blur→edit transitions don't overwrite each other with stale state. When syncing from `type.updated_at`, only reset indices that aren't currently focused (`focusedIndexRef.current !== idx`) so a returning save response from field 1 never clobbers what the user is actively typing in field 2!
- **Extracting nested type ID from a `TypeFieldKind`**:
  ```ts
  function nestedTypeId(k: TypeFieldKind): string | null {
    if (k.kind === "struct" || k.kind === "enum_ref") return k.type_id || null;
    if (k.kind === "array") return nestedTypeId(k.items);
    return null;
  }
  ```
  When `nestedTypeId(f.field_type)` is non-null and exists in `typesById`, render the type label as a clickable button (`text-accent-blue hover:underline`) that calls `onOpenNestedType(id)`.
- **Global shared warning badge**:
  - When `!type.workflow_id`, show a small badge next to the summary:
    ```tsx
    <span
      className="rounded border border-accent-amber/40 bg-accent-amber/10 px-1.5 py-0.5 text-[10px] font-medium text-accent-amber"
      title="Global type — edits apply to every workflow using it"
    >
      Global · shared
    </span>
    ```
- **Visual density**:
  - Keep it clean and scannable inside the `400px` `NodeInspector`:
    - Rounded container (`rounded border border-subtle bg-canvas/50`).
    - Compact header button (`h-7 px-2 text-[11px]`) with chevron, `typeSize(type)`, optional `Global · shared` badge, save state (`Saving…` / `Saved`), and `Full edit` link/icon button.
    - Each row: top line with `field_name*` + type label, bottom line (or single compact row for enums if space permits, two compact lines for structs) with `h-7 text-[11px]` input for the description.

### 2. `web/src/features/workflows/components/NodeInspector.tsx`
- Update `OutputTypeField` to accept `typesById: TypesById` (already available in `NodeInspector`) instead of only `{ id: string; name: string }[]`.
- Resolve `const selectedType = value && !templated ? typesById.get(value) : undefined;`.
- Below `<TypePicker />` (and above or below the helper hint), render:
  ```tsx
  {selectedType && (
    <InlineTypeFieldsEditor
      key={selectedType.id}
      type={selectedType}
      typesById={typesById}
      defaultOpen={llm && selectedType.fields.length <= 8}
      onOpenFullEditor={onOpenTypeEditor ? () => onOpenTypeEditor({ mode: "edit", typeId: selectedType.id }) : undefined}
      onOpenNestedType={onOpenTypeEditor ? (typeId) => onOpenTypeEditor({ mode: "edit", typeId }) : undefined}
    />
  )}
  ```

### 3. `web/src/features/workflows/components/DecisionQuestionsEditor.tsx`
- In `ChoiceSettings`, read `const { onOpenTypeEditor } = useStudio();`.
- When `source === "enum"` and `enumType` is present, render:
  ```tsx
  <InlineTypeFieldsEditor
    key={enumType.id}
    type={enumType}
    typesById={typesById}
    defaultOpen={enumType.enum_values.length <= 8}
    onOpenFullEditor={onOpenTypeEditor ? () => onOpenTypeEditor({ mode: "edit", typeId: enumType.id }) : undefined}
  />
  ```
- Remove unused `TypeContents` / `typeSize` imports from `DecisionQuestionsEditor.tsx` if no longer referenced there (check `-D warnings` / ESLint).

---

## Verification

1. Run frontend checks:
   ```bash
   (cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
   ```
2. Manual / browser verification:
   - Select a `gemini` node with a workflow-local output struct → inline fields editor is visible right below `TypePicker`. Edit a field's description and blur (or press Enter) → `Saved` indicator appears, `PUT /api/v1/types/{id}` fires once, and refreshing or opening `DockedTypePane` shows the updated description.
   - Blur an untouched field → no network request is sent.
   - Press `Escape` while editing a description → reverts to the saved value without sending a request.
   - Rapidly edit field 1, `Tab` to field 2, and start typing immediately → field 1 saves cleanly without wiping field 2's in-progress text.
   - Bind a **Global** struct or enum → `Global · shared` badge appears; inline edit still saves cleanly.
   - Select a `gemini_decision` node with a `choice` question using an `Enum type` → enum options and their guidance descriptions are editable inline right inside the question card.
   - Click a nested struct/enum type link inside the inline editor → opens that nested type directly in `DockedTypePane`.
