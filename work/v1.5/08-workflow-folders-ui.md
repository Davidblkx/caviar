# Task 08: Workflow Folders UI (Breadcrumb Explorer, Drag-and-Drop & Studio Settings)

## Dependencies
- **Task 07** (`07-workflow-folders-backend.md`) — provides `/api/v1/workflow-folders`, `PATCH /api/v1/workflows/{id}/folder`, `folder_id` on workflow DTOs, and global workflow name uniqueness.

## Goal
Build the visual folder organization experience on `/workflows` and in Studio:
1. **File-explorer + breadcrumb navigation on `/workflows` (`WorkflowList.tsx`)**:
   - Subfolders of the current folder appear at the top of the table (with folder icon, item counts, rename, move, and delete actions).
   - Breadcrumb trail (`Workflows / Finance / Invoices`) stored in URL query param `?folder=<id>` so browser Back/Forward and links work naturally.
   - Global search bar that filters workflows (and folders) across **all** folders, displaying each matching workflow's folder path.
   - **"New folder"** and **"New workflow"** buttons create inside the current folder (auto-generating a unique default name like `"Untitled workflow"`, `"Untitled workflow (2)"`, etc. so global name uniqueness never fails on quick create or duplicate).
2. **Moving workflows & folders**:
   - Row action **"Move to folder"** opening a compact modal with a hierarchical folder selector (indented tree paths like `Root`, `Finance`, `Finance / Invoices`, excluding self & descendants when moving a folder).
   - HTML5 drag-and-drop: drag any workflow row or folder row onto a folder row (or breadcrumb segment!) to move it immediately.
3. **Studio integration (`WorkflowStudioPage.tsx` & `WorkflowSettingsModal.tsx`)**:
   - Preserve `folder_id` when saving in Studio (so saving never resets a workflow back to root!).
   - Add a **Folder** `<select>` inside `WorkflowSettingsModal.tsx`.

---

## Part 1: Queries & Types (`web/src/api/queries.ts` & `web/src/api/types.ts`)

1. In `web/src/api/types.ts`, export:
   - `export type WorkflowFolder = S["WorkflowFolderDto"];`
   - `export type WorkflowFolderInput = S["WorkflowFolderInput"];`
2. In `web/src/api/queries.ts`, add:
   ```ts
   export const useWorkflowFolders = () =>
     useQuery({
       queryKey: ["workflow-folders"],
       queryFn: () => call(api.GET("/api/v1/workflow-folders")),
     });
   ```

---

## Part 2: Folder Helpers & Modal Components (`web/src/features/workflows/folderUtils.ts` & `FolderModals.tsx`)

Create `web/src/features/workflows/folderUtils.ts` with pure, reusable helpers:
1. `folderBreadcrumbs(folderId: string | null, byId: Map<string, WorkflowFolder>): WorkflowFolder[]`
   - Walks `parent_id` up to root (cycle-safe with a `Set`), returns ordered `[rootChild, ..., current]`.
2. `folderPathLabel(folderId: string | null, byId: Map<string, WorkflowFolder>): string`
   - Returns `"Root"` if `null`, else `"Finance / Invoices"`.
3. `folderTreeOptions(folders: WorkflowFolder[], excludeSubtreeOf?: string): { id: string; label: string; depth: number }[]`
   - Depth-first sorted list of folders with indentation/path labels for `<select>` dropdowns; when `excludeSubtreeOf` is provided, skips that folder and all of its descendants (so you can't move a folder into itself/descendant).
4. `folderDescendantIds(folderId: string, folders: WorkflowFolder[]): Set<string>`
   - Returns `{ folderId, ...all descendant folder IDs }`.
5. `uniqueWorkflowName(base: string, existingNames: Iterable<string>): string`
   - Checks case-insensitive trimmed membership: returns `base` if unused, otherwise `"{base} (2)"`, `"{base} (3)"`, … until free. Used for **New workflow** (`"Untitled workflow"`) and **Duplicate** (`"Copy of <name>"`).

Create `web/src/features/workflows/components/FolderModals.tsx` containing two compact modals using shared `Modal`:
1. **`FolderFormModal`** (Create or Rename a folder):
   - Props: `{ mode: "create" | "rename"; initialName?: string; parentId: string | null; folders: WorkflowFolder[]; folderId?: string; onClose: () => void; onSubmit: (name: string, parentId: string | null) => Promise<void> }`.
   - Input for folder name (auto-focused, Enter submits) + optional parent folder picker (defaults to current folder on create, keeps current parent on rename).
2. **`MoveToFolderModal`** (Move a workflow or folder to another folder):
   - Props: `{ title: string; currentFolderId: string | null; excludeFolderId?: string; folders: WorkflowFolder[]; onClose: () => void; onMove: (targetFolderId: string | null) => Promise<void> }`.
   - Renders a `<select>` (or clean clickable list) with `Root (no folder)` + `folderTreeOptions(folders, excludeFolderId)`.

---

## Part 3: Breadcrumb Explorer & Drag-and-Drop (`web/src/features/workflows/WorkflowList.tsx`)

Update `web/src/features/workflows/WorkflowList.tsx`:

### 1. URL State & Data
- Read `currentFolderId` from `useSearchParams()` (`params.get("folder") || null`).
- Load both `useWorkflows()` and `useWorkflowFolders()`.
- If `currentFolderId` doesn't exist once folders load (e.g. deleted in another tab), treat as `null` (root).
- Add a search input state `query` (`Search workflows & folders…`).

### 2. Header & Toolbar
- In `PageHeader` `actions`:
  - `<Button icon={FolderPlus} onClick={() => setFolderModal({ mode: "create" })}>New folder</Button>`
  - `<Button variant="primary" icon={Plus} busy={busy === "new"} onClick={() => void create()}>New workflow</Button>`
- Above the table:
  - Left: **Breadcrumb bar** (`Workflows` root button + `ChevronRight` + each ancestor folder button).
    - Every breadcrumb segment (including `Workflows` root!) is also a **drag-and-drop drop target** so users can drag a workflow or folder back up to a parent folder or root!
  - Right: **Search input** (`w-64`, `Search workflows…`, clear button when non-empty).

### 3. Table Content (Browse Mode vs Search Mode)
- **Browse mode (`query.trim() === ""`)**:
  - Direct child folders (`f.parent_id === currentFolderId`), sorted by name, shown at the top of the table:
    - Clicking the folder row/name navigates into `?folder=${f.id}`.
    - Displays `Folder` icon (`text-accent-amber` or `text-accent-blue`), folder name, and muted counts (e.g., `"2 folders · 4 workflows"` counting direct children — or recursive workflow count in parentheses).
    - Actions on folder row: **Rename** (`Pencil`), **Move** (`FolderInput`), **Delete** (`Trash2`).
      - Delete confirmation explains clearly: `Delete folder “${f.name}”? Workflows and subfolders inside will be moved to ${parentLabel}.`
      - Calls `DELETE /api/v1/workflow-folders/{id}` and invalidates both `["workflow-folders"]` and `["workflows"]`.
  - Direct child workflows (`(w.folder_id ?? null) === currentFolderId`), rendered with all existing columns + a new **Move to folder** (`FolderInput`) action button!
  - Empty folder state: `This folder is empty.` (with quick actions to create a workflow or subfolder).
- **Search mode (`query.trim() !== ""`)**:
  - Searches **all** workflows (by `name` and `description`) across every folder and displays each workflow with a small muted folder badge/link (`folderPathLabel(w.folder_id ?? null, folderMap)`) under its name so you know where it lives and can jump straight to that folder!

### 4. Drag-and-Drop Moving
- Define two drag MIME types (or one JSON payload `application/x-caviar-workflow-item` with `{ kind: "workflow" | "folder"; id: string }`):
  - Every workflow row and folder row is `draggable`.
  - Valid drop targets:
    - Any **folder row** (unless dragging that same folder or one of its ancestors onto a descendant!).
    - Any **breadcrumb segment** (including Root, representing `folderId = null`).
  - Highlight the hovered drop target (`ring-1 ring-accent-blue bg-accent-blue/10`).
  - On drop:
    - If `kind === "workflow"` and target differs from current `folder_id`: call `PATCH /api/v1/workflows/{id}/folder` with `{ folder_id: targetFolderId }` and toast `"Moved “<name>” to <folderLabel>"`.
    - If `kind === "folder"` and target differs from current `parent_id` and is not in `folderDescendantIds(draggedId, folders)`: call `PUT /api/v1/workflow-folders/{id}` with `{ name: folder.name, parent_id: targetFolderId }` and toast `"Moved folder “<name>”"`.

### 5. Unique Default Names on Create & Duplicate
- In `create()`: compute `name = uniqueWorkflowName("Untitled workflow", existingNames)` and pass `folder_id: currentFolderId`.
- In `duplicate(w)`: compute `name = uniqueWorkflowName(\`Copy of ${wf.name}\`, existingNames)` and preserve `folder_id: wf.folder_id ?? null` (keep `inputOf(wf)` including `folder_id: wf.folder_id ?? null`!).

---

## Part 4: Studio Integration (`WorkflowStudioPage.tsx` & `WorkflowSettingsModal.tsx`)

1. **`web/src/features/workflows/components/WorkflowSettingsModal.tsx`**:
   - Add `folder_id?: string | null;` to `WorkflowMeta`.
   - Load `useWorkflowFolders()` inside `WorkflowSettingsModal`.
   - Add a **Folder** `<Field label="Folder" hint="Visual organization only; sub-workflows still link by workflow ID.">` with a `<select>` showing `Root (no folder)` + `folderTreeOptions(folders.data ?? [])`.
2. **`web/src/features/workflows/WorkflowStudioPage.tsx`**:
   - Initialize `meta.folder_id` from `workflow.folder_id ?? null`.
   - Include `folder_id: meta.folder_id ?? null` in `draft: WorkflowInput`.
   - Update the "Back to workflows" link in Studio header (if `meta.folder_id` is set, link to `/workflows?folder=${meta.folder_id}` so returning from Studio lands back in the same folder!).
   - When `PUT /api/v1/workflows/{id}` returns `409 duplicate_workflow_name`, the existing error toast displays the server's clear message (`"A workflow named … already exists"`).

---

## Verification Checks

1. Verify TypeScript types, ESLint, and production build pass cleanly.
2. Check all user flows:
   - Create root folder `"Finance"`, enter it (`?folder=<id>`), create nested folder `"Invoices"` and a new workflow → workflow lands in `"Invoices"` with a unique name.
   - Open workflow in Studio → Settings shows `Finance / Invoices` → save workflow → `folder_id` is preserved; clicking Back returns to `/workflows?folder=<invoicesId>`.
   - Drag workflow onto the `"Finance"` breadcrumb segment → moves immediately via `PATCH /api/v1/workflows/{id}/folder`.
   - Delete `"Invoices"` → workflows and subfolders inside move up to `"Finance"`.
   - Search from root or inside a subfolder finds workflows across all folders and displays their folder path.
   - Creating/duplicating multiple workflows in a row auto-suffixes names (`Untitled workflow`, `Untitled workflow (2)`, …) without hitting 409.

---

## Files to Touch
- `web/src/api/types.ts`
- `web/src/api/queries.ts`
- `web/src/features/workflows/folderUtils.ts` (new)
- `web/src/features/workflows/components/FolderModals.tsx` (new)
- `web/src/features/workflows/WorkflowList.tsx`
- `web/src/features/workflows/components/WorkflowSettingsModal.tsx`
- `web/src/features/workflows/WorkflowStudioPage.tsx`

## Verification
```bash
(cd web && bun install --frozen-lockfile && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
