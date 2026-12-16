# Task 05: CodeMirror 6 Modal Editor for Expressions, Templates & JSON

## Dependencies
- Task 04 (`GET /api/v1/expressions/functions`, `POST /api/v1/expressions/validate`, `useExpressionFunctions()`).

## Goal
Build a spacious, proper **CodeMirror 6** modal editor for editing expressions, `{{ ... }}` templates, and JSON fields in Workflow Studio, accessible via an Expand button next to the existing `{} Var` button.

Key capabilities:
- **CodeMirror 6 editor** with line numbers, bracket matching, syntax highlighting (JSON + custom lightweight highlighter for `{{ ... }}` templates and Caviar expressions), theme-synced with Caviar's CSS variables (`zed-onedark` & `one-light`).
- **Live syntax validation** via debounced `POST /api/v1/expressions/validate` (plus instant local `JSON.parse` check in JSON mode), shown both as an inline status bar and error message.
- **Side panel** listing:
  - **Variables** (reusing `useVariableGroups(scope)` with live debug value badges & search filter).
  - **Functions** (from `useExpressionFunctions()`, grouped by category, showing signature, description, and example, with search filter).
- **Cursor- & context-aware insertion**: clicking any variable or function inserts it at the exact CodeMirror cursor position:
  - `expression` mode: inserts bare `$foo` or `fn()` (cursor placed inside `(...)`).
  - `template` mode: checks whether the cursor is currently inside an open `{{ ... }}` block; if **inside**, inserts bare `$foo` / `fn()`; if **outside**, inserts `{{$foo}}` / `{{ fn() }}` (cursor inside `(...)`).
  - `json` mode: inserts `"{{$foo}}"` (or `{{$foo}}` without extra quotes if the cursor is already inside a JSON string literal `"..."`).
- **JSON Format button**: prettifies valid JSON (`JSON.stringify(parsed, null, 2)`) inside JSON mode.
- **Save / Cancel buttons**: Cancel discards changes (and closes on Escape via `Modal`'s `useOverlayLayer`); Save applies changes back to the field (allowed with a warning banner for expression/template syntax errors, **blocked/disabled on invalid JSON**).

---

## Part 1: Install Minimal CodeMirror 6 Dependencies (`web/package.json`)

Install the minimal CodeMirror 6 packages in `web/`:

```bash
cd web && npm install \
  @codemirror/state \
  @codemirror/view \
  @codemirror/commands \
  @codemirror/language \
  @codemirror/lang-json \
  @lezer/highlight
```

(No React wrapper package needed — a clean ~60-line React wrapper using `useRef` + `useEffect` around `EditorView` / `EditorState` gives direct access to `view.state.selection` and `view.dispatch` for reliable cursor insertion without stale-closure bugs!)

---

## Part 2: CodeMirror Theme, Languages & Insertion Helpers (`web/src/features/workflows/components/codeEditor/`)

Create a small, clean folder `web/src/features/workflows/components/codeEditor/`:

### 1. `caviarTheme.ts`
- Build an `EditorView.theme(...)` and `HighlightStyle` using Caviar's existing CSS variables from `web/src/themes/tokens.css`:
  - Background: `var(--bg-canvas)`, gutter: `var(--bg-chrome)`, active line: `color-mix(in srgb, var(--bg-elevated) 55%, transparent)` (or `var(--bg-elevated)`), text: `var(--text-primary)`, caret: `var(--text-bright)`, borders: `var(--border-subtle)`.
  - Syntax highlight colors mapped to `--accent-blue` (functions/keys), `--accent-cyan` (variables `$...`, `node.prop`), `--accent-green` (strings), `--accent-amber` (numbers/booleans), `--accent-purple` (operators `&&`, `||`, `??`, `==`, `!`, braces `{{` `}}`), `--text-muted` (punctuation).
  - Font: `var(--font-mono)`, `13px`, `line-height: 1.55`.
- Because it uses CSS variables, switching between `zed-onedark` and `one-light` works automatically with zero reconfiguration.

### 2. `caviarLanguage.ts`
- Implement two lightweight `StreamLanguage.define(...)` modes from `@codemirror/language`:
  - **`caviarExpressionLanguage`**: highlights strings `"..."` (with escapes), numbers, booleans/null (`true`, `false`, `null`), operators (`==`, `!=`, `<=`, `>=`, `<`, `>`, `&&`, `||`, `??`, `!`), function calls (`ident` followed by `(`), and variable/path references (`$...`, `node.path`).
  - **`caviarTemplateLanguage`**: tracks whether the tokenizer is outside or inside `{{ ... }}` (handling nested `{}` and strings `"..."` inside `{{ }}`), highlighting `{{` / `}}` as braces, plain text outside as default text, and tokens inside `{{ ... }}` with the same expression token types!
- For `json` mode, use `json()` from `@codemirror/lang-json`.

### 3. `insertion.ts` (pure TypeScript helpers)
Export pure functions so logic is easy to verify and reason about:
- `isInsideTemplateBraces(doc: string, cursorPos: number): boolean`
  - Scans `doc.slice(0, cursorPos)` tracking `{{`, `}}`, nested `{`/`}`, and string literals `"..."` (mirroring `parse_template` in `crates/caviar-core/src/interpolate.rs`). Returns `true` if `cursorPos` is inside an unclosed `{{`.
- `isInsideJsonString(doc: string, cursorPos: number): boolean`
  - Scans `doc.slice(0, cursorPos)` tracking unescaped `"` toggles. Returns `true` if inside a string literal.
- `computeVarInsertion(doc: string, from: number, to: number, varExpr: string, mode: ExpressionMode): { text: string; cursorOffset: number }`
  - `expression`: `{ text: varExpr, cursorOffset: varExpr.length }`.
  - `template`: if `isInsideTemplateBraces(doc, from)` → bare `varExpr`; else → `{{${varExpr}}}`.
  - `json`: if `isInsideJsonString(doc, from)` → `{{${varExpr}}}`; else → `"{{${varExpr}}}"`.
- `computeFuncInsertion(doc: string, from: number, to: number, funcName: string, mode: ExpressionMode): { text: string; cursorOffset: number }`
  - If user has text selected (`from < to`), wrap the selected text as the first argument (`const selected = doc.slice(from, to)` → `${funcName}(${selected})`)!
  - Otherwise insert `${funcName}()` with `cursorOffset` placed right between `(` and `)`.
  - In `template` mode: if NOT inside `{{ ... }}`, wrap as `{{ ${funcName}() }}` with cursor inside `(...)`.
  - In `json` mode: if inside a JSON string, follow template rule; otherwise wrap as `"{{ ${funcName}() }}"` with cursor inside `(...)`.

### 4. `CodeMirrorEditor.tsx`
- Thin React component exposing an imperative ref handle (`insertText(text: string, cursorOffset: number)`, `focus()`, `getSelection(): { from: number; to: number }`) via `useImperativeHandle` + `forwardRef` (or React 19 `ref` prop).
- Configures extensions: `lineNumbers()`, `highlightActiveLine()`, `highlightActiveLineGutter()`, `bracketMatching()`, `history()`, `keymap.of([...defaultKeymap, ...historyKeymap])`, `EditorView.lineWrapping`, language extension for `mode`, and `caviarTheme`.
- Supports `errorPos?: number | null` (optional red underline decoration or gutter marker when `pos` is returned by validation — keep clean and resilient if `pos` exceeds doc length).
- Supports `Ctrl+Enter` / `Cmd+Enter` shortcut prop (`onSaveShortcut`) to trigger Save quickly.

---

## Part 3: `ExpressionEditorModal.tsx` (`web/src/features/workflows/components/ExpressionEditorModal.tsx`)

Build `ExpressionEditorModal`:

### Props
```ts
export interface ExpressionEditorModalProps {
  title: string;
  subtitle?: string;
  mode: ExpressionMode; // "expression" | "template" | "json"
  expectedJsonKind?: ExpectedJsonKind; // "any" | "array" | "map"
  initialValue: string;
  scope: PickerScope;
  onSave: (value: string) => void;
  onClose: () => void;
}
```

### Layout & Behavior
- Uses existing `Modal` (`web/src/components/ui.tsx`) with `width="max-w-5xl"` (so it participates cleanly in `useOverlayLayer` stack & Escape handling).
- **Header**: shows field name (`title`) + mode badge (`Expression` / `Template` / `JSON` + expected JSON kind if array/map) + optional `subtitle`.
- **Two-column body** (`grid` / `flex`, height `h-[62vh] min-h-[380px]`):
  - **Left (main editor column, flex-1 min-w-0)**:
    - Toolbar row above editor:
      - In `json` mode: **"Format JSON"** button (disabled when JSON is invalid; prettifies with 2-space indent).
      - Mode hint text (e.g., `"Bare expression (no {{ }})"`, `"Text with {{ ... }} placeholders"`, or `"JSON with optional {{ ... }} templates in strings"`).
    - `CodeMirrorEditor` taking remaining vertical height (`min-h-0 flex-1 overflow-hidden rounded border border-subtle`).
    - Validation status strip below editor:
      - Debounced (~300ms) call to `POST /api/v1/expressions/validate` with `{ source: draft, mode, expected_json_kind }`.
      - In `json` mode, ALSO run synchronous `JSON.parse` + array/map shape check immediately so the Format button and Save button react instantaneously without waiting for debounce.
      - Displays:
        - Checking spinner while validating
        - Green `"Valid syntax"` badge when valid
        - Red error banner with the exact error message (and character offset if provided) when invalid.
  - **Right (helper sidebar, `w-72 shrink-0` on desktop, stacked on narrow screens)**:
    - Two tabs using compact buttons: **Variables** | **Functions** (default to **Variables**; in `json` mode still allow switching to **Functions** if someone is writing a template inside a JSON string!).
    - Search filter input at top of sidebar.
    - **Variables tab**: renders groups from `useVariableGroups(scope)` with live debug green dot/badge, type badge, and description tooltip/subtitle. Clicking any variable inserts it at the cursor via `computeVarInsertion` and re-focuses the editor.
    - **Functions tab**: renders functions from `useExpressionFunctions()`, grouped by category (`check`, `string`, `number`, `collection`). Each row shows `signature` (monospace), `description`, and `example` (on hover or small muted line). Clicking inserts via `computeFuncInsertion` and re-focuses the editor.
- **Footer**:
  - Left side: if `mode !== "json"` and there is a syntax error, show a subtle amber note (`"Syntax error — you can still save as draft"`). If `mode === "json"` and invalid, show red note (`"Fix JSON syntax before saving"`).
  - Right side: **Cancel** button and **Save** primary button (`disabled={mode === "json" && !jsonValid}`).

---

## Part 4: Wire Expand Buttons into Studio Editors

Add a compact Expand icon button (`Maximize2` from `lucide-react`, matching the `h-6` height/border style of `VariablePickerPopover` right next to it, `title="Open in full editor"`, `aria-label="Open full editor"`):

1. **`web/src/features/workflows/components/FieldEditors.tsx`**:
   - **`TextEditor`**: Add Expand button next to `VariablePickerPopover`. Opens `ExpressionEditorModal` with `mode="template"`, `title={field.name}`, `subtitle={field.description}`, `initialValue={text}`, `onSave={set}`.
   - **`JsonEditor`**: Add Expand button next to `VariablePickerPopover`. Opens `ExpressionEditorModal` with `mode="json"`, `expectedJsonKind={field.value_type === "array" ? "array" : field.value_type === "map" ? "map" : "any"}`, `title={field.name}`, `initialValue={text}`, `onSave={commit}`.
   - **`ExpressionInput`**: Add optional props `mode?: "template" | "expression"` (default `"template"`) and `editorTitle?: string`. Add Expand button next to `VariablePickerPopover` opening `ExpressionEditorModal` with that `mode`.
2. **`web/src/features/workflows/components/TransformFieldsEditor.tsx`** & **`NodeInspector.tsx`**:
   - Pass `evalExpressions={node.data.input.eval_expressions === true}` from `NodeInspector` to `TransformFieldsEditor`.
   - For each row's `ExpressionInput`, compute `mode`: if `evalExpressions && !asText(val).includes("{{")` → `"expression"`, else `"template"`. Pass `editorTitle={fieldName || "Transform field"}`.
3. **`web/src/features/workflows/components/SwitchCaseEditor.tsx`**:
   - Add Expand button next to `VariablePickerPopover` on each case expression row, opening `ExpressionEditorModal` with `mode="expression"`, `title={c.label || c.key || \`Case ${i + 1}\`}`, `initialValue={c.expr}`, `onSave={(expr) => update(i, { expr })}`.
   - Also upgrade the inline `VariablePickerPopover` in `SwitchCaseEditor` if helpful (or keep existing inline behavior intact).
4. **`web/src/features/workflows/components/AwaitInputFieldsEditor.tsx`**:
   - Already uses `ExpressionInput`, so it gets the Expand button automatically! Pass a clean `editorTitle` if helpful.

---

## Edge Cases to Handle Carefully
- **Focus & `onMouseDown={(e) => e.preventDefault()}`**: Sidebar variable/function buttons should not steal/lose the CodeMirror selection before reading `from`/`to`; reading `view.state.selection.main` works even if focus moved, and calling `view.focus()` right after `view.dispatch(...)` returns focus to the editor immediately.
- **Controlled `JsonEditor` state**: When `ExpressionEditorModal` saves formatted/edited JSON in `JsonEditor`, make sure both local `text` state and parent `onChange(parsed)` update via `commit(next)`.
- **Theme compatibility**: Verify both `zed-onedark` and `one-light` look readable (no hardcoded white/black text or unreadable selection highlights).
- **Modal stacking**: Because `ExpressionEditorModal` uses `Modal` (which registers with `useOverlayLayer`), pressing Escape closes only the editor modal and does not interfere with Studio shortcuts.

---

## Files to Touch
- `web/package.json` & `web/package-lock.json`
- `web/src/features/workflows/components/codeEditor/caviarTheme.ts` (new)
- `web/src/features/workflows/components/codeEditor/caviarLanguage.ts` (new)
- `web/src/features/workflows/components/codeEditor/insertion.ts` (new)
- `web/src/features/workflows/components/codeEditor/CodeMirrorEditor.tsx` (new)
- `web/src/features/workflows/components/ExpressionEditorModal.tsx` (new)
- `web/src/features/workflows/components/FieldEditors.tsx`
- `web/src/features/workflows/components/TransformFieldsEditor.tsx`
- `web/src/features/workflows/components/SwitchCaseEditor.tsx`
- `web/src/features/workflows/components/NodeInspector.tsx`

## Verification
```bash
cd web && npm run typecheck && npm run lint && npm run build
```
Also verify pure `insertion.ts` edge cases (cursor inside vs outside `{{ }}`, cursor inside vs outside JSON quotes, function insertion wrapping selection vs empty cursor).
