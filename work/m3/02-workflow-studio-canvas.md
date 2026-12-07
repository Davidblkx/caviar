# M3.2 — Horizontal Visual Workflow Studio (`@xyflow/react`)

## Goal
Build the Workflows list page and the horizontal n8n-inspired Visual Workflow Studio using `@xyflow/react`, complete with categorized drag-and-drop node palette, single-edge named branch handles, contextual right-hand Inspector, dynamic `Switch` case builder, upstream variable picker (`{{$field}}` / `{{$input.*}}`), live validation diagnostics, and manual run (with optional file upload).

## Prerequisites
- M3.1

## Files to Create / Modify
- **Modify**: `web/package.json` (add `@xyflow/react`), `web/src/App.tsx` (add `/workflows/:id` route), `web/src/pages/WorkflowsPage.tsx`
- **Create**:
  - `web/src/features/workflows/WorkflowList.tsx`
  - `web/src/features/workflows/WorkflowStudioPage.tsx`
  - `web/src/features/workflows/components/CaviarNodeCard.tsx` (custom React Flow node styled in Zed OneDark)
  - `web/src/features/workflows/components/NodePalette.tsx` (left collapsible palette grouped by `NodeCategory`)
  - `web/src/features/workflows/components/NodeInspector.tsx` (right contextual panel: typed inputs, retry override, `Switch` cases, variable picker)
  - `web/src/features/workflows/components/VariablePickerPopover.tsx` (lists `{{$field}}`, `{{$input.*}}`, `{{$job.*}}`, and ancestor `{{node_id.field}}` from node & event catalogs)
  - `web/src/features/workflows/components/WorkflowSettingsModal.tsx` (name, description, cron, subscribed events with autocomplete from `GET /api/v1/events/catalog`, status toggle)
  - `web/src/features/workflows/components/ManualRunModal.tsx` (JSON input editor + drag-and-drop file upload for CSV/PDFs → `POST /api/v1/workflows/{id}/run`)
  - `web/src/features/workflows/graphUtils.ts` (bidirectional conversion between `WorkflowDefinition` ↔ React Flow `Node[]`/`Edge[]`, cycle check, upstream ancestor computation)

## Detailed Specification

1. **Workflows List (`WorkflowList.tsx`)**:
   - Table/cards showing workflow name, status badge (`Active` / `Inactive` / `Invalid`), triggers (cron badge + subscribed event pills), validation error count, and quick actions: **Open Studio**, **Run Now** (opens `ManualRunModal`), **Toggle Active/Inactive**, **Duplicate**, **Delete**.
   - **+ New Workflow** button creates an empty draft and opens the Studio.

2. **3-Pane Horizontal Studio Layout (`WorkflowStudioPage.tsx`)**:
   - **Top Toolbar**: Back link, editable workflow name, status badge + Active toggle (disabled with tooltip if invalid), **Settings** (cron & events), **Validate**, **Save** (dirty indicator + `Ctrl/Cmd+S`), **Run Now** button.
   - **Left Pane (`NodePalette`, ~240px, collapsible)**: Search filter + collapsible sections by `NodeCategory` (`Flow`, `Human`, `IO & External`, `Finance`, `Packages`) populated live from `GET /api/v1/nodes/catalog`. Drag a node onto the canvas (or click to drop near center).
   - **Center Pane (`@xyflow/react`)**:
     - Horizontal left-to-right flow, dot grid background using `--bg-canvas` / `--border-subtle`, zoom/fit controls, and MiniMap (on wide screens).
     - `CaviarNodeCard`:
       - Left side: single target handle (`input`).
       - Right side: labeled source handles for each branch returned by the node (`ok`, `empty`, dynamic `Switch` case keys + `default`, etc.) plus a subtle muted red handle for optional `on_error`.
       - Displays node category color accent, icon, editable label, `node_id` monospace tag, and inline validation warning badge if any `ValidationIssue` targets this node.
     - **Single-edge-per-branch rule**: Connecting a source handle replaces any existing edge from that exact `(source, sourceHandle)` pair (matching `branches: HashMap<String, String>`). Prevent self-loops in `isValidConnection`.
   - **Right Pane (`NodeInspector`, ~360px–420px, collapsible)**:
     - Node ID (editable unique identifier with validation), Label, Description.
     - **Typed Input Form** generated from `NodeField[]`:
       - `String` / `Any`: text input or multiline textarea with **`+ Var`** button opening `VariablePickerPopover` (inserts `{{$field}}` / `{{node.field}}` at cursor!).
       - `Int` / `Float`: numeric input (with toggle to enter a `{{...}}` template expression!).
       - `Bool`: checkbox/switch (with template toggle).
       - `Array` / `Map`: structured JSON/key-value editor with live JSON syntax check + `+ Var` support.
     - **Special `Switch` Case Editor**: Add, reorder, edit (`key`, `label`, `expr`), and delete cases; immediately updates the node's right-hand handles on the canvas!
     - **Retry Policy Override**: Collapsible section showing node's default retry policy with toggle to override `max_attempts`, `base_delay_secs`, `backoff_multiplier`.
     - **Validation Diagnostics Strip** (bottom of canvas or inspector): Clicking any `ValidationIssue` selects and centers the offending node on the canvas.

3. **Variable Picker (`VariablePickerPopover.tsx`)**:
   - Traverses incoming edges in the current React Flow graph to compute:
     1. **Previous Node (`$`)**: fields from the direct incoming edge's source branch `output: NodeField[]`.
     2. **Trigger / Event Input (`$input`)**: merged `payload_fields` from `GET /api/v1/events/catalog` for the workflow's `subscribed_events` (plus `$input.files` for manual uploads).
     3. **Job Metadata (`$job`)**: `$job.id`, `$job.workflow_id`, `$job.correlation_id`.
     4. **Earlier Ancestor Nodes (`<node_id>.*`)**: every reachable ancestor node's declared branch output fields + `<node_id>.$branch`.
   - Clicking any field inserts `{{...}}` directly into the active input!

4. **Manual Run Modal (`ManualRunModal.tsx`)**:
   - Allows entering optional JSON input AND/OR attaching 1..N files (e.g., bank CSVs or invoice PDFs).
   - Submits multipart or JSON to `POST /api/v1/workflows/{id}/run` and offers a direct **"View Job"** toast link to track the run.

## Edge Cases & Gotchas
- Make sure `@xyflow/react/dist/style.css` is imported and overridden cleanly with our Zed OneDark CSS variables (edges, controls, minimap, selection box).
- Warn users before navigating away if the canvas has unsaved changes (or clearly show an unsaved dot on the Save button).
- On `768×700` viewports, Left Palette and Right Inspector collapse to toggleable overlays so the canvas stays usable.

## Verification
```bash
cd web
npm run lint
npm run typecheck
npm run build
```
Once green, check off **M3.2** in `work/index.md`.
