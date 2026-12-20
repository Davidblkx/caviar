# Task 07: Studio Tabs — Sub-Workflow Tab Opening, Leave Guard & Shortcuts (#4)

## Dependencies
- **Task 06** (`06-studio-multi-tab-architecture.md`) — provides the `WorkflowsPage` tab host, `WorkflowTabBar`, and `dirtyById` tracking.

## Goal
Polish the multi-tab Studio workflow with seamless sub-workflow navigation, dirty-leave protection when navigating out of `/workflows/*`, and keyboard shortcuts:
1. **Open sub-workflows as Studio tabs (`web/src/features/workflows/components/NodeInspector.tsx`)**:
   - In `SubWorkflowPicker`, remove `target="_blank"` from the `<Link to={`/workflows/${value}`}>` (change label from `"Open sub-workflow ↗"` to `"Open sub-workflow"`).
   - Normal left-click now opens the sub-workflow directly as a **Studio tab** in the same window (keeping the parent workflow tab open and dirty-safe right next to it!), while middle-click or `Ctrl/Cmd+Click` still opens a new browser tab natively.
2. **Dirty navigation guard when leaving `/workflows/*` (`web/src/components/AppShell.tsx` & `web/src/pages/WorkflowsPage.tsx`)**:
   - Because the app uses `<BrowserRouter>` (not a data router, so React Router's `useBlocker` is unavailable), add a tiny **`NavigationGuardContext`** (in `web/src/components/AppShell.tsx` or a dedicated `web/src/lib/navigationGuard.ts`):
     ```ts
     export interface NavigationGuardContextValue {
       /** Register a guard returning `true` to allow leaving or `false` to stay. Returns unregister fn. */
       setGuard: (fn: (() => boolean) | null) => void;
       /** Runs the active guard (if any). Returns `true` if navigation may proceed. */
       canLeave: () => boolean;
     }
     ```
   - In `WorkflowsPage.tsx`: register a guard whenever `anyDirty` is true:
     - Prompts `window.confirm("You have unsaved changes in open workflow tabs. Discard them and leave?")`.
     - Cleans up the guard on unmount or when `anyDirty` becomes false.
   - In `AppShell.tsx`:
     - On sidebar `<NavLink>` clicks whose destination leaves `/workflows` (i.e. `!item.to.startsWith("/workflows")` when `location.pathname.startsWith("/workflows")`), call `if (!canLeave()) e.preventDefault()`.
     - Also check `canLeave()` before `logout()` in the sidebar.
3. **Tab keyboard shortcuts in `WorkflowsPage.tsx`**:
   - Listen on `window` `keydown` (only when `openTabIds.length > 0` and `!document.querySelector("[aria-modal='true']")`):
     - **`Alt+]`** (next tab) and **`Alt+[`** (previous tab): cycle through `[null (Workflows list), ...openTabIds]` cleanly!
     - **`Alt+W`**: when on an active workflow tab (`activeWorkflowId`), close it via `closeTab(activeWorkflowId)` (respecting the dirty confirm prompt).
   - *(Uses `Alt+]` / `Alt+[` / `Alt+W` because browsers reserve `Ctrl+W` and `Ctrl+Tab`.)*
   - Show subtle shortcut hints in tab bar button `title` tooltips (e.g. `Close tab (Alt+W)`).

---

## Verification

```bash
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / browser verification:
1. Open a parent workflow with a `for_each` or `invoke_workflow` node, click **"Open sub-workflow"** → opens the sub-workflow as a new Studio tab next to the parent workflow tab.
2. Make an unsaved edit in a workflow tab, then click **Jobs & History** or **Settings** in the left sidebar → confirmation dialog appears; cancelling keeps you in Studio with all unsaved tabs intact; confirming navigates away.
3. With no dirty tabs, clicking **Jobs & History** navigates immediately with no prompt.
4. Press `Alt+]` / `Alt+[` → cycles smoothly between open workflow tabs and the pinned `Workflows` list tab.
5. Press `Alt+W` on an active workflow tab → closes the tab (confirming first if dirty).
