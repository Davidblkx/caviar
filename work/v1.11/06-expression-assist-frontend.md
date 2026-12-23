# Task 06: Expression Assistant — Settings Editor & Studio Full Input Editor AI Tab (#31)

## Dependencies
- **Task 05** (requires `/api/v1/expressions/assist/models`, `/api/v1/expressions/assist`, `studio.assistant.models`, and regenerated `web/src/api/schema.d.ts`).

## Goal
Expose the expression assistant in Workflow Studio's full input editor (`ExpressionEditorModal`) as a 3rd **"AI"** tab alongside **Variables** and **Functions**, with a model dropdown (defaulting to the server's resolved default), multi-turn conversation for follow-up refinements, syntax-valid indicator, and one-click **Replace editor** / **Insert at cursor** actions — plus a multi-line textarea in Settings for `studio.assistant.models`.

---

## Detailed Changes

### 1. API Types & Query Hook (`web/src/api/`)

1. **`web/src/api/types.ts`**:
   - Export convenient aliases from `S` (`components["schemas"]`):
     - `AssistModelOption = S["AssistModelOptionDto"]`
     - `AssistModelsResponse = S["AssistModelsResponse"]`
     - `AssistChatMessage = S["AssistChatMessageDto"]`
     - `AssistExpressionRequest = S["AssistExpressionRequest"]`
     - `AssistExpressionResponse = S["AssistExpressionResponse"]`
2. **`web/src/api/queries.ts`**:
   - Add `useAssistModels()` query hook calling `GET /api/v1/expressions/assist/models` (with reasonable `staleTime`, e.g. `30_000`).
   - Also ensure saving settings in `web/src/pages/SettingsPage.tsx` invalidates `["expressions", "assist", "models"]` so adding API keys or models takes effect immediately without refreshing.

### 2. Multi-line Model List Editor in Settings (`web/src/features/settings/ConfigSectionTab.tsx`)

1. In `PlainField`, when `field.path === "studio.assistant.models"` (a `string` config field):
   - Render a `<textarea>` instead of `<input type="text">` (`rows={4}`, monospace font, `className={inputCls("min-h-[88px] resize-y py-1.5 font-mono text-[12px]")}`, `placeholder={"gemini/gemini-2.5-flash\nopenrouter/anthropic/claude-sonnet-4"}`).
   - Everything else (dirty dot, revert button, save, validation) works automatically via `ConfigSectionTab`'s existing `onChange(e.target.value)`.

### 3. AI Assistant Tab in `ExpressionEditorModal` (`web/src/features/workflows/components/`)

1. **Create `web/src/features/workflows/components/ExpressionAssistPanel.tsx`** (keeps `ExpressionEditorModal.tsx` clean and readable):
   - Props:
     - `mode: ExpressionMode`
     - `expectedJsonKind: ExpectedJsonKind`
     - `fieldName: string`
     - `fieldDescription?: string`
     - `currentValue: string`
     - `scope: PickerScope`
     - `groups: { title: string; vars: { expr: string; type: string; description: string; live?: boolean }[] }[]`
     - `onReplace: (text: string) => void`
     - `onInsert: (text: string) => void`
   - **Model dropdown**:
     - Fetches `useAssistModels()`.
     - Reads/persists the user's last picked model in `localStorage` under `"caviar.expressionAssist.model"`.
     - Resolves active model: saved choice if still present in `data.models`, else `data.default_model ?? data.models[0]?.id ?? ""`.
     - If `!data.models.length`: render an empty/setup state explaining that no Gemini or OpenRouter API key is configured, with a `<Link to="/settings">` to configure keys/models.
     - Otherwise render a compact `<select>` with all available `data.models` (grouped or clearly labeled like `gemini/gemini-2.5-flash`, `openrouter/...`) plus a small **Clear chat** button when messages exist.
   - **Multi-turn conversation state**:
     - Store turns locally per modal session:
       ```ts
       interface AssistTurn {
         role: "user" | "assistant";
         prompt?: string; // for user turns
         result?: AssistExpressionResponse; // for assistant turns
         error?: string; // if request failed
       }
       ```
     - Sending a prompt:
       - Builds `messages: AssistChatMessage[]` from prior turns (user turns use `prompt`; assistant turns serialize a concise summary containing the previous `expression` and `explanation` so follow-ups like `"also filter out null ids"` have full context!).
       - Builds a compact workflow snapshot from `scope.nodes` and `scope.edges` (`{ nodes: scope.nodes.map(n => ({ id: n.id, node_key: n.data.node_key, label: n.data.label, output_type_id: n.data.output_type_id, input: n.data.input })), edges: scope.edges.map(e => ({ source: e.source, sourceHandle: e.sourceHandle, target: e.target })) }`), and looks up `activeNode = scope.nodes.find(n => n.id === scope.nodeId)` for `node_key`.
       - Maps `groups` to `AssistVariableGroupDto[]` (`{ title, vars: g.vars.map(v => ({ expr: v.expr, value_type: v.type, description: v.description, live: !!v.live })) }`).
       - Calls `api.POST("/api/v1/expressions/assist", { body: { model, mode, expected_json_kind: expectedJsonKind, node_id: scope.nodeId, node_key: activeNode?.data.node_key, field_name: fieldName, field_description: fieldDescription, current_value: currentValue, messages, variables, workflow } })`.
       - Disables input & submit while pending (`Loader2` spinner with `"Generating…"`).
     - Rendering assistant replies:
       - Show the proposed `result.expression` in a scrollable monospace `<pre>` block.
       - Show a status badge:
         - Green `CheckCircle2` `"Valid"` (or `"Valid (repaired)"` if `result.repaired`).
         - Amber/Red `AlertTriangle` with `result.validation_error` if `!result.valid`.
       - Show `result.explanation` in small muted prose underneath.
       - Action buttons on every assistant turn:
         - **Replace editor** (primary small button): calls `onReplace(result.expression)` (replaces entire CodeMirror document via `editor.current?.setText(...)`).
         - **Insert** (ghost small button): calls `onInsert(result.expression)` (inserts at current cursor position via `editor.current?.insertText(...)`).
     - Prompt input at the bottom of the panel:
       - Compact auto-focused `<textarea rows={2}>` with placeholder (e.g. `"Describe the expression you need… (Enter to send, Shift+Enter for newline)"`).
       - `Enter` (without Shift) submits; `Shift+Enter` inserts newline.
       - Note: keep `onKeyDown` stopping propagation if needed so modal shortcuts don't conflict while typing.

2. **Wire into `web/src/features/workflows/components/ExpressionEditorModal.tsx`**:
   - Widen the right-hand `InsertPanel` slightly on desktop (e.g. `w-80` or `w-96` when the `"ai"` tab is active, `w-72` on `variables`/`functions`, smooth or clean transition) so proposed expressions and chat messages have comfortable reading width!
   - Add `{ id: "ai", label: <><Sparkles className="size-3" /> AI</> }` as the 3rd tab in `InsertPanel` (tab state `"variables" | "functions" | "ai"`).
   - Pass `mode`, `expectedJsonKind`, `fieldName={title}`, `fieldDescription={subtitle}`, `currentValue={draft}`, `scope`, `groups`, `onReplace={(text) => editor.current?.setText(text)}`, and `onInsert={(text) => editor.current?.insertText(text)}` down to `ExpressionAssistPanel`.
   - Hide the filter `<input>` when `tab === "ai"` (since the AI tab has its own model selector and prompt input).

### 4. Documentation

- Update `docs/templates-and-expressions.md` (Section 5 or a new short Section 6) with a brief note explaining the **AI** tab in the full expression editor and how to configure additional models in **Settings → Studio** (`studio.assistant.models`).

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / UI checks:
1. Open **Settings → Studio** → add a couple of models (`gemini/gemini-2.5-flash`, `openrouter/google/gemini-2.5-flash`) to **Expression assistant models** and save.
2. Open any node input in **Workflow Studio** in full editor mode (`ExpressionEditorModal`) → click the **AI** tab:
   - Verify the model dropdown defaults to Gemini (or falls back to OpenRouter when Gemini key is blank).
   - Enter a natural-language prompt (e.g., `"map $download_files keeping only items in $selected_files as { key: 'file', file_id: id }"`) → verify a syntax-checked expression + explanation appears.
   - Send a follow-up refinement → verify multi-turn context is preserved.
   - Click **Replace editor** and **Insert** → verify CodeMirror updates and live syntax validation shows **Valid syntax**.
3. Test with no API keys configured → verify clean guidance with a link to `/settings`.
