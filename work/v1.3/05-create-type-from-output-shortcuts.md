# Task 05: "Create Type from Output" Shortcuts in Job History & Studio Debug

## Dependencies
- Task 03 (`JsonImportDrawer` in `web/src/features/types/JsonImportDrawer.tsx` and `suggestRootName` in `web/src/features/types/jsonInfer.ts`).

## Goal
Let users turn real node or job JSON outputs into Complex Types in one click — directly from **Job History** (`JobDetailPage`) and **Studio Debug** (`DebugPanel`) — without copying and pasting JSON across browser tabs.

---

## Part 1: Shared Helper `canInferTypeFromValue` (`web/src/features/types/jsonInfer.ts`)

Add a tiny exported predicate in `web/src/features/types/jsonInfer.ts`:

```ts
/** True if `value` is a non-empty plain object or a non-empty array of plain objects. */
export function canInferTypeFromValue(value: unknown): boolean {
  if (Array.isArray(value)) {
    return (
      value.length > 0 &&
      value.every(
        (el) => typeof el === "object" && el !== null && !Array.isArray(el),
      )
    );
  }
  return (
    typeof value === "object" &&
    value !== null &&
    Object.keys(value as Record<string, unknown>).length > 0
  );
}
```

Optionally create a small helper button component `CreateTypeFromJsonButton` (in `web/src/features/types/JsonImportDrawer.tsx` or its own small file) to avoid duplicating state/markup across `JobDetailPage` and `DebugPanel`:

```ts
export function CreateTypeFromJsonButton({
  value,
  suggestedName,
  onCreated,
  size = "sm",
}: {
  value: unknown;
  suggestedName?: string;
  onCreated?: (created: CustomType[]) => void;
  size?: "sm" | "md";
})
```
- Returns `null` if `!canInferTypeFromValue(value)`.
- Renders a compact ghost button (e.g. `Braces` / `FileJson` icon + `"Create type"` label, `title="Infer a Complex Type from this JSON"`).
- Clicking opens `<JsonImportDrawer initialJson={JSON.stringify(value, null, 2)} initialRootName={suggestRootName(suggestedName)} onCreated={onCreated} onClose={...} />`.

---

## Part 2: Job History (`web/src/features/jobs/JobDetailPage.tsx`)

Add `<CreateTypeFromJsonButton>` next to the JSON panels in `JobDetailPage.tsx`:
1. **Job Input** (`view.input`, around line 219) — `suggestedName={`${view.workflow_name}_input`}`
2. **Job Output** (`view.output`, around line 223, when `!view.live`) — `suggestedName={`${view.workflow_name}_output`}`
3. **Trace step output** (`s.output`, around line 303) — `suggestedName={s.node_id}`
4. **Selected node result** (`result.value`, around line 320) — `suggestedName={selectedNodeId}`

Place each button neatly on the right side of the section header above `<JsonView>` so it stays unobtrusive and only appears when the JSON value is actually an object / array of objects.

---

## Part 3: Studio Debug Panel (`web/src/features/workflows/components/DebugPanel.tsx`)

In the `"output"` tab of `DebugPanel.tsx` (around lines 413–443):
1. Next to the `"Click any field to copy template:"` controls when `activeInspectId && results[activeInspectId]` is shown:
   - Render `<CreateTypeFromJsonButton value={results[activeInspectId].value} suggestedName={activeInspectId} />`.
   - Also check if `results[activeInspectId].value` has a nested `parsed` object (common on `gemini` / `openrouter` LLM nodes where the envelope is `{ text, parsed, usage, ... }`):
     - If `results[activeInspectId].value` is an object with a non-empty plain object at `.parsed`, offer **"Create type from `parsed`"** (or pass `value.parsed` when `parsed` is a non-empty object, with a clear tooltip) — or simply allow creating from the node's output directly. **Recommended**: if `canInferTypeFromValue(val.parsed)` is true, default to `val.parsed` (or show a button `"Create type (parsed)"`) since for LLM nodes the user almost always wants the schema of `parsed`, not the `{ text, model, usage }` wrapper!
2. For failed attempt partial outputs (`failedOutputs[activeInspectId].output`, around line 440):
   - Render `<CreateTypeFromJsonButton value={failedOutputs[activeInspectId].output} suggestedName={activeInspectId} />` when `canInferTypeFromValue(...)` is true.

---

## Files to Touch
- **Edit**: `web/src/features/types/jsonInfer.ts` (`canInferTypeFromValue`)
- **Edit**: `web/src/features/types/JsonImportDrawer.tsx` (`CreateTypeFromJsonButton`)
- **Edit**: `web/src/features/jobs/JobDetailPage.tsx`
- **Edit**: `web/src/features/workflows/components/DebugPanel.tsx`

## Verification
```bash
cd web && npm run typecheck && npm run lint && npm run build
```
Manual smoke test:
1. Open a completed job in **Jobs** → inspect a node whose output is a JSON object → click **Create type** → verify `JsonImportDrawer` opens straight on Step 2 with the node's fields and nested structs inferred.
2. Open a workflow in **Studio**, run a step in **Debug** mode, inspect its output → click **Create type** → create the type → verify it immediately appears in the node's **Output type** picker without refreshing the page.
