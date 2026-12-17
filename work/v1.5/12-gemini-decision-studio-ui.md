# Task 12: `gemini_decision` Studio Inspector, Variable Hints & Docs

## Dependencies
- **Task 09** (`09-reusable-enum-types.md`) — `TypePicker` with `filterKind="enum"`.
- **Task 11** (`11-gemini-decision-backend.md`) — `gemini_decision` node in catalog.

## Goal
Give `gemini_decision` a first-class, intuitive visual editing experience in Workflow Studio so users can build Yes/No, Pick-from-list (static, Enum type, or dynamic DB list), and Rubric rating questions without hand-writing nested JSON:
1. **`DecisionQuestionsEditor.tsx`**: structured editor inside `NodeInspector.tsx` (wrapped in `StructuredOrRaw` so raw JSON / template mode is always 1 click away).
2. **Dynamic variable hints (`graphUtils.ts`)**: downstream nodes automatically see exact `answers.<question_key>.*` fields and single-question shortcuts (`choice`, `answer`, `probability`, `score`, `confidence`) in `VariablePickerPopover` and CodeMirror autocomplete.
3. **Used Types pinning (`WorkflowStudioPage.tsx`)**: Enum types referenced by `gemini_decision` nodes are pinned at the top of Studio's Types drawer.
4. **Documentation**: `docs/nodes/gemini_decision.md` and `docs/nodes/README.md`.

---

## Part 1: `DecisionQuestionsEditor` (`web/src/features/workflows/components/DecisionQuestionsEditor.tsx`)

Create `web/src/features/workflows/components/DecisionQuestionsEditor.tsx`:

### Data Representation (Matches `gemini_decision` Backend `questions` Map)
Each question entry in `node.data.input.questions` has:
- Key: `question_id` (identifier string, e.g. `is_invoice`, `category`, `urgency`).
- Value object:
  - `type`: `"noul" | "choice" | "score"`
  - `instructions`: `string`
  - For `noul`:
    - optional `criteria?: { true_description?: string; false_description?: string }`
    - optional `threshold?: number` (default `0.5`)
  - For `choice`:
    - One of 3 sources (tracked cleanly in UI by inspecting which field is present!):
      1. **Enum type**: `enum_type_id: string` (rendered with `<TypePicker filterKind="enum" ... />`!)
      2. **Dynamic expression**: `criteria: string` (e.g. `"{{cats.names}}"` or `"{{sql.values}}"`, rendered with `TextEditor` — includes `{} Var` picker + CodeMirror Expand button!)
      3. **Static options**: `criteria: Record<string, string>` (repeatable `Option key` + `Description (optional)` rows, with Add / Delete buttons, validating at least 2 unique keys).
  - For `score`:
    - `criteria: string[]` (ordered list of level descriptions `0 (lowest)` … `N-1 (highest)`, Add / Remove / Up / Down, validating at least 2 levels).

### UX Details
- When `questions` is empty or undefined on a brand-new `gemini_decision` node, show a clean empty state with quick-start buttons: **"+ Yes / No"**, **"+ Pick from list"**, **"+ Rubric score"** (or default to 1 starter question on click).
- Each question card has:
  - Editable **Question ID** (`font-mono text-xs`, validated non-empty & unique across questions in this node).
  - **Type** `<select>`: `Yes / No (noul)` | `Pick from list (choice)` | `Rubric score (score)`.
  - Delete button (`Trash2`, `hover:text-accent-red`).
  - **Instructions** input (`TextEditor` with `scope` so templates like `"Classify this invoice from {{$input.provider}}"` work!).
  - Type-specific controls:
    - **`noul`**: collapsible/compact optional `True description`, `False description`, and `Threshold` (number input `0..1`, placeholder `0.5`).
    - **`choice`**: 3-tab source toggle (`Static options` | `Enum type` | `Expression / list`):
      - Switching source preserves `instructions` and sets the matching field (`criteria` map vs `enum_type_id` vs `criteria` string).
      - In **Enum type** mode: `<TypePicker value={...} filterKind="enum" emptyLabel="Choose an enum type…" onChange={...} />` + compact preview of the selected enum's option count & values.
      - In **Expression / list** mode: `TextEditor` with placeholder `"{{cats.names}}"` and hint `"Accepts a list of strings (e.g. from List categories or SQL query) or a key→description map."`.
      - In **Static options** mode: key/description pairs with "+ Add option".
    - **`score`**: numbered list (`0`, `1`, `2`, …) of level description inputs with Up/Down/Delete and "+ Add level".
- **"+ Add question"** button at the bottom (auto-generates unique key `q1`, `q2`, …).

---

## Part 2: Wire into `NodeInspector.tsx` & `WorkflowStudioPage.tsx`

1. **`web/src/features/workflows/components/NodeInspector.tsx`**:
   - For `entry.key === "gemini_decision" && field.name === "questions"`:
     Render `<StructuredOrRaw ... hint="questions evaluated in one pass">` wrapping `<DecisionQuestionsEditor ... />` (matching the exact pattern of `SwitchCaseEditor` / `TransformFieldsEditor` / `AwaitInputFieldsEditor`!).
   - For `entry.key === "gemini_decision" && field.name === "min_confidence"`:
     Normal float input works cleanly (hint `"0.0 – 1.0; lower confidence routes to the low_confidence branch"`).
2. **`web/src/features/workflows/WorkflowStudioPage.tsx`**:
   - Extend `usedTypeIds` memo to also collect `enum_type_id` from any `gemini_decision` node's `input.questions`:
     ```ts
     if (n.data.node_key === "gemini_decision" && n.data.input.questions && typeof n.data.input.questions === "object") {
       for (const q of Object.values(n.data.input.questions as Record<string, unknown>)) {
         const enumId = q && typeof q === "object" ? (q as Record<string, unknown>).enum_type_id : undefined;
         if (typeof enumId === "string" && enumId) ids.add(enumId);
       }
     }
     ```
   - This ensures Enum types used by `gemini_decision` are pinned at the top of Studio's `StudioTypesDrawer`.

---

## Part 3: Dynamic Variable Picker Hints (`web/src/features/workflows/graphUtils.ts`)

Update `typedBranchesFor` in `web/src/features/workflows/graphUtils.ts` so when `data.node_key === "gemini_decision"`:
- Inspect `data.input.questions` (when it's a plain object) and `hasBatchItems = data.input.items !== undefined && data.input.items !== "" && data.input.items !== null`:
- For both `"ok"` and `"low_confidence"` branches:
  - If `hasBatchItems`: emphasize `results` (`array`), `total` (`int`), `low_confidence_count` (`int`), `lowest_confidence` (`float`), `min_confidence_met` (`bool`), `model`, `usage`.
  - Else (single-item mode):
    - For each `[qKey, qVal]` in `questions`:
      - Add `answers.${qKey}.confidence` (`float`)
      - If `qVal.type === "noul"`: add `answers.${qKey}.answer` (`bool`) and `answers.${qKey}.probability` (`float`)
      - If `qVal.type === "choice"`: add `answers.${qKey}.choice` (`string`) and `answers.${qKey}.probabilities` (`map`)
      - If `qVal.type === "score"`: add `answers.${qKey}.score` (`float`) and `answers.${qKey}.probabilities` (`map`)
    - If `Object.keys(questions).length === 1`:
      - Also surface the matching top-level shortcut fields (`answer` + `probability`, or `choice` + `probabilities`, or `score` + `probabilities`, plus `confidence`) at the top of the branch's outputs so they are the very first suggestions in `VariablePickerPopover`!

---

## Part 4: Documentation (`docs/nodes/gemini_decision.md` & `docs/nodes/README.md`)

1. Create `docs/nodes/gemini_decision.md` documenting:
   - Setup (reuses `nodes.gemini.api_key`, optional `nodes.gemini.default_decision_model` defaulting to `gemini-decision-2`).
   - All 3 question types (`noul`, `choice`, `score`) with JSON examples.
   - How to supply dynamic `choice` criteria from `finance_list_categories` (`{{cats.names}}`), `sql_query` (`{{sql.values}}`), or a reusable Enum type (`enum_type_id`), and how to map the picked category name back to its UUID via `{{get(cats.by_name, classify.choice)}}`.
   - Batch mode (`items`) vs `for_each`.
   - Confidence threshold routing (`min_confidence` → `low_confidence` branch → `await_validation`).
2. Add `gemini_decision` to the I/O & External table in `docs/nodes/README.md`.

---

## Verification Checks

1. TypeScript, ESLint, and production build pass cleanly.
2. Verify in Studio:
   - Adding a `gemini_decision` node shows `ok` (Decided) and `low_confidence` (Low confidence) output handles (plus `on error`).
   - Building a `choice` question with:
     - Static options → writes `{ type: "choice", instructions, criteria: { ... } }`
     - Enum type → `TypePicker` shows only Enum types and "+ New type" opens `TypeFormDrawer` in Enum mode; writes `{ type: "choice", instructions, enum_type_id }`
     - Dynamic expression → writes `{ type: "choice", instructions, criteria: "{{cats.names}}" }`
   - Switching to Raw JSON via `StructuredOrRaw` preserves the exact payload and lets power users edit freely.
   - Downstream node connected to `gemini_decision` sees `{{decision.choice}}` / `{{decision.answers.<q>.choice}}` / `{{decision.confidence}}` in `VariablePickerPopover`!

---

## Files to Touch
- `web/src/features/workflows/components/DecisionQuestionsEditor.tsx` (new)
- `web/src/features/workflows/components/NodeInspector.tsx`
- `web/src/features/workflows/WorkflowStudioPage.tsx`
- `web/src/features/workflows/graphUtils.ts`
- `docs/nodes/gemini_decision.md` (new)
- `docs/nodes/README.md`

## Verification
```bash
(cd web && bun install --frozen-lockfile && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
