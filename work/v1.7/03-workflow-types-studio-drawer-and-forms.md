# Task 03: Workflow-Scoped Types — Scoped API Hooks, Studio Drawer, Forms & JSON Import (#15)

## Dependencies
- **Task 02** (`02-workflow-types-api-and-duplicate.md`) — provides `GET /api/v1/types?workflow_id=`, `POST /api/v1/types/{id}/promote`, `POST /api/v1/workflows/{id}/duplicate`, and `workflow_id` on `CustomTypeDto` / `CustomTypeInput`.

## Goal
Update the frontend type hooks, workflow duplication, `StudioTypesDrawer`, `TypeFormDrawer`, and `JsonImportDrawer` (including Studio Debug and Job Detail JSON import buttons) to support workflow-local types:
1. **Scoped type query hooks (`web/src/features/types/typesApi.ts`)**:
   - `useCustomTypes(workflowId?: string)` fetches global types when `workflowId` is omitted (`queryKey: ["types", "global"]`) and global + workflow-local types when `workflowId` is given (`queryKey: ["types", "workflow", workflowId]`).
   - `useTypesById(workflowId?: string)` wraps `useCustomTypes(workflowId)`.
   - Add `usePromoteCustomType()` (`POST /api/v1/types/{id}/promote`, invalidating `["types"]`).
2. **Use backend atomic duplicate (`web/src/features/workflows/WorkflowList.tsx`)**:
   - Update `duplicate(w)` to call `POST /api/v1/workflows/{id}/duplicate` so local types are cloned and remapped atomically.
3. **Scope support in `TypeFormDrawer.tsx`**:
   - Accept optional `workflowId?: string` and `defaultScope?: "local" | "global"` (defaults to `"local"` when `workflowId` is given).
   - On create when `workflowId` is provided: show a Scope toggle (`This workflow` vs `Global`). When `"local"`, hide `FolderSelect` and send `workflow_id: workflowId, folder_id: null`. When `"global"`, show `FolderSelect` and send `workflow_id: null, folder_id`.
   - On edit: preserve `type.workflow_id ?? null` (never drop `workflow_id` on save!) and show a read-only scope badge (`This workflow` vs `Global`), hiding `FolderSelect` for local types.
   - Filter nested `struct`/`enum_ref` `choices`: when scope is `"global"`, exclude workflow-local types (matching backend rule!).
4. **Scope support in `jsonInfer.ts`, `JsonImportDrawer.tsx`, `DebugPanel.tsx`, and `JobDetailPage.tsx`**:
   - Accept `workflowId?: string` and `defaultScope?: "local" | "global"` (defaulting to `"local"` when `workflowId` is given).
   - Scope name collision checks (`takenTypeNames`, `inferTypesFromJson`, `validateDrafts`) and `buildBatchPayload` by `(workflow_id, folder_id)`.
   - Filter `existing` reuse choices (global import can only reuse global structs; local import can reuse same-workflow local + global structs).
   - Pass `workflowId` from `DebugPanel.tsx` and from `JobDetailPage.tsx` (when the job's workflow still exists in `useWorkflows()`!).
5. **Redesigned `StudioTypesDrawer.tsx`**:
   - Accept `workflowId: string` (passed from `WorkflowStudioPage.tsx`).
   - Show **"This workflow"** section at the top (all local types of `workflowId`) with **Edit**, **Promote to global** (opens compact modal with `FolderSelect`, listing any nested local types that will also be promoted), and **Delete** (with confirmation) buttons!
   - Show a secondary **"Global types"** section below (keeping "Used in this workflow" pinned/badged at top of Global, or a compact "Used global types" / "Other global types" split) with Edit action.
   - `New` and `From JSON` buttons pass `workflowId` (defaulting to `"local"` scope with toggle to `"global"`).

---

## Part 1: Types API Hooks & Workflow Duplicate

### 1. `web/src/features/types/typesApi.ts`
Update `useCustomTypes` and `useTypesById`:
```ts
export function useCustomTypes(workflowId?: string) {
  return useQuery({
    queryKey: workflowId ? ["types", "workflow", workflowId] : ["types", "global"],
    queryFn: () =>
      call(
        api.GET("/api/v1/types", workflowId ? { params: { query: { workflow_id: workflowId } } } : undefined),
      ),
  });
}

export function useTypesById(workflowId?: string): Map<string, CustomType> {
  const types = useCustomTypes(workflowId);
  return useMemo(() => new Map((types.data ?? []).map((t) => [t.id, t])), [types.data]);
}
```
*(Because `useInvalidateTypes` and SSE `domain.changed { domain: "types" }` both invalidate prefix `["types"]`, all `["types", "global"]`, `["types", "workflow", *]`, and `["types", "folders"]` queries refresh automatically!)*

Add `usePromoteCustomType()`:
```ts
export function usePromoteCustomType() {
  const onSettled = useInvalidateTypes();
  return useMutation({
    mutationFn: ({ id, folder_id }: { id: string; folder_id: string | null }) =>
      call(api.POST("/api/v1/types/{id}/promote", { params: { path: { id } }, body: { folder_id } })),
    onSettled,
  });
}
```

### 2. `web/src/features/workflows/WorkflowList.tsx`
Replace client-side fetch-and-POST duplication in `duplicate(w)` with:
```ts
  const duplicate = (w: WorkflowSummary) =>
    act(`dup:${w.id}`, async () => {
      const copy = await call(
        api.POST("/api/v1/workflows/{id}/duplicate", {
          params: { path: { id: w.id } },
          body: {},
        }),
      );
      toast({ kind: "success", message: `Created ${copy.name}`, link: { to: `/workflows/${copy.id}`, label: "Open" } });
    });
```
*(Also invalidate `["types"]` or let SSE refresh if local types were cloned; adding `queryClient.invalidateQueries({ queryKey: ["types"] })` inside `duplicate` ensures immediate consistency even if SSE is reconnecting.)*

---

## Part 2: `TypeFormDrawer.tsx` Scope Support

Update `web/src/features/types/TypeFormDrawer.tsx`:
- Add optional props:
  ```ts
  /** Owning workflow when opened from Workflow Studio. */
  workflowId?: string;
  /** Initial scope for a new type when `workflowId` is provided (defaults to `"local"`). */
  defaultScope?: "local" | "global";
  ```
- Determine effective scope:
  - Editing existing type (`type !== null`): fixed to `type.workflow_id ? "local" : "global"` (cannot toggle scope on edit—use Promote in `StudioTypesDrawer`).
  - Creating new type (`type === null`): `const [scope, setScope] = useState<"local" | "global">(workflowId ? (defaultScope ?? "local") : "global");`.
- Render scope toggle on create when `workflowId` is present (placed cleanly next to the Struct/Enum kind switcher or right above Name):
  - Segmented toggle: **`This workflow`** (only visible inside this workflow, deleted with it) vs **`Global`** (shared across all workflows, can live in a folder).
  - When editing a local type, render a small pill/badge `This workflow` next to `<TypeKindBadge />`.
- Show `<Field label="Folder"><FolderSelect ... /></Field>` **only when `effectiveScope === "global"`**.
- Filter `choices` (`struct` and `enum_ref`):
  - If `effectiveScope === "global"`: filter to `!t.workflow_id` (global types only—prevents invalid global → local reference!).
  - If `effectiveScope === "local"`: include local types of `workflowId` and global types (sorting local first or labeling clearly via `<optgroup>`).
- Construct `body: CustomTypeInput`:
  ```ts
  const body: CustomTypeInput = {
    name: name.trim(),
    description: description.trim(),
    kind,
    workflow_id: effectiveScope === "local" ? (type?.workflow_id ?? workflowId ?? null) : null,
    folder_id: effectiveScope === "global" ? folderId : null,
    ...contents,
  };
  ```
  (Include `workflow_id` on `draft: CustomType` for JSON Schema preview too.)

---

## Part 3: `jsonInfer.ts`, `JsonImportDrawer.tsx`, `DebugPanel.tsx`, & `JobDetailPage.tsx`

### 1. `web/src/features/types/jsonInfer.ts`
Update target-scope filtering in:
- `takenTypeNames(existingTypes: TypesById, targetFolderId: string | null = null, targetWorkflowId: string | null = null)`:
  - Matches `(t.workflow_id ?? null) === targetWorkflowId && (targetWorkflowId !== null || (t.folder_id ?? null) === targetFolderId)`.
- `inferTypesFromJson(rawJson, rootName, existingTypes, targetFolderId = null, targetWorkflowId = null)`:
  - Passes `targetWorkflowId` into `takenTypeNames`.
- `validateDrafts(drafts, existingTypes, targetFolderId = null, targetWorkflowId = null)`:
  - Passes `targetWorkflowId` into `takenTypeNames`.
  - When `targetWorkflowId === null` (importing global types), also ensure no field references a workflow-local type (`existingTypes.get(ref)?.workflow_id != null`).
  - Conflict message: `"A type named \"...\" already exists in this workflow"` when `targetWorkflowId !== null`, else `"A type named \"...\" already exists in this folder"`.
- `buildBatchPayload(drafts, targetFolderId = null, targetWorkflowId = null)`:
  - Sets `workflow_id: targetWorkflowId` and `folder_id: targetWorkflowId ? null : targetFolderId` on every item.

### 2. `web/src/features/types/JsonImportDrawer.tsx`
- Add optional props `workflowId?: string` and `defaultScope?: "local" | "global"` to both `JsonImportDrawerProps` and `CreateTypeFromJsonButton`.
- Load `useCustomTypes(workflowId)` and `useTypesById(workflowId)`.
- State `const [scope, setScope] = useState<"local" | "global">(workflowId ? (defaultScope ?? "local") : "global");`.
- Effective `targetWorkflowId = scope === "local" && workflowId ? workflowId : null`.
- Effective `effectiveFolderId = scope === "global" ? targetFolderId : null`.
- Show Scope segmented toggle (`This workflow` / `Global`) when `workflowId` is set, and show `<FolderSelect>` only when `scope === "global"`.
- Include `scope` in the `analyzed` cache key (`${scope}\n${effectiveFolderId ?? ""}\n${rootName}\n${rawJson}`).
- Filter `existing` structs and `enum_ref` choices: when `scope === "global"`, exclude types with `t.workflow_id`.
- Pass `effectiveFolderId` and `targetWorkflowId` to `inferTypesFromJson`, `validateDrafts`, `buildBatchPayload`, and `takenTypeNames` inside `DraftCard`.

### 3. Wire `workflowId` into `DebugPanel.tsx` & `JobDetailPage.tsx`
- **`web/src/features/workflows/components/DebugPanel.tsx`** (lines 428, 459): pass `workflowId={job.workflow_id}` (or whatever prop holds the current workflow's ID) to `<CreateTypeFromJsonButton />` so creating a type from debug output defaults to workflow-local!
- **`web/src/pages/JobDetailPage.tsx`** (lines 233, 240, 322, 343, 345): check if the job's workflow still exists using `useWorkflows()` (`const workflowExists = !!view.workflowId && (workflows.data ?? []).some((w) => w.id === view.workflowId)`). Pass `workflowId={workflowExists ? view.workflowId : undefined}` to `<CreateTypeFromJsonButton />` so it defaults to workflow-local when the workflow still exists and falls back cleanly to Global if the workflow was deleted!

---

## Part 4: Redesigned `StudioTypesDrawer.tsx`

Update `web/src/features/workflows/components/StudioTypesDrawer.tsx`:
- Add required prop `workflowId: string` to `StudioTypesDrawerProps` and pass `workflowId={workflow.id}` from `WorkflowStudioPage.tsx:663`.
- Load `useCustomTypes(workflowId)`, `useTypesById(workflowId)`, `useDeleteCustomType()`, `usePromoteCustomType()`, `useTypeFolders()`, `useTypeFoldersById()`.
- Partition matching types cleanly:
  1. **`local`**: types where `t.workflow_id === workflowId` (sorted alphabetically).
  2. **`globalUsed`**: global types (`!t.workflow_id`) where `usedTypeIds.has(t.id)`.
  3. **`globalOther`**: remaining global types (`!t.workflow_id && !usedTypeIds.has(t.id)`).
- Sections rendered inside the drawer:
  - **Primary section — `This workflow`** (always shown when not searching, with an empty hint like `"No workflow-local types yet. Click New or From JSON to create one scoped to this workflow."`):
    - Each row shows name, `TypeKindBadge`, `typeSize`, description, `TypeContents`, plus actions:
      - **Edit** (`Pencil`)
      - **Promote to global** (`Globe` or `ArrowUpRight`) → opens a compact `PromoteTypeModal` with `<FolderSelect>` and, if the type transitively references other local types in `typesById`, explicitly lists them: `"Also promotes nested local types: Inner, Status"`. Calls `promote.mutateAsync({ id, folder_id })` and toasts `"Promoted X to Global"` (or `"Promoted X (+N nested) to Global"`).
      - **Delete** (`Trash2`) → confirms `"Delete workflow type ${t.name}?"` and calls `remove.mutateAsync(t.id)` (handling `409 Conflict` if nested by another local type via error toast).
  - **Secondary section — `Global types`** (with `Used in this workflow` badge on `globalUsed`, pinned ahead of `globalOther`, and a link/hint to `/types` for managing global folders):
    - Keeps Edit action (opening `TypeFormDrawer` in global mode).
- `New` button opens `TypeFormDrawer` with `workflowId={workflowId}` and `defaultScope="local"`.
- `From JSON` button opens `JsonImportDrawer` with `workflowId={workflowId}` and `defaultScope="local"`.

---

## Verification Checks

1. Verify TypeScript types, ESLint, and production build pass cleanly.
2. Check all user flows:
   - `/types` shows only global types (never workflow-local types).
   - Inside Studio → click **Types**: create a new local struct `ExtractedData` and a local enum `Decision` → appear under **This workflow**, do NOT appear on `/types`.
   - Create a local struct nesting another local struct → click **Promote to global** → modal notes nested local type will also be promoted → confirm → both appear on `/types` in the chosen folder.
   - Delete an unused local type from Studio Types drawer → removed immediately.
   - Duplicate a workflow with local types from `/workflows` → calls `POST /api/v1/workflows/{id}/duplicate`, new workflow has its own independent local types.
   - Click "Create type from JSON" in Studio Debug or Job Detail → defaults to `This workflow` (with toggle to `Global`).

---

## Files to Touch
- `web/src/features/types/typesApi.ts`
- `web/src/features/workflows/WorkflowList.tsx`
- `web/src/features/types/TypeFormDrawer.tsx`
- `web/src/features/types/jsonInfer.ts`
- `web/src/features/types/JsonImportDrawer.tsx`
- `web/src/features/workflows/components/StudioTypesDrawer.tsx`
- `web/src/features/workflows/WorkflowStudioPage.tsx` (pass `workflowId` to `StudioTypesDrawer`)
- `web/src/features/workflows/components/DebugPanel.tsx`
- `web/src/pages/JobDetailPage.tsx`

## Verification
```bash
(cd web && bun install --frozen-lockfile && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
