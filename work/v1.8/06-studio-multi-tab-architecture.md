# Task 06: Multi-Tab Workflow Studio Host & Tab Bar (#4)

## Dependencies
- **Task 01** (`01-studio-docked-type-pane.md`) — modifies `WorkflowStudioPage.tsx` keyboard shortcuts and layout, so Task 06 should build on top of it cleanly.

## Goal
Allow editing multiple workflows simultaneously in IDE-style tabs under `/workflows/*`, keeping each open workflow's React Flow state (nodes, edges, unsaved edits, zoom/pan, inspector selection, docked type pane) alive while switching tabs:
1. **Refactor `web/src/features/workflows/WorkflowStudioPage.tsx` for multi-instance hosting**:
   - Accept optional tab-host props:
     ```ts
     export interface WorkflowStudioPageProps {
       /** Workflow ID when mounted by WorkflowsPage tab host; falls back to URL `:id`. */
       workflowId?: string;
       /** Whether this tab is currently visible and owns keyboard shortcuts (default: true). */
       isActive?: boolean;
       /** True when rendered inside the tab host (hides Back button, delegates beforeunload). */
       inTabHost?: boolean;
       onDirtyChange?: (dirty: boolean) => void;
       onTitleChange?: (name: string) => void;
       onCloseTab?: () => void;
     }
     ```
   - **Active-tab keyboard gating**: In `onKeyDown` (`Ctrl+S`, `Ctrl+K`, `Shift+A`, `Alt+T`), return early immediately if `!isActive`. Only the currently active tab handles shortcuts!
   - **Report dirty state & title upward**:
     - Call `onDirtyChange?.(dirty)` in an effect whenever `dirty` changes (and reset to `false` on unmount).
     - Call `onTitleChange?.(meta.name)` whenever `meta.name` changes (so renaming a workflow updates its tab label live!).
   - **Delegate `beforeunload` when `inTabHost`**: Skip registering `window.addEventListener("beforeunload", ...)` inside `WorkflowStudioPage` when `inTabHost` is true (the tab host in `WorkflowsPage` registers a single `beforeunload` listener covering all dirty tabs).
   - **Toolbar**: When `inTabHost` is true, omit the `ArrowLeft` "Back to workflows" button (the pinned **Workflows** tab in the tab bar replaces it).
   - **404 / deleted workflow state**: If fetching the workflow returns an error / not found while `inTabHost` is true, show a `"Close tab"` button calling `onCloseTab?.()`.
2. **Create `web/src/features/workflows/components/WorkflowTabBar.tsx`**:
   - Compact horizontal tab strip (`h-9 shrink-0 flex items-center gap-0.5 overflow-x-auto border-b border-subtle bg-chrome px-2`):
     - **Pinned left tab**: `Workflows` (with `Workflow` or `Folder` icon), active when viewing the workflow list (`/workflows`), navigates to `/workflows` without closing any open workflow tabs.
     - **Open workflow tabs**: one per `id` in `openTabIds`:
       - Displays live title (`titlesById[id] ?? workflowsById.get(id)?.name ?? "Loading…"`).
       - Shows a small amber dot (`bg-accent-amber`) when `dirtyById[id]` is true.
       - Active tab styling matches the app's surface (`bg-surface text-bright border-subtle`).
       - Close `×` button (`aria-label="Close <name>"`) and middle-click (`onAuxClick` button === 1) to close the tab (calls `onCloseTab(id)`).
     - **`+` button** at the right end of the strip (`title="Open another workflow"`, navigates to `/workflows`).
   - Only rendered when `openTabIds.length > 0` (so `/workflows` with no open tabs looks identical to today).
3. **Update `web/src/pages/WorkflowsPage.tsx` as the Tab Host**:
   - Read active route using `useMatch("/workflows/:id")` (instead of `<Routes>` unmounting `WorkflowStudioPage` on every route change!).
   - Manage tab state:
     - `openTabIds: string[]`, initialized from `sessionStorage` (`caviar.studio.openTabs`), validated as a string array, synced back to `sessionStorage` on change.
     - `dirtyById: Record<string, boolean>` and `titlesById: Record<string, string>`.
     - **Soft cap (10 tabs)**: When opening a new `workflowId` not yet in `openTabIds`, append it. If `next.length > 10`, find the **oldest inactive clean tab** (`!dirtyById[id] && id !== activeId`) and evict it (never evict a dirty tab!).
   - **Keep mounted without `display: none` glitches**:
     - Container: `<div className="relative flex min-h-0 flex-1 flex-col">`.
     - Render `<WorkflowTabBar />` when `openTabIds.length > 0`.
     - Content area: `<div className="relative min-h-0 flex-1">`:
       - Workflow List pane (`/workflows` index): shown when `!activeWorkflowId` (`className={activeWorkflowId ? "invisible pointer-events-none absolute inset-0 overflow-hidden" : "flex h-full flex-col overflow-auto"}` or conditionally rendered since `WorkflowList` is lightweight and stateless—rendering `WorkflowList` only when `!activeWorkflowId` is even cleaner!).
       - Open Studio tabs: map over `openTabIds` and render each inside:
         ```tsx
         <div
           key={id}
           aria-hidden={id !== activeWorkflowId}
           className={
             id === activeWorkflowId
               ? "flex h-full flex-col"
               : "invisible pointer-events-none absolute inset-0 flex flex-col overflow-hidden"
           }
         >
           <Suspense fallback={<Spinner label="Loading studio…" />}>
             <WorkflowStudioPage
               workflowId={id}
               isActive={id === activeWorkflowId}
               inTabHost
               onDirtyChange={(dirty) => setDirty(id, dirty)}
               onTitleChange={(name) => setTitle(id, name)}
               onCloseTab={() => closeTab(id)}
             />
           </Suspense>
         </div>
         ```
   - **Closing a tab (`closeTab(id)`)**:
     - If `dirtyById[id]` is true, confirm with `window.confirm(\`Discard unsaved changes in "${label}"?\`)`; abort if cancelled.
     - Remove `id` from `openTabIds`, `dirtyById`, and `titlesById`.
     - If `id === activeWorkflowId`, navigate to the adjacent remaining tab (prefer right neighbor, else left neighbor, else `/workflows`).
   - **Auto-prune deleted workflows**:
     - Subscribe to `useWorkflows()`; once `workflows.isSuccess`, if any `id` in `openTabIds` is no longer in `workflows.data` and is not dirty, remove it from `openTabIds` (and if it was `activeWorkflowId`, navigate to `/workflows`).
   - **Combined `beforeunload` guard**:
     - Register a single `beforeunload` listener in `WorkflowsPage` whenever `Object.values(dirtyById).some(Boolean)`.

---

## Important Edge Cases to Handle

1. **Duplicate / Create from `WorkflowList`**:
   - Creating or duplicating a workflow navigates to `/workflows/${newId}`, which automatically opens a new tab and activates it.
2. **Refreshing the page while on `/workflows/:id`**:
   - `sessionStorage` restores previous `openTabIds`, and the URL's `:id` is guaranteed to be included and active.
3. **Opening a workflow already in `openTabIds`**:
   - Navigating to `/workflows/:id` simply switches to that existing tab without duplicating it or resetting its unsaved draft!
4. **React Flow viewport & modals**:
   - Because inactive tabs use `invisible pointer-events-none absolute inset-0` instead of `display: none`, React Flow keeps its real pixel size and pan/zoom state when switching back and forth.

---

## Verification

```bash
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / browser verification:
1. Open `/workflows` → no tab bar shown initially.
2. Open Workflow A → tab bar appears (`Workflows | Workflow A | +`). Make an unsaved edit (drag a node or rename) → amber dirty dot appears on `Workflow A` tab.
3. Click the pinned `Workflows` tab → Workflow List shows while `Workflow A` stays in the tab bar with its dirty dot.
4. Open Workflow B → both `Workflow A` and `Workflow B` are in the tab bar. Press `Ctrl+S` on `Workflow B` → saves ONLY `Workflow B`; `Workflow A` still has its unsaved changes!
5. Switch back to `Workflow A` → unsaved changes and pan/zoom position are intact.
6. Close `Workflow A` via `×` → confirmation prompt appears because it is dirty; cancelling keeps it open; confirming closes it and activates `Workflow B`.
7. Refresh browser → remaining open tab IDs restore from `sessionStorage`.
