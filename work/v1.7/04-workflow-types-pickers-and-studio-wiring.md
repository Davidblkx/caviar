# Task 04: Workflow-Scoped Types — Grouped Pickers & Full Studio / Run Wiring (#15)

## Dependencies
- **Task 03** (`03-workflow-types-studio-drawer-and-forms.md`) — provides `useCustomTypes(workflowId)`, `useTypesById(workflowId)`, and `workflowId` props on `TypeFormDrawer` and `JsonImportDrawer`.

## Goal
Wire `workflowId` into every type picker, node editor, variable picker, and run-input form across Workflow Studio and Run modals so workflow-local types work seamlessly everywhere a type is selected or inspected:
1. **Grouped `TypePicker.tsx`**:
   - Accept optional `workflowId?: string`.
   - Load `useCustomTypes(workflowId)` and `useTypesById(workflowId)`.
   - When the workflow has local types of the matching kind, render two `<optgroup>` groups inside `<select>`: **`This workflow`** (local types, sorted by name) and **`Global`** (global types, sorted by qualified `folder/name`).
   - Pass `workflowId` (defaulting to workflow-local) into inline `TypeFormDrawer` and `JsonImportDrawer`.
2. **Thread `workflowId` throughout Workflow Studio**:
   - `WorkflowStudioPage.tsx`: load `useTypesById(workflow.id)` into `StudioContext` (so `VariablePickerPopover` expands local node output types & local workflow `input_type_id`!), and pass `workflowId={workflow.id}` to `WorkflowSettingsModal`.
   - `WorkflowSettingsModal.tsx`: pass `workflowId` to `TypePicker` for `input_type_id`.
   - `NodeInspector.tsx`: load `useCustomTypes(workflowId)` / `useTypesById(workflowId)`, pass `workflowId` to `TypePicker` (node `output_type_id` & `gemini.output_type_id`) and `DecisionQuestionsEditor`, and update `SubWorkflowPicker` to display `w.input_type_name` (from `WorkflowSummaryDto`) so sub-workflows with local input types still show their expected input type cleanly!
   - `DecisionQuestionsEditor.tsx`: thread `workflowId` into enum `TypePicker`.
   - `AwaitInputFieldsEditor.tsx`: render grouped `<optgroup label="This workflow">` and `<optgroup label="Global">` when local struct types exist.
3. **Run-input forms (`RunInputEditor.tsx`, `ManualRunModal.tsx`, `DebugRunModal.tsx`)**:
   - Thread `workflowId` into `useRunInput(inputTypeId, workflowId)` so manual runs and debug runs render typed forms for workflows with a workflow-local `input_type_id` (including nested local structs/enums!).
4. **Visual polish (`typeModel.ts`, `TypeSummary.tsx`)**:
   - Add a tiny helper `isLocalType(t)` / subtle `"Local"` tag if helpful in `TypeFormDrawer` / `TypeSummary` when a local type and a global root type share the same name.

---

## Part 1: Grouped `TypePicker.tsx`

Update `web/src/features/types/TypePicker.tsx`:
1. Add optional prop `workflowId?: string` to `TypePickerProps`.
2. Replace `useCustomTypes()` / `useTypesById()` with `useCustomTypes(workflowId)` / `useTypesById(workflowId)`.
3. Split filtered types into `local` (`t.workflow_id === workflowId`, sorted by `t.name.localeCompare`) and `global` (`!t.workflow_id`, sorted by `sortTypesByPath(..., foldersById)`).
4. Inside `<select>`:
   - Always render `<option value="">{emptyLabel}</option>` and `{missing && <option value={value ?? ""}>Deleted type</option>}`.
   - If `local.length > 0`:
     ```tsx
     <optgroup label="This workflow">
       {local.map((t) => (
         <option key={t.id} value={t.id}>
           {t.name}
         </option>
       ))}
     </optgroup>
     {global.length > 0 && (
       <optgroup label="Global">
         {global.map((t) => (
           <option key={t.id} value={t.id}>
             {typeQualifiedName(t, foldersById)}
           </option>
         ))}
       </optgroup>
     )}
     ```
   - Else (no local types): render `global` options directly (identical to today!).
5. Pass `workflowId={workflowId}` into `<TypeFormDrawer>` (when creating `"new"`, defaults to `"local"` when `workflowId` is set) and `<JsonImportDrawer>`.
6. For edit button tooltip / toast: show `t.workflow_id ? `${t.name} (this workflow)` : typeQualifiedName(t, foldersById)` or `typeQualifiedName(t, foldersById)`.

---

## Part 2: Thread `workflowId` Across Workflow Studio

### 1. `web/src/features/workflows/WorkflowStudioPage.tsx`
- Update `const typesById = useTypesById();` (around line 253) → `const typesById = useTypesById(workflow.id);`.
  - This automatically feeds the workflow's local types into `StudioContext` (`VariablePickerPopover`, `typedBranchesFor`, `expandTypeFields`, and node output badges!).
- Pass `workflowId={workflow.id}` to `<WorkflowSettingsModal>` (around line 664).

### 2. `web/src/features/workflows/components/WorkflowSettingsModal.tsx`
- Add `workflowId: string` to props.
- Pass `workflowId={workflowId}` to `<TypePicker>` (for `input_type_id`).
- Update hint text if needed (e.g. allows selecting either a local or global struct type).

### 3. `web/src/features/workflows/components/NodeInspector.tsx`
- Update `useCustomTypes()` / `useTypesById()` (around lines 47-48) → `useCustomTypes(workflowId)` / `useTypesById(workflowId)`.
- Pass `workflowId={workflowId}` into:
  - `OutputTypeField` → `<TypePicker workflowId={workflowId} ... />` (covers both generic node `output_type_id` and `gemini.output_type_id`).
  - `<DecisionQuestionsEditor workflowId={workflowId} ... />`.
- Update `SubWorkflowPicker`:
  - `WorkflowSummary` now includes `input_type_name?: string | null` from Task 02!
  - Use `w.input_type_name ?? typeLabel(w.input_type_id)` so even if a target sub-workflow uses a local input type (which is not in the caller workflow's `typesById`), `SubWorkflowPicker` still shows `SubFlow (LocalInput)` and `Expects input type: LocalInput` cleanly!

### 4. `web/src/features/workflows/components/DecisionQuestionsEditor.tsx`
- Add optional `workflowId?: string` prop to `DecisionQuestionsEditor` → `QuestionCard` → `ChoiceSettings`.
- In `ChoiceSettings`: use `useTypesById(workflowId)` and pass `workflowId={workflowId}` to `<TypePicker filterKind="enum" ... />`.

### 5. `web/src/features/workflows/components/AwaitInputFieldsEditor.tsx`
- Split `types.filter((t) => t.kind === "struct")` into `local` (`t.workflow_id != null`) and `global` (`!t.workflow_id`).
- When `local.length > 0`, render `<optgroup label="This workflow">` and `<optgroup label="Global">` inside the "Bind type" `<select>` (matching `TypePicker`!).

### 6. `web/src/features/types/TypeFormDrawer.tsx` (`KindOptions`)
- When editing/creating a workflow-local type (`effectiveScope === "local"`), group `choices.struct` and `choices.enum_ref` into `<optgroup label="This workflow">` and `<optgroup label="Global">` if any local choices exist, so nesting a local `Result` vs a global `Result` is unmistakable.

---

## Part 3: Run Input Forms (`RunInputEditor.tsx`, `ManualRunModal.tsx`, `DebugRunModal.tsx`)

### 1. `web/src/features/types/RunInputEditor.tsx`
- Update `useRunInput`:
  ```ts
  export function useRunInput(
    inputTypeId: string | null | undefined,
    workflowId?: string,
    // ... existing trailing params unchanged
  )
  ```
- Inside `useRunInput`, call `useCustomTypes(workflowId)` and `useTypesById(workflowId)` instead of global-only `useCustomTypes()`.
- Verify `TypedObjectForm` inside `RunInputEditor` receives the workflow-scoped `typesById` (it already receives `typesById` from `useRunInput`!).

### 2. `web/src/features/workflows/components/ManualRunModal.tsx` & `DebugRunModal.tsx`
- Pass `workflowId` into `useRunInput(inputTypeId, workflowId, ...)` in both modals (both already have `workflowId` in props!).

---

## Verification Checks

1. Verify TypeScript types, ESLint, and production build pass cleanly.
2. Check all end-to-end flows:
   - Create a local struct `ExtractResult` and local enum `Priority` in Workflow A.
   - Select `ExtractResult` as `gemini.output_type_id` via `TypePicker` → shows under `This workflow` optgroup; downstream `VariablePickerPopover` expands `gemini.parsed.<fields>` accurately.
   - Select `Priority` in `gemini_decision` `ChoiceSettings` → shows under `This workflow` optgroup.
   - Bind `ExtractResult` in `AwaitInputFieldsEditor` → shows under `This workflow` optgroup.
   - Create a local struct `RunParams` and set it as Workflow A's `input_type_id` in `WorkflowSettingsModal` → open **Run** (`ManualRunModal`) and **Debug** (`DebugRunModal`) → typed form renders all fields of `RunParams`!
   - Open Workflow B → Workflow A's local types do NOT appear in Workflow B's `StudioTypesDrawer`, `TypePicker`, or `AwaitInputFieldsEditor`, while `SubWorkflowPicker` targeting Workflow A still displays `Workflow A (RunParams)`.

---

## Files to Touch
- `web/src/features/types/TypePicker.tsx`
- `web/src/features/types/TypeFormDrawer.tsx`
- `web/src/features/workflows/WorkflowStudioPage.tsx`
- `web/src/features/workflows/components/WorkflowSettingsModal.tsx`
- `web/src/features/workflows/components/NodeInspector.tsx`
- `web/src/features/workflows/components/DecisionQuestionsEditor.tsx`
- `web/src/features/workflows/components/AwaitInputFieldsEditor.tsx`
- `web/src/features/types/RunInputEditor.tsx`
- `web/src/features/workflows/components/ManualRunModal.tsx`
- `web/src/features/workflows/components/DebugRunModal.tsx`

## Verification
```bash
(cd web && bun install --frozen-lockfile && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
