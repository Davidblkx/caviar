# Task 04: Type Folders Explorer UI, Drag-and-Drop & Drawer Folder Pickers (#14)

## Dependencies
- **Task 03** (`03-type-folders-backend.md`) — provides `/api/v1/type-folders`, `PATCH /api/v1/types/{id}/folder`, `folder_id` on `CustomTypeDto` / `CustomTypeInput`, and per-folder case-insensitive type name uniqueness.

## Goal
Build the folder management & explorer UX for Complex Types—reusing shared folder utilities/modals with Workflows so there is zero duplicated tree logic:
1. **Generalize shared folder utilities & modals**:
   - Move generic folder tree helpers (`folderBreadcrumbs`, `folderPathLabel`, `folderDescendantIds`, `folderTreeOptions`, `ROOT_LABEL`) into `web/src/lib/folderUtils.ts` typed over `FolderLike = { id: string; name: string; parent_id?: string | null }`.
   - Move `FolderSelect`, `FolderFormModal`, and `MoveToFolderModal` into `web/src/components/FolderModals.tsx` typed over `FolderLike` (keeping workflow imports working cleanly).
2. **Type folder API hooks (`web/src/api/types.ts` & `web/src/features/types/typesApi.ts`)**:
   - Export `TypeFolder` and `TypeFolderInput`.
   - Add `useTypeFolders()` (`queryKey: ["types", "folders"]` so SSE `domain.changed` for `"types"` auto-refreshes both types and folders!), `useTypeFoldersById()`, folder CRUD mutations, and `useMoveCustomTypeFolder()`.
3. **File-explorer + breadcrumb UI on `/types` (`web/src/pages/TypesPage.tsx`)**:
   - URL-backed `?folder=<id>` navigation with clickable breadcrumb segments (each acting as a drag-and-drop drop target).
   - Global search bar filtering types across all folders (matching name, qualified folder path, description, fields, and enum options) and showing a clickable folder badge on each matching row.
   - Subfolder rows at top of the table (folder icon, direct subfolder/type counts, Rename, Move, Delete actions with clear reparent/auto-suffix notice).
   - Type rows with Move-to-folder (`FolderInput`) action and HTML5 drag-and-drop onto folder rows and breadcrumbs.
   - **"New folder"**, **"Import from JSON"**, and **"New type"** buttons default to the currently open folder.
4. **Folder support in `TypeFormDrawer.tsx`, `JsonImportDrawer.tsx`, and `jsonInfer.ts`**:
   - Add `<FolderSelect>` to `TypeFormDrawer` (preserving `folder_id` on edit and defaulting to `defaultFolderId` on create).
   - Add target `<FolderSelect>` to `JsonImportDrawer` and scope name inference & collision checks in `jsonInfer.ts` to the chosen target folder (case-insensitively), passing `folder_id` in the batch payload.

---

## Part 1: Shared Folder Utilities & Modals

### 1. Create `web/src/lib/folderUtils.ts`
Move the generic helpers from `web/src/features/workflows/folderUtils.ts` into `web/src/lib/folderUtils.ts` typed over `FolderLike`:
```ts
export interface FolderLike {
  id: string;
  name: string;
  parent_id?: string | null;
}

export type FolderMap<T extends FolderLike = FolderLike> = Map<string, T>;

export const ROOT_LABEL = "Root";

export function folderBreadcrumbs<T extends FolderLike>(folderId: string | null | undefined, byId: FolderMap<T>): T[] { ... }

export function folderPathLabel(
  folderId: string | null | undefined,
  byId: FolderMap,
  separator = " / ",
): string {
  return folderBreadcrumbs(folderId, byId).map((f) => f.name).join(separator) || ROOT_LABEL;
}

export function folderDescendantIds(folderId: string, folders: readonly FolderLike[]): Set<string> { ... }

export function folderTreeOptions(
  folders: readonly FolderLike[],
  excludeSubtreeOf?: string,
): { id: string; label: string }[] { ... }
```
In `web/src/features/workflows/folderUtils.ts`, keep `uniqueWorkflowName` and re-export the shared symbols from `../../lib/folderUtils.ts` (so existing workflow imports continue working with zero churn).

### 2. Move `FolderModals.tsx` to `web/src/components/FolderModals.tsx`
Generalize `FolderSelect`, `FolderFormModal`, and `MoveToFolderModal` to accept `FolderLike` instead of `WorkflowFolder`:
- `FolderSelect`: accepts `folders: readonly FolderLike[]`, `value: string | null`, `excludeSubtreeOf?: string`, `onChange: (folderId: string | null) => void`.
- `FolderFormModal`: accepts `folder: FolderLike | null`, `parentId: string | null`, `folders: readonly FolderLike[]`, optional `placeholder?: string` (defaults to `"Finance"`), `onClose`, `onSubmit: (name: string, parentId: string | null) => Promise<boolean>`.
- `MoveToFolderModal`: accepts `title: string`, `currentFolderId: string | null`, `excludeFolderId?: string`, `folders: readonly FolderLike[]`, `onClose`, `onMove: (targetFolderId: string | null) => Promise<boolean>`.

Re-export from `web/src/features/workflows/components/FolderModals.tsx` (or update the imports in `WorkflowList.tsx` and `WorkflowSettingsModal.tsx` and remove the old duplicate file). Updating the imports directly and deleting the duplicate is cleaner—just verify no dangling imports remain.

---

## Part 2: Types & API Hooks (`web/src/api/types.ts` & `web/src/features/types/typesApi.ts`)

1. In `web/src/api/types.ts`, export:
   ```ts
   export type TypeFolder = S["TypeFolderDto"];
   export type TypeFolderInput = S["TypeFolderInput"];
   ```
2. In `web/src/features/types/typesApi.ts`, add:
   - `useTypeFolders()`:
     ```ts
     export function useTypeFolders() {
       return useQuery({
         queryKey: ["types", "folders"],
         queryFn: () => call(api.GET("/api/v1/type-folders")),
       });
     }
     ```
     (Because `useInvalidateTypes` invalidates `queryKey: ["types"]` and SSE `DomainChanged { domain: "types" }` invalidates `queryKey: ["types"]`, `["types", "folders"]` is automatically invalidated whenever any type or type folder changes!)
   - `useTypeFoldersById(): Map<string, TypeFolder>`:
     Memoized `Map` from `useTypeFolders().data ?? []`.
   - `useCreateTypeFolder()`: `POST /api/v1/type-folders`, `onSettled: useInvalidateTypes()`.
   - `useUpdateTypeFolder()`: `PUT /api/v1/type-folders/{id}`, `onSettled: useInvalidateTypes()`.
   - `useDeleteTypeFolder()`: `DELETE /api/v1/type-folders/{id}`, `onSettled: useInvalidateTypes()`.
   - `useMoveCustomTypeFolder()`:
     ```ts
     export function useMoveCustomTypeFolder() {
       const onSettled = useInvalidateTypes();
       return useMutation({
         mutationFn: ({ id, folder_id }: { id: string; folder_id: string | null }) =>
           call(api.PATCH("/api/v1/types/{id}/folder", { params: { path: { id } }, body: { folder_id } })),
         onSettled,
       });
     }
     ```

---

## Part 3: Breadcrumb Explorer & Drag-and-Drop on `/types` (`web/src/pages/TypesPage.tsx`)

Update `web/src/pages/TypesPage.tsx` following the exact visual & interaction pattern of `web/src/features/workflows/WorkflowList.tsx`:

### 1. URL State, Queries & Search
- Read `requestedFolder = params.get("folder") || null` via `useSearchParams()`.
- Load `useCustomTypes()`, `useTypesById()`, `useTypeFolders()`, `useTypeFoldersById()`.
- Resolve `currentFolderId`: once `folders.data` has loaded, if `requestedFolder` does not exist in `foldersById`, treat as `null` (root).
- Helper `openFolder(id: string | null)`: updates search params (`{ folder: id }` or `{}`).
- Local `query` state for global search (`Search types & folders…`).

### 2. Header & Toolbar
- `PageHeader` `actions`:
  - `<Button icon={FolderPlus} onClick={() => setFolderModal({ folder: null, parentId: currentFolderId })}>New folder</Button>`
  - `<Button icon={Braces} onClick={() => setImporting(true)}>Import from JSON</Button>`
  - `<Button variant="primary" icon={Plus} onClick={() => open("new")}>New type</Button>`
- Toolbar above table:
  - Left: **Breadcrumb bar** (`Types` root button + `ChevronRight` + each ancestor in `folderBreadcrumbs(currentFolderId, foldersById)`).
    - Every breadcrumb segment (including `Types` root) is a **drag-and-drop drop target** (`onDragOver`, `onDragLeave`, `onDrop`) highlighted with `ring-1 ring-accent-blue bg-accent-blue/10` when a valid item is dragged over it!
  - Right: **Search input** (`w-64`, `Search types & folders…`, with a clear `×` button when non-empty).

### 3. Table Content (Browse Mode vs Search Mode)
- **Browse mode (`query.trim() === ""`)**:
  - **Direct child folders** (`(f.parent_id ?? null) === currentFolderId`), sorted by `f.name.localeCompare(...)`, rendered at the top of the table:
    - `draggable` row + drop target (rejecting dropping a folder onto itself or one of its descendants).
    - Clicking the folder name navigates into `?folder=${f.id}`.
    - Displays `Folder` icon (`text-accent-amber`), folder name, and muted direct counts (e.g. `"2 folders · 4 types"`, omitting zero halves or showing `"Empty"` when `0` and `0`).
    - Row actions: **Rename** (`Pencil`), **Move** (`FolderInput`), **Delete** (`Trash2`).
      - Delete confirmation explains: `Delete folder "${f.name}"? Types and subfolders inside will be moved to ${parentLabel} (any colliding type names will be suffixed, e.g. _2).`
  - **Direct child types** (`(t.folder_id ?? null) === currentFolderId`), sorted by `t.name.localeCompare(...)`:
    - `draggable` row.
    - Keeps existing columns (Name + `TypeKindBadge` + `typeSize` + description, Contents with `TypeContents`), plus adds a **Move to folder** (`FolderInput`) action button next to Edit and Delete!
  - **Empty states**:
    - If total types === 0 and total folders === 0 at root: keep existing empty state (`No types yet. Create one to get typed forms and variable hints.`).
    - If current folder has no subfolders and no types: `This folder is empty.` (with subtle hint or button to create a type/folder).
- **Search mode (`query.trim() !== ""`)**:
  - Filters **all** types across every folder by `t.name`, folder path (`folderPathLabel(t.folder_id, foldersById, "/")`), `t.description`, field names, and enum values.
  - Displays each matching type with a small clickable folder badge under/next to its name showing its folder path (`folderPathLabel(t.folder_id, foldersById, "/")` when `t.folder_id` is set, or `"Root"`), clicking it clears search and jumps to `?folder=<id>`.

### 4. Drag-and-Drop Moving
- Use MIME type `"application/x-caviar-type-item"` with JSON `{ kind: "type" | "folder"; id: string }`.
- Also track active drag state in React state (`dragging: DragItem | null`) so `canDrop(targetFolderId)` can validate drops during `dragOver` (since browsers hide `dataTransfer.getData` during `dragOver`!).
- Valid drop check:
  - For `kind === "type"`: `targetFolderId !== (type.folder_id ?? null)`.
  - For `kind === "folder"`: `targetFolderId !== (folder.parent_id ?? null)` and `!folderDescendantIds(folder.id, folders).has(targetFolderId ?? "")`.
- On drop:
  - `kind === "type"`: call `moveType.mutateAsync({ id, folder_id: targetFolderId })`, toast success `"Moved ${t.name} to ${targetLabel}"`, or toast `errorMessage(e)` on conflict (e.g. duplicate name in target folder).
  - `kind === "folder"`: call `updateFolder.mutateAsync({ id, body: { name: f.name, parent_id: targetFolderId } })`, toast success or error.

### 5. Modals & Drawers Wired on `TypesPage`
- `FolderFormModal` (Create / Rename folder, `placeholder="email"`).
- `MoveToFolderModal` (Move type or Move folder).
- `TypeFormDrawer`: pass `defaultFolderId={currentFolderId}` when creating `"new"`.
- `JsonImportDrawer`: pass `defaultFolderId={currentFolderId}`.

---

## Part 4: Folder Support in `TypeFormDrawer`, `JsonImportDrawer` & `jsonInfer.ts`

### 1. `web/src/features/types/TypeFormDrawer.tsx`
- Add optional prop `defaultFolderId?: string | null` (defaults to `null`).
- Load `const folders = useTypeFolders();`.
- Add state: `const [folderId, setFolderId] = useState<string | null>(type?.folder_id ?? defaultFolderId ?? null);`.
- Render a `<Field label="Folder">` with `<FolderSelect folders={folders.data ?? []} value={folderId} onChange={setFolderId} />` (placed cleanly right after Name/Description).
- Include `folder_id: folderId` in `body: CustomTypeInput` (and in `draft: CustomType` for JSON Schema preview) so saving an existing type **never resets its folder to root**.

### 2. `web/src/features/types/jsonInfer.ts`
Update these functions to accept `targetFolderId: string | null = null` and scope uniqueness **case-insensitively within `targetFolderId`**:
- Helper:
  ```ts
  function sameFolder(a: string | null | undefined, b: string | null | undefined): boolean {
    return (a ?? null) === (b ?? null);
  }
  function nameKey(name: string): string {
    return name.trim().toLowerCase();
  }
  ```
- `inferTypesFromJson(raw, rootName, existingTypes, targetFolderId: string | null = null)`:
  - Initialize `taken` from existing types in `targetFolderId` only, lowercased (`new Set([...existingTypes.values()].filter((t) => sameFolder(t.folder_id, targetFolderId)).map((t) => nameKey(t.name)))`), and check `taken.has(nameKey(candidate))` when picking unique draft names!
- `validateDrafts(drafts, existingTypes, targetFolderId: string | null = null)`:
  - Scope `existingNames` to existing types in `targetFolderId` (lowercased via `nameKey`).
  - Check both intra-batch duplicates and `existingNames` using `nameKey(name)` so `"Result"` and `"result"` in the same folder are flagged immediately before submit, while `"result"` in `email` does **not** conflict with `"result"` in `finance`.
- `buildBatchPayload(drafts, targetFolderId: string | null = null)`:
  - Include `folder_id: targetFolderId` on each item in the returned `BatchCreateTypesRequest`.

### 3. `web/src/features/types/JsonImportDrawer.tsx`
- Add optional prop `defaultFolderId?: string | null` to `JsonImportDrawerProps`.
- Load `const folders = useTypeFolders();`.
- Add state `const [targetFolderId, setTargetFolderId] = useState<string | null>(defaultFolderId ?? null);`.
- Render `<Field label="Folder">` with `<FolderSelect folders={folders.data ?? []} value={targetFolderId} onChange={setTargetFolderId} />` in the review step (and optionally input step so users can choose the destination before clicking Analyze).
- Pass `targetFolderId` to `inferTypesFromJson(...)`, `validateDrafts(drafts, typesById, targetFolderId)`, and `buildBatchPayload(drafts, targetFolderId)`.
- Update the inline `nameExists` warning check (around line 235) to check case-insensitively within `targetFolderId` only:
  ```ts
  const nameExists = [...typesById.values()].some(
    (t) => (t.folder_id ?? null) === targetFolderId && t.name.trim().toLowerCase() === name.trim().toLowerCase(),
  );
  ```

---

## Verification Checks

1. Verify TypeScript types, ESLint, and production build pass cleanly.
2. Check all user flows:
   - Workflows page (`/workflows`) and Studio `WorkflowSettingsModal` still work identically using the shared `folderUtils.ts` and `FolderModals.tsx`.
   - On `/types`: create folders `email` and `finance`, enter `email` (`?folder=<id>`), create type `result`; navigate to `finance`, create type `result` → both succeed!
   - Try creating `Result` inside `email` → rejected with conflict error.
   - Drag `finance/result` onto the `Types` root breadcrumb → moves to root via `PATCH /api/v1/types/{id}/folder`.
   - Drag `email/result` onto root when root already has `result` → shows conflict toast without moving.
   - Delete folder `email` while root has `result` → `email/result` moves to root renamed `result_2`.
   - Open an existing type in `TypeFormDrawer`, edit a field, save → `folder_id` is preserved.
   - Use **Import from JSON** inside folder `email` → imported types land in `email` and only warn on name collisions within `email`.
   - Search on `/types` finds types across all folders and displays clickable folder badges.

---

## Files to Touch
- `web/src/lib/folderUtils.ts` (new)
- `web/src/components/FolderModals.tsx` (new)
- `web/src/features/workflows/folderUtils.ts`
- `web/src/features/workflows/components/FolderModals.tsx` (delete or re-export; update workflow imports)
- `web/src/features/workflows/WorkflowList.tsx` (import update if moved)
- `web/src/features/workflows/components/WorkflowSettingsModal.tsx` (import update if moved)
- `web/src/api/types.ts`
- `web/src/features/types/typesApi.ts`
- `web/src/pages/TypesPage.tsx`
- `web/src/features/types/TypeFormDrawer.tsx`
- `web/src/features/types/jsonInfer.ts`
- `web/src/features/types/JsonImportDrawer.tsx`

## Verification
```bash
(cd web && bun install --frozen-lockfile && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
