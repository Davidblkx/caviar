# Task 04: Responsive Job Run View — Compact Header & Expand/Collapse Bottom Panel (#30)

## Dependencies
- None.

## Goal
Fix `JobDetailPage` (`/jobs/:id` and `/history/:id`) on short/medium landscape viewports such as a Z Fold 7 (`832×704`, below the `1280px` side-by-side breakpoint) so both the trace canvas and the bottom details panel are immediately usable, with a compact collapsible header and an Expand / Restore / Collapse toggle for the bottom panel.

---

## Root Cause

In `web/src/features/jobs/JobDetailPage.tsx`:
- The page wrapper is `<div className="flex min-h-0 flex-1 flex-col">` inside `AppShell`'s fixed-height viewport, pinning the entire page to `704px` on Z Fold 7 landscape.
- Below `1280px`, the `<header>` wraps its metadata and action buttons (~100–140px), and the trace canvas has a hardcoded `h-[420px]`. Combined with an optional error banner or sub-job badge, the bottom `<aside>` panel (`Step trace`, `Job I/O`, `Sub-jobs`, `Workspace files`) is squeezed to little or zero visible height.

---

## Detailed Changes

### 1. Compact & Collapsible Header Below `1280px` (`web/src/features/jobs/JobDetailPage.tsx`)

1. Detect wide vs narrow layout with `useMediaQuery("(min-width: 1280px)")` (already in `web/src/lib/hooks.ts`, same breakpoint used by `AppShell.tsx` and the existing `min-[1280px]:` classes).
2. Add local state `const [headerExpanded, setHeaderExpanded] = useState(false);` (only affects `< 1280px`; on `>= 1280px` the full header renders as before).
3. Tighten header layout below `1280px`:
   - Reduce vertical padding on narrow screens: `px-3 py-1.5 min-[1280px]:px-4 min-[1280px]:py-2.5`.
   - Keep Row 1 compact and single-line whenever possible:
     - Back button (`ArrowLeft`), truncated workflow name, `StatusBadge`, a small inline duration chip on narrow screens (e.g., `formatDuration(duration)`), and a subtle info/chevron toggle button (`Info` or `ChevronDown`/`ChevronUp`, `aria-expanded={headerExpanded}`, `aria-label="Toggle run details"`) to reveal/hide the metadata strip (`job <id>`, `workflow` link, trigger kind/source, `corr <id>`, `started ...`, and `Sub-job of ...` badge).
     - On `>= 1280px`: always show the metadata row and sub-job badge inline as today (no toggle button needed).
     - On `< 1280px`: keep the metadata row + sub-job badge hidden by default unless `headerExpanded` is `true` (putting them in a compact collapsible strip inside `<header>`).
   - Action buttons (`Resolve`, `Retry step`, `Restart latest`, `Dismiss`, `Cancel`, `Export JSON`):
     - On `< 1280px`, make `Export JSON` icon-only (keeping `title` and `aria-label="Export JSON"`) or compact so action buttons don't force an extra wrapped row on `776px` content width.
   - If `view.lastError` is present, constrain its banner height on narrow screens (`max-h-20 overflow-auto` on `< 1280px`) so a long stack/error message cannot push the canvas + bottom panel off-screen.

### 2. Balanced Split & Expand / Restore / Collapse Bottom Panel Below `1280px` (`web/src/features/jobs/JobDetailPage.tsx`)

1. Add bottom panel mode state for stacked (`< 1280px`) view:
   ```ts
   type PanelState = "split" | "expanded" | "collapsed";
   const [panelState, setPanelState] = useState<PanelState>("split");
   ```
   (On `>= 1280px`, the existing side-by-side two-column layout `grid-cols-[minmax(0,1fr)_460px]` is unchanged.)
2. Replace the fixed `h-[420px]` stacked grid below `1280px` with flex/grid sizing driven by `panelState`:
   - **`>= 1280px`** (side-by-side): keep `grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)_460px]` with `border-r` on the canvas and full-height `<aside>` on the right.
   - **`< 1280px`** (stacked vertical flex container `flex min-h-0 flex-1 flex-col`):
     - **`panelState === "split"`** (default):
       - Canvas container: `relative basis-[40%] min-h-[160px] max-h-[360px] shrink-0 border-b border-subtle` (on `704px` height with a ~48px compact header, canvas gets ~260px and `<aside>` gets ~390px — both comfortably usable!).
       - `<aside>`: `flex min-h-0 flex-1 flex-col bg-surface`.
     - **`panelState === "expanded"`**:
       - Canvas container: hidden (`hidden`, or height `0` so ReactFlow isn't taking space — note: hiding with `hidden` preserves React state cleanly; or keep mounted with `h-0 overflow-hidden border-0` if avoiding fitView flicker).
       - `<aside>`: `flex min-h-0 flex-1 flex-col bg-surface` (takes 100% of remaining vertical space).
     - **`panelState === "collapsed"`**:
       - Canvas container: `relative min-h-0 flex-1` (takes all remaining vertical space except the `<aside>` tab bar).
       - `<aside>`: `flex shrink-0 flex-col border-t border-subtle bg-surface` with only the header/tabs bar visible (body hidden).
3. **Panel toggle controls in the `<aside>` tab bar (shown only when `< 1280px`)**:
   - Wrap `<Tabs>` and the toggle buttons in a flex row (`flex items-center border-b border-subtle pr-2`):
     - Let `<Tabs>` take `min-w-0 flex-1 overflow-x-auto border-b-0 px-3` (so tabs scroll cleanly if narrow without double-bordering).
     - Add compact icon buttons on the right side of the tab bar:
       - **Expand / Restore** button (`Maximize2` when `split` or `collapsed` → sets `"expanded"`, `Minimize2` when `expanded` → sets `"split"`), with clear `title` and `aria-label` (`"Expand details panel"` / `"Restore split view"`).
       - **Collapse / Restore** button (`ChevronDown` when `split` or `expanded` → sets `"collapsed"`, `ChevronUp` when `collapsed` → sets `"split"`), with clear `title` and `aria-label` (`"Collapse details panel"` / `"Show details panel"`).
   - **Auto-restore on interaction**:
     - Clicking any tab while `panelState === "collapsed"` restores to `"split"` (so switching to `Job I/O` or `Sub-jobs` immediately shows its content).
     - Selecting a node on `TraceCanvas` (`onSelect`) sets `selected`, sets `tab("step")`, AND if `panelState === "collapsed"` restores `setPanelState("split")`.

### 3. Verify `TraceCanvas` Resize Behavior (`web/src/features/jobs/TraceCanvas.tsx`)

- Check `web/src/features/jobs/TraceCanvas.tsx` to confirm ReactFlow adapts cleanly when its container height changes between `split`, `collapsed`, and `expanded` (e.g., if hidden via `hidden` vs `h-0`, ensure ReactFlow canvas doesn't render blank on restore). If needed, keep the canvas wrapper cleanly sized or trigger fitView only on initial load without breaking user pan/zoom.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / DevTools responsive checks:
1. Open a completed run (`/history/:id`) and a live/failed run (`/jobs/:id`) at **`832×704`** (Z Fold 7 landscape):
   - Header is compact (~1 row) with a working toggle for run metadata (`job`, `corr`, `started`, `workflow`, sub-job badge).
   - Both the `TraceCanvas` and the bottom details panel (`Step trace`, `Job I/O`, etc.) are visible and scrollable by default (`split`).
   - Clicking **Expand** gives the details panel full height; clicking **Restore** returns to split; clicking **Collapse** maximizes the canvas while keeping the tab bar visible.
   - Tapping a node on the canvas while collapsed automatically re-opens the panel to `Step trace` for that node.
   - Clicking another tab (`Job I/O`, `Sub-jobs`) while collapsed automatically re-opens the panel.
2. Check **`1440×900`** (desktop `>= 1280px`):
   - Side-by-side layout and full header render identically to before, with no collapse/expand clutter.
