# Task 05: Qualified Type Paths (`folder/name`) Across Pickers, Studio & Chips (#14)

## Dependencies
- **Task 04** (`04-type-folders-explorer-ui.md`) — provides `useTypeFoldersById()` and `web/src/lib/folderUtils.ts`.

## Goal
Because types in different folders can share the same name (e.g. `email/result` and `finance/result`), every place in the UI that lists, selects, searches, or displays a type outside the `/types` folder table must disambiguate types with their folder path (`email/result` for nested types, `result` for root types):
1. Add pure qualified-name & sorting helpers in `web/src/features/types/typeModel.ts` (`typeFolderPath`, `typeQualifiedName`, `sortTypesByPath`) and wire optional `foldersById` into `kindLabel`.
2. Update every type selector, drawer, summary chip, and reference display across Types & Workflow Studio:
   - `TypePicker.tsx`
   - `TypeSummary.tsx`
   - `TypeFormDrawer.tsx` (`KindOptions` struct/enum_ref selectors & edit drawer title)
   - `JsonImportDrawer.tsx` (existing struct/enum_ref selectors & `Reuse existing:` options)
   - `StudioTypesDrawer.tsx` (search by path, sort by path, display folder prefix + name)
   - `AwaitInputFieldsEditor.tsx` ("Bind type" selector & confirmation message)
   - `NodeInspector.tsx` (`SubWorkflowPicker` expected input type display)
   - `RunInputEditor.tsx`, `TransformFieldsEditor.tsx`, `TypedObjectForm.tsx`

---

## Part 1: Qualified Path Helpers (`web/src/features/types/typeModel.ts`)

Add three pure helpers to `web/src/features/types/typeModel.ts` (importing `folderBreadcrumbs`, `type FolderMap` from `../../lib/folderUtils.ts`):

```ts
/** `"email"` or `"email/invoices"`, or `""` at root / while folders are loading. */
export function typeFolderPath(
  folderId: string | null | undefined,
  folders?: FolderMap,
): string {
  if (!folderId || !folders) return "";
  return folderBreadcrumbs(folderId, folders)
    .map((f) => f.name)
    .join("/");
}

/** `"email/result"` when inside folder `email`, or `"result"` at root. */
export function typeQualifiedName(
  type: Pick<CustomType, "name" | "folder_id">,
  folders?: FolderMap,
): string {
  const prefix = typeFolderPath(type.folder_id, folders);
  return prefix ? `${prefix}/${type.name}` : type.name;
}

/** Sorts types alphabetically by their qualified path (`result`, `email/result`, `finance/result`). */
export function sortTypesByPath(types: readonly CustomType[], folders?: FolderMap): CustomType[] {
  return [...types].sort((a, b) =>
    typeQualifiedName(a, folders).localeCompare(typeQualifiedName(b, folders)),
  );
}
```

Update `kindLabel` (line 48) to accept an optional `folders?: FolderMap`:
```ts
export function kindLabel(kind: TypeFieldKind, types: TypesById, folders?: FolderMap): string {
  switch (kind.kind) {
    case "array":
      return `${kindLabel(kind.items, types, folders)}[]`;
    case "struct":
    case "enum_ref": {
      const target = types.get(kind.type_id);
      return target ? typeQualifiedName(target, folders) : "missing type";
    }
    default:
      return kind.kind;
  }
}
```
Keeping `folders` optional ensures existing callers continue compiling while every UI caller passes `foldersById` so nested `struct` and `enum_ref` chips render `email/result[]` instead of ambiguous `result[]`.

---

## Part 2: Update Type Pickers, Summaries & Drawers (`web/src/features/types/`)

### 1. `web/src/features/types/TypePicker.tsx`
- Load `const foldersById = useTypeFoldersById();`.
- Sort options with `sortTypesByPath`:
  ```ts
  const sorted = useMemo(
    () =>
      sortTypesByPath(
        (types.data ?? []).filter((t) => t.kind === filterKind || t.id === value),
        foldersById,
      ),
    [types.data, filterKind, value, foldersById],
  );
  ```
- Render `<option key={t.id} value={t.id}>{typeQualifiedName(t, foldersById)}</option>`.
- Update edit button label: `selected ? \`Edit ${typeQualifiedName(selected, foldersById)}\` : "Edit type"`.
- Toast message on create/save can also use `typeQualifiedName(t, foldersById)`.

### 2. `web/src/features/types/TypeSummary.tsx`
- Update `TypeContents` props to accept optional `foldersById?: FolderMap` and fall back to `useTypeFoldersById()` (or simply call `const loadedFolders = useTypeFoldersById(); const folders = foldersById ?? loadedFolders;` — since React Query caches `["types", "folders"]` once, calling `useTypeFoldersById()` is free and avoids threading props through every call site!).
- Pass `folders` to `kindLabel(f.field_type, typesById, folders)`.

### 3. `web/src/features/types/TypeFormDrawer.tsx`
- Load `const foldersById = useTypeFoldersById();` (or construct from `folders.data` already loaded in Task 04).
- Sort `choices` (`struct` and `enum_ref`) using `sortTypesByPath([...typesById.values()], foldersById)`.
- Pass `foldersById` to `KindOptions` so both the `struct` and `enum_ref` `<select>` dropdowns render `{typeQualifiedName(t, foldersById)}`.
- Update the drawer title for editing:
  `title={type ? \`Edit type · ${typeQualifiedName(type, foldersById)}\` : "New type"}`.

### 4. `web/src/features/types/JsonImportDrawer.tsx`
- Load `const foldersById = useTypeFoldersById();`.
- Sort `existing` structs (and any enum choices in field kind editors) using `sortTypesByPath(..., foldersById)`.
- Render `{typeQualifiedName(t, foldersById)}` in:
  - The `"Reuse existing: ..."` dropdown (`Reuse existing: ${typeQualifiedName(t, foldersById)}`).
  - Existing `struct` / `enum_ref` field kind `<select>` options.

### 5. `web/src/features/types/RunInputEditor.tsx` & `web/src/features/types/TypedObjectForm.tsx`
- In `RunInputEditor.tsx` (line 72): load `useTypeFoldersById()` and show `typeQualifiedName(type, foldersById)` in `Input type <code>...</code>`.
- In `TypedObjectForm.tsx` (line 77): load `useTypeFoldersById()` and pass `foldersById` to `kindLabel(...)`.

---

## Part 3: Update Workflow Studio Type Displays (`web/src/features/workflows/components/`)

### 1. `web/src/features/workflows/components/StudioTypesDrawer.tsx`
- Load `const foldersById = useTypeFoldersById();`.
- Update search & sorting (`useMemo`):
  - Include `typeQualifiedName(t, foldersById)` in the searchable strings so typing `email/` or `email/result` filters directly to that folder's types!
  - Sort with `sortTypesByPath(..., foldersById)`.
- Render each type's name with a muted folder prefix when inside a folder:
  ```tsx
  const folderPrefix = typeFolderPath(t.folder_id, foldersById);
  // inside the clickable name button:
  {folderPrefix && <span className="text-muted">{folderPrefix}/</span>}
  {t.name}
  ```
- Pass `foldersById` to `TypeContents` and update `aria-label` on the Edit button to `Edit ${typeQualifiedName(t, foldersById)}`.

### 2. `web/src/features/workflows/components/AwaitInputFieldsEditor.tsx`
- Load `const foldersById = useTypeFoldersById();`.
- Sort struct options with `sortTypesByPath(types.filter((t) => t.kind === "struct"), foldersById)`.
- Render `{typeQualifiedName(t, foldersById)}` in the "Bind type" `<option>` and in the `window.confirm(...)` message.

### 3. `web/src/features/workflows/components/NodeInspector.tsx` (`SubWorkflowPicker`)
- Load `const foldersById = useTypeFoldersById();` inside `SubWorkflowPicker`.
- Replace bare `typeNames.get(id)?.name` with:
  ```ts
  const typeLabel = (id: string | null | undefined) => {
    const t = id ? typeNames.get(id) : undefined;
    return t ? typeQualifiedName(t, foldersById) : undefined;
  };
  ```
  so both the workflow option `w.name (email/result)` and `Expects input type: email/result` clearly show the folder path.

### 4. `web/src/features/workflows/components/TransformFieldsEditor.tsx`
- Load `const foldersById = useTypeFoldersById();`.
- Pass `foldersById` to `kindLabel(...)` (line 83) and show `typeQualifiedName(type, foldersById)` in the missing-required-fields notice (line 139).

---

## Verification Checks

1. Verify TypeScript types, ESLint, and production build pass cleanly.
2. Create two types with the same name in different folders (`email/result` and `finance/result`) plus a root type `result`, and verify every UI location distinguishes them cleanly:
   - Studio `WorkflowSettingsModal` → Input type `TypePicker` shows `result`, `email/result`, `finance/result`.
   - Studio `NodeInspector` → Output type `TypePicker`, `gemini.output_type_id`, `gemini_decision` enum `TypePicker`, `SubWorkflowPicker` expected input type.
   - Studio `StudioTypesDrawer` → displays `email/` prefix in muted text before `result`, searching `"email/"` filters to `email` folder types.
   - Studio `AwaitInputFieldsEditor` → "Bind type" shows `email/result` and `finance/result`.
   - `TypeFormDrawer` → nested `struct` / `enum_ref` field dropdowns show `email/result` and `finance/result`; `TypeContents` chips show `payload: email/result`.
   - `JsonImportDrawer` → "Reuse existing" and nested field dropdowns show qualified paths.

---

## Files to Touch
- `web/src/features/types/typeModel.ts`
- `web/src/features/types/TypePicker.tsx`
- `web/src/features/types/TypeSummary.tsx`
- `web/src/features/types/TypeFormDrawer.tsx`
- `web/src/features/types/JsonImportDrawer.tsx`
- `web/src/features/types/RunInputEditor.tsx`
- `web/src/features/types/TypedObjectForm.tsx`
- `web/src/features/workflows/components/StudioTypesDrawer.tsx`
- `web/src/features/workflows/components/AwaitInputFieldsEditor.tsx`
- `web/src/features/workflows/components/NodeInspector.tsx`
- `web/src/features/workflows/components/TransformFieldsEditor.tsx`

## Verification
```bash
(cd web && bun install --frozen-lockfile && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
