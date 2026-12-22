# Task 03: Target Workflow Badge on Canvas for `invoke_workflow` & `for_each` (#26)

## Dependencies
- None.

## Goal
Display the target sub-workflow directly on the diagram canvas card (`CaviarNodeCard`) for both `invoke_workflow` and `for_each` nodes—in both Workflow Studio and Job Trace canvases—along with a compact clickable open icon to jump straight to the target sub-workflow without having to click the node and open the inspector first.

---

## Detailed Changes

### 1. Expose `workflowsById` in `StudioContext`

1. **`web/src/features/workflows/studioContext.ts`**:
   - Import `WorkflowSummary` from `../../api/types.ts`.
   - Add `workflowsById?: Map<string, WorkflowSummary>` to `StudioContextValue`:
     ```ts
     /** Workflows by id once loaded, used by `invoke_workflow` / `for_each` cards. */
     workflowsById?: Map<string, WorkflowSummary>;
     ```
     (Leaving it `undefined` while `useWorkflows()` is still loading lets `CaviarNodeCard` distinguish "still loading" from "deleted workflow".)
2. **`web/src/features/workflows/WorkflowStudioPage.tsx`**:
   - Import `useWorkflows` from `../../api/queries.ts` (already cached under `["workflows"]`, shared with `SubWorkflowPicker`).
   - Inside `WorkflowStudio` (where `const studio = useMemo(...)` is constructed around line 389):
     ```ts
     const workflows = useWorkflows();
     const workflowsById = useMemo(
       () => (workflows.data ? new Map(workflows.data.map((w) => [w.id, w])) : undefined),
       [workflows.data],
     );
     ```
   - Include `workflowsById` in `studio` and its dependency array.
3. **`web/src/features/jobs/TraceCanvas.tsx`**:
   - Import `useWorkflows` from `../../api/queries.ts`.
   - Inside `TraceCanvas`, fetch `const workflows = useWorkflows();`, compute `workflowsById` the same way, and pass `workflowsById` in `ctx` (`StudioContext.Provider`).

---

### 2. Render Target Sub-Workflow Strip on `CaviarNodeCard`

1. **`web/src/features/workflows/components/CaviarNodeCard.tsx`**:
   - Import `Link` from `react-router-dom` and `CornerDownRight`, `ExternalLink` (or `ArrowUpRight`) from `lucide-react`.
   - Destructure `workflowsById` from `useStudio()`.
   - When `data.node_key === "invoke_workflow" || data.node_key === "for_each"`:
     - Extract `const targetId = typeof data.input.workflow_id === "string" ? data.input.workflow_id.trim() : "";`
     - Render a compact sub-workflow strip between the node `id`/overlay row and the branches divider (`mx-2.5 mb-2 flex items-center gap-1.5 rounded border border-subtle/80 bg-canvas/70 px-2 py-1 text-[11px]`):
       - **Leading icon**: `<CornerDownRight className="size-3 shrink-0 text-muted" aria-hidden />`
       - **Four clean states**:
         1. **Empty (`!targetId`)**:
            - `<span className="min-w-0 flex-1 truncate italic text-muted">No workflow selected</span>`
         2. **Template expression (`targetId.includes("{{")`)**:
            - `<span className="min-w-0 flex-1 truncate font-mono text-[10px] text-primary" title={targetId}>{targetId}</span>`
         3. **Resolved workflow (`const target = workflowsById?.get(targetId)`)**:
            - `<span className="min-w-0 flex-1 truncate font-medium text-primary" title={target.name}>{target.name}</span>`
            - Trailing clickable open button (`Link` to `/workflows/${target.id}`, which opens in a Studio tab via the multi-tab router):
              ```tsx
              <Link
                to={`/workflows/${target.id}`}
                className="nodrag nopan flex size-4 shrink-0 items-center justify-center rounded text-muted hover:bg-hover hover:text-accent-blue"
                title={`Open ${target.name}`}
                aria-label={`Open workflow ${target.name}`}
                onMouseDown={(e) => e.stopPropagation()}
                onClick={(e) => e.stopPropagation()}
              >
                <ExternalLink className="size-3" aria-hidden />
              </Link>
              ```
              (Make sure `nodrag nopan` and `stopPropagation()` on both `onMouseDown` and `onClick` are present, matching the breakpoint toggle button, so clicking the link opens the workflow cleanly without starting a node drag or toggling node selection.)
         4. **Unresolved (`targetId` non-empty, not a template, no match)**:
            - If `workflowsById === undefined` (still loading): `<span className="min-w-0 flex-1 truncate font-mono text-[10px] text-muted">…</span>`
            - Otherwise (loaded and missing): `<span className="min-w-0 flex-1 truncate text-accent-red" title={`Missing workflow: ${targetId}`}>Deleted workflow</span>`
   - Keep the input handle at `style={{ top: 22 }}` (unchanged—still aligned with the header row) and keep the card width at `w-[230px]`.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / UI checks:
1. Open a workflow in Studio containing `invoke_workflow` and/or `for_each` nodes:
   - Configured node displays the target workflow's name directly on the canvas card without selecting the node.
   - Changing the target workflow in `NodeInspector` immediately updates the name shown on the card.
   - Clicking the small open icon on the card navigates to `/workflows/<target_id>` (opening it in a Studio tab) without dragging the node.
   - An unconfigured `invoke_workflow` / `for_each` shows muted *No workflow selected*.
   - A templated `workflow_id` (e.g. `{{$input.wf_id}}`) displays the expression in monospace with no open icon.
   - A `workflow_id` pointing to a deleted workflow shows red *Deleted workflow*.
2. Open a completed/running job in **Jobs** whose workflow contains `invoke_workflow` or `for_each` → verify the read-only **TraceCanvas** also displays the target workflow name and quick-open icon on the node card.
