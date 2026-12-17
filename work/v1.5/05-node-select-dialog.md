# Task 05: Studio Node Select Picker on Edge Drop & Shortcut (#12)

## Dependencies
None.

## Goal
Make wiring workflows much faster in Studio (`/workflows/:id`):
1. **Drag output handle to empty canvas → Node Picker**: When dragging from any node's **output (source) handle** and releasing on empty canvas (i.e., not onto a valid target handle), open a floating command-palette popover near the drop point with a searchable list of all connectable nodes (excluding `start`, which has no input handle). Selecting a node adds it at the drop position and automatically connects the dragged output branch to the new node's input.
2. **Canvas quick-add shortcut**: Pressing `Shift+A` or `Ctrl+K` / `Cmd+K` while focused on the canvas (not typing in an input/editor) opens the same picker centered over the canvas to insert a standalone node.
3. Full keyboard ergonomics: auto-focused search input, `ArrowUp`/`ArrowDown` navigation, `Enter` to insert, `Escape` or outside click to close.

Frontend-only task — no backend changes required.

---

## Part 1: Floating Picker Component (`web/src/features/workflows/components/NodePickerPopover.tsx`)

Create `web/src/features/workflows/components/NodePickerPopover.tsx`:

### Props
```ts
export interface NodePickerProps {
  catalog: NodeCatalogEntry[];
  /** Screen coordinates (`clientX`, `clientY`) to anchor near; if omitted, centers in viewport. */
  anchor: { x: number; y: number } | null;
  /** Optional subtitle shown in the header, e.g. `Connect from fetch_email · ok`. */
  contextLabel?: string;
  /** Exclude `start` when connecting from an output handle (start has no target handle). */
  excludeStart?: boolean;
  onSelect: (nodeKey: string) => void;
  onClose: () => void;
}
```

### Layout, Positioning & Portal
- Render via `createPortal(..., document.body)` at `z-50` so it never clips inside the React Flow viewport or side panes.
- Render a transparent full-screen backdrop (`fixed inset-0 z-50`) where `onMouseDown` outside the panel closes the popover (use `onMouseDown` on backdrop / stop propagation on panel so clicks feel instant and don't bubble to React Flow).
- Register `useOverlayLayer(onClose)` from `../../../components/overlay.ts` so `Escape` closes it cleanly on top of the overlay stack.
- Panel dimensions: `w-[320px] max-h-[380px] flex flex-col rounded-md border border-strong bg-surface shadow-2xl`.
- Clamp `anchor` to viewport bounds (`PADDING = 12`, estimated width `320`, height `380`):
  - If `anchor` is provided:
    - `left = Math.max(12, Math.min(anchor.x + 8, window.innerWidth - 320 - 12))`
    - `top = Math.max(12, Math.min(anchor.y - 16, window.innerHeight - 380 - 12))`
  - If `anchor` is `null` (shortcut mode): center horizontally and slightly above vertical middle (`left = (window.innerWidth - 320) / 2`, `top = Math.max(64, (window.innerHeight - 380) / 3)`).

### Search, Grouping & Keyboard Navigation
- Auto-focus the search `<input>` on mount (`useEffect(() => inputRef.current?.focus(), [])`).
- Filter `catalog` by:
  1. `excludeStart ? n.key !== "start" : true`
  2. Case-insensitive match against `${n.name} ${n.key} ${n.description} ${CATEGORY_META[n.category].label}`.
- Group matching nodes using `CATEGORY_ORDER` (from `../studioContext.ts`), sorted alphabetically by `name` within each group — **and** maintain a single flattened ordered array `flatNodes: NodeCatalogEntry[]` matching the exact visual order so `activeIndex` moves seamlessly across category headers!
- Clamp/reset `activeIndex` to `0` whenever `query` changes.
- Handle `onKeyDown` on the search input (and panel):
  - `ArrowDown`: `(activeIndex + 1) % flatNodes.length` (when non-empty), `e.preventDefault()`.
  - `ArrowUp`: `(activeIndex - 1 + flatNodes.length) % flatNodes.length`, `e.preventDefault()`.
  - `Enter`: if `flatNodes[activeIndex]` exists, `e.preventDefault(); onSelect(flatNodes[activeIndex].key)`.
- Keep the active item scrolled into view via `scrollIntoView({ block: "nearest" })` on the active button ref.
- Each node row displays:
  - Category icon (`CATEGORY_META[n.category].icon` colored with `meta.color`)
  - Node `name` (bright) + `key` (mono muted)
  - Optional 1-line truncated `description` (`text-[11px] text-muted truncate`)
  - Hovering updates `activeIndex`; clicking calls `onSelect(n.key)`.
- Footer bar (`border-t border-subtle px-2.5 py-1.5 text-[10px] text-muted`): subtle keyboard hints (`↑↓ navigate · ↵ insert · Esc cancel`).

---

## Part 2: Wire into `WorkflowStudioPage.tsx`

Update `web/src/features/workflows/WorkflowStudioPage.tsx`:

### 1. Picker State
Add state in `StudioEditor`:
```ts
interface PendingNodePicker {
  anchor: { x: number; y: number } | null;
  flowPosition?: { x: number; y: number };
  connection?: {
    sourceNodeId: string;
    sourceHandle: string;
  };
}

const [picker, setPicker] = useState<PendingNodePicker | null>(null);
```

### 2. Refactor `addNode` to return the created node ID (or accept optional connection)
Update `addNode` in `WorkflowStudioPage.tsx`:
```ts
const addNode = useCallback(
  (
    key: string,
    position?: { x: number; y: number },
    connectFrom?: { sourceNodeId: string; sourceHandle: string },
  ) => {
    const id = uniqueNodeId(key, takenIds);
    let pos = position;
    if (!pos) {
      const pane = document.querySelector(".react-flow")?.getBoundingClientRect();
      const center = pane ? { x: pane.left + pane.width / 2, y: pane.top + pane.height / 2 } : { x: 400, y: 300 };
      pos = flow.screenToFlowPosition(center);
      pos = { x: pos.x - 115 + (takenIds.size % 5) * 16, y: pos.y - 40 + (takenIds.size % 5) * 16 };
    }
    setNodes((ns) => [
      ...ns.map((n) => (n.selected ? { ...n, selected: false } : n)),
      { id, type: "caviar", position: pos, selected: true, data: { node_key: key, input: {} } },
    ]);
    if (connectFrom) {
      // One edge per branch: replace any previous edge from the same (source, sourceHandle).
      setEdges((es) => [
        ...es.filter((e) => !(e.source === connectFrom.sourceNodeId && e.sourceHandle === connectFrom.sourceHandle)),
        makeEdge(connectFrom.sourceNodeId, connectFrom.sourceHandle, id),
      ]);
    }
    setInspectorOpen(true);
  },
  [flow, setNodes, setEdges, takenIds],
);
```

### 3. Handle `onConnectEnd` on `<ReactFlow>`
Import `type OnConnectEnd` from `@xyflow/react` and add:
```ts
const onConnectEnd: OnConnectEnd = useCallback(
  (event, connectionState) => {
    // Only open when a drag from a source (output) handle did NOT complete a valid connection.
    if (connectionState.isValid) return;
    if (connectionState.fromHandle?.type !== "source") return;
    const sourceNodeId = connectionState.fromNode?.id;
    const sourceHandle = connectionState.fromHandle?.id;
    if (!sourceNodeId || !sourceHandle) return;

    const point = "changedTouches" in event ? event.changedTouches[0] : event;
    if (!point) return;

    // Only trigger when released inside the React Flow canvas pane (ignore drags dropped on toolbars/panels).
    const pane = document.querySelector(".react-flow")?.getBoundingClientRect();
    if (
      pane &&
      (point.clientX < pane.left ||
        point.clientX > pane.right ||
        point.clientY < pane.top ||
        point.clientY > pane.bottom)
    ) {
      return;
    }

    const flowPos = flow.screenToFlowPosition({ x: point.clientX, y: point.clientY });
    // Align the new node's left input handle (at top: 22px in CaviarNodeCard) with the drop point.
    setPicker({
      anchor: { x: point.clientX, y: point.clientY },
      flowPosition: { x: flowPos.x, y: flowPos.y - 22 },
      connection: { sourceNodeId, sourceHandle },
    });
  },
  [flow],
);
```
Pass `onConnectEnd={onConnectEnd}` to `<ReactFlow ... />`.

Note on existing behavior:
- Check if the user releases right on top of the same node or another node's invalid area: `connectionState.isValid` is `false`, so checking whether the pointer is over empty canvas (or pane) is great — wait: if they dropped over an existing node card (e.g. accidentally missed the small handle dot), should the picker open or only on empty pane? Actually opening whenever `!connectionState.isValid` and inside `.react-flow` is standard (like n8n) and helpful, or checking `!(event.target instanceof Element && event.target.closest(".react-flow__node"))` prevents accidental popups if someone tries to drop onto an existing node and misses by 2px. Check `target` carefully: checking `!target?.closest(".react-flow__node")` ensures it opens specifically when dropped on empty canvas (matching *"don't drop it in a node entry"*).

### 4. Keyboard Shortcut (`Shift+A` and `Ctrl/Cmd+K`)
Add a `useEffect` in `StudioEditor` listening for `keydown` on `window`:
- Skip if `picker` is already open, or if any modal/drawer is open (`settingsOpen || runOpen || debugOpen || typesDrawerOpen`).
- Skip if `event.target` is an editable element (`INPUT`, `TEXTAREA`, `SELECT`, or `closest("[contenteditable='true'], .cm-editor")`).
- Match:
  - `(e.metaKey || e.ctrlKey) && !e.altKey && e.key.toLowerCase() === "k"`, OR
  - `e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey && e.key.toLowerCase() === "a"`
- Call `e.preventDefault(); setPicker({ anchor: null });`.

### 5. Render `<NodePickerPopover />`
In `StudioEditor`'s JSX:
```tsx
{picker && (
  <NodePickerPopover
    catalog={catalog}
    anchor={picker.anchor}
    excludeStart={!!picker.connection}
    contextLabel={
      picker.connection
        ? `Connect from ${picker.connection.sourceNodeId} · ${picker.connection.sourceHandle}`
        : "Add node to canvas"
    }
    onSelect={(key) => {
      addNode(key, picker.flowPosition, picker.connection);
      setPicker(null);
    }}
    onClose={() => setPicker(null)}
  />
)}
```

---

## Verification Checks

1. Verify `@xyflow/react` v13 `OnConnectEnd` types compile strictly with `bun --bun run typecheck`.
2. Verify all edge cases:
   - Dragging from a normal branch (`ok`, `true`, switch case) to empty canvas → picker opens anchored at cursor, `start` excluded; choosing a node inserts it aligned with the drop point and creates the edge.
   - Dragging from `on error` handle to empty canvas → picker opens and connects the `on_error` edge (`makeEdge(source, ON_ERROR, newId)`).
   - Dragging from an already-connected branch to empty canvas and choosing a new node → replaces the branch's previous edge cleanly (1 edge per branch invariant preserved).
   - Dragging from a node's **input (target)** handle to empty canvas → does NOT open the picker.
   - Dragging from an output handle directly onto another node's input handle → connects normally without opening the picker.
   - Pressing `Shift+A` or `Ctrl/Cmd+K` on canvas → opens centered picker (all nodes available) and inserts a standalone node; does NOT fire while typing in NodeInspector or CodeMirror.
   - `Escape` or outside click closes the picker cleanly without leaving stray edges.

---

## Files to Touch
- `web/src/features/workflows/components/NodePickerPopover.tsx` (new)
- `web/src/features/workflows/WorkflowStudioPage.tsx`

## Verification
```bash
(cd web && bun install --frozen-lockfile && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
