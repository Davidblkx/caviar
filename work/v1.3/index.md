# Caviar v1.3 Implementation Plan

This folder contains the self-contained implementation tasks for **v1.3: Complex Types Ergonomics** (JSON-to-Type import and in-Studio type authoring). Each task file is designed to be handed directly to an implementation agent with exact file paths, DTO shapes, architectural decisions, and verification steps.

## Architectural Decisions Locked In

- **Atomic Batch Creation (`POST /api/v1/types/batch`)**: Importing a nested JSON object often produces multiple interdependent Complex Types (a root type plus 1+ inner structs). Rather than firing sequential `POST /api/v1/types` calls from the browser (which risks partial/orphan writes on failure), a single batch endpoint accepts items tagged with client-generated placeholder `client_id` UUIDs, allocates real server UUIDs, rewrites internal `Struct { type_id }` references, validates names/references/cycles across the combined graph, and commits everything in one SQLite transaction. **No database migration is required.**
- **Pure Client-Side JSON Inference**: JSON-to-type analysis lives in a pure TypeScript module (`web/src/features/types/jsonInfer.ts`) with zero React dependencies. It accepts either a single JSON object or an array of sample objects (merging keys across elements and marking keys absent in some elements as optional), extracts nested structs with suggested PascalCase names, flags ambiguous inferences (`null`, empty arrays, sanitized keys), and supports substituting any inferred inner type with an existing global `CustomType`.
- **In-Studio Type Authoring (No Tab Switching)**: Rather than building a separate split-screen editor, Studio reuses `TypeFormDrawer` and `JsonImportDrawer` through three lightweight entry points:
  1. A shared `TypePicker` component (with `+ New`, `From JSON`, and `Edit` actions) used in `NodeInspector` and `WorkflowSettingsModal`.
  2. A **"Types"** slide-over drawer in the Studio toolbar pinning types used in the current workflow at the top.
  3. **"Create type"** shortcuts directly on JSON outputs in Job History (`JobDetailPage`) and Studio Debug (`DebugPanel`).

## SQLite Migration Allocation

None — v1.3 uses the existing `custom_types` table (`0006_custom_types.sql`).

## Task Execution Order & Dependencies

| # | Task File | Depends On | Area | Done |
|---|---|---|---|---|
| 01 | [01-types-batch-create-api.md](./01-types-batch-create-api.md) | — | Backend `POST /api/v1/types/batch` atomic endpoint, OpenAPI regen & `useBatchCreateCustomTypes` hook | ☑ |
| 02 | [02-json-type-inference-engine.md](./02-json-type-inference-engine.md) | 01 | Pure TypeScript JSON → Complex Type drafts inference & batch payload builder (`jsonInfer.ts`) | ☑ |
| 03 | [03-json-import-drawer-and-types-page.md](./03-json-import-drawer-and-types-page.md) | 01, 02 | `JsonImportDrawer` (paste JSON → review/rename/reuse inner types → save) & Types page button | ☑ |
| 04 | [04-inline-types-in-workflow-studio.md](./04-inline-types-in-workflow-studio.md) | 03 | Reusable `TypePicker` (`+ New`, `From JSON`, `Edit`) in NodeInspector & WorkflowSettingsModal + Studio `Types` drawer | ☑ |
| 05 | [05-create-type-from-output-shortcuts.md](./05-create-type-from-output-shortcuts.md) | 03 | 1-click "Create type" button on node/job JSON outputs in `JobDetailPage` and Studio `DebugPanel` | ☑ |

## Implementation Notes (deviations from the task files)

- **Task 01 — server ids use `Uuid::now_v7()`, not `new_v4()`**: matches `CustomTypeService::create`, so batch-created types sort and look exactly like individually created ones.
- **Task 01 — batch validation is a pure `validate_batch(batch, existing)` function** (next to `validate_custom_type`) rather than inline in the service, so names/references/cycles are unit-tested without a database; atomicity and ordering are covered by the HTTP integration test `batch_creates_nested_types_atomically` in `crates/caviar-server/tests/types_api_test.rs`. An existing-name collision returns the same `a type named `X` already exists` message as single create.
- **Task 01 — `#[serde(flatten)]` kept**: utoipa renders `BatchCreateTypeItem` as `CustomTypeInput & { client_id }`, which is clean in `schema.d.ts`.
- **Task 02 — `newClientId()` instead of bare `crypto.randomUUID()`**: `randomUUID` only exists in secure contexts, and a self-hosted Caviar may be opened over plain HTTP on a LAN; the helper falls back to a v4 UUID built from `crypto.getRandomValues`.
- **Task 02 — extra exported `activeDraftIds(drafts)`**: the set of drafts reachable from the root through non-reused drafts. `buildBatchPayload`, `validateDrafts` and the drawer's "Skipped" state / create count all share it, so what the UI shows as skipped is exactly what the payload drops.
- **Task 02 — `validateDrafts` also checks unknown struct targets and draft-to-draft cycles**, since Task 03 lets users repoint struct fields between drafts; the server would reject these with 422 anyway, but this reports them per card before submitting.
- **Task 02 — all suggested names, including the root's, are de-duplicated** against existing types (`Order` → `Order2`), so re-importing the same output (Task 05) never starts with a name collision. `suggestRootName` does not append `Output` when the hint already ends in `Input`/`Output` (Task 05 passes `${workflow}_input`).
- **Task 02 — `canInferTypeFromValue` was added here** (planned for Task 05) since it shares `isPlainObject` with the root-shape checks.
- **Task 03 — `Drawer` now renders through a portal and registers an overlay layer** (`web/src/components/overlay.ts`, also used by `Modal`): Escape closes only the topmost drawer/modal, `submit` no longer bubbles (through the React tree) into an outer drawer's form, and focus moves into a drawer/modal only when it opens. Before, every overlay listened for Escape globally and re-focused its first input whenever its parent re-rendered with a new inline `onClose` — harmless with one overlay, but it breaks the drawer-over-modal and drawer-over-drawer stacking Task 04 needs (Escape would close the settings modal *and* the type editor; a nested `<form>` would submit its parent).
- **Task 03 — `JsonImportDrawer` waits for the types list before inferring** (shows a spinner), so suggested names are de-duplicated against existing types even when opened from a page that had not loaded them yet (Job History).
- **Task 03 — the review step allows adding fields, and struct fields can point at any other draft or existing type**; "Back to JSON" → "Analyze" keeps edits unless the JSON or root name changed. Skipped inner drafts are shown dimmed rather than hidden.
- **Task 04 — `OutputTypeField` stays as a thin wrapper around `TypePicker`**: it still owns the label, helper text and the `{{template}}` value case (shown as the empty option's label, as before), so the Gemini `output_type_id` sync logic in `NodeInspector` is unchanged. Its wrapper changed from `<label>` to `<div>` because it now holds several controls.
- **Task 04 — `WorkflowSettingsModal` updates `input_type_id` with a functional `setDraft`**, so a type created asynchronously from the picker cannot overwrite draft edits made in the meantime. No z-index change was needed: drawers now portal to `document.body` (Task 03) and paint above the modal.
- **Task 05 — `CreateTypeFromJsonButton` takes `preferParsed`** (with an exported `typeSourceOf` helper): when a node output is an LLM envelope with a non-empty `parsed` object, the button reads **"Create type (parsed)"** and infers from `parsed`. It is on for every *node* output (Debug panel results and failed attempts, Job History node results and failed attempts), off for the job-level `$input` / output.
- **Verification**: besides fmt/clippy/tests and typecheck/lint/build, the flows were exercised in headless Chromium against a throwaway server: Types page import (with reuse pruning a grandchild), Studio Types drawer pinning, `TypePicker` import inside Workflow Settings (auto-selected, unsaved name kept, Escape closes one layer at a time), and Job History "Create type". The Debug panel buttons share the same component but were not clicked through.

## Standard Verification Checklist (Every Task)

Every task must pass before being considered complete:

```bash
# Backend checks (Rust Edition 2024, unsafe_code = "forbid")
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Whenever API DTOs or routes change:
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api

# Frontend checks (whenever web/ files change):
cd web && npm run typecheck && npm run lint && npm run build
```
