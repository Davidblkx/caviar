# Caviar v1.6 Implementation Plan

This folder contains the self-contained implementation tasks for **v1.6: Conditional `if()` Expressions, Studio Duration Input Helper, and Folders for Types**. Each task file is designed to be handed directly to an implementation agent with exact file paths, DTO shapes, architectural decisions, and verification steps.

## Workflow & Branch Rules

- **Work directly from `main`** (one commit per task or logical milestone, matching v1.4 and v1.5).
- Mark each task checkbox (`☐` → `☑`) in the table below as it completes.
- **Keep Implementation Notes up to date**: If during implementation you intentionally deviate from a task spec (e.g., cleaner helper signature, minor UI polish, extra edge case handled, or test adjustment), record a brief bullet in the **Implementation Notes** section below so everything can be reviewed after all tasks are complete.

## Architectural Decisions Locked In

1. **Conditional `if(cond, then_val, else_val)` Expression Function**:
   - Implemented as built-in `Func::If` (`if(condition, then_value, else_value)`) under the `"check"` category (matching `ExpressionEditorModal`'s existing `CATEGORIES` sidebar).
   - **Short-circuiting**: handled in `eval_expr` / `call()` *before* eager argument evaluation—evaluates `condition` first, then evaluates only the selected branch so untaken branches never fail on missing/null values or type errors (while parse-time syntax validation still checks both branches).
   - **Strict boolean condition**: uses `as_bool(..., "if")`, consistent with `!`, `&&`, `||`, and `switch` (`null` yields `ExprError::NullType`, other non-booleans yield `ExprError::Type`).
   - Zero lexer changes needed: `if` is not a reserved keyword, so `if(...)` parses as `Tok::Func("if")` while bare references (`if.status`, `{ if: 1 }`) keep working.
2. **Time / Duration Input Helper (#13)**:
   - Driven by a reusable optional `unit: Option<NodeFieldUnit>` (`Seconds`) metadata hint on `NodeField` / `NodeFieldDto` (`skip_serializing_if = "Option::is_none"` for full JSON backwards compatibility).
   - Enabled on all second-based fields in Studio: `deduplicate.ttl_secs`, `delay.duration_secs`, `request.timeout_secs`, and per-node Retry policy overrides (`base_delay_secs`, `max_delay_secs`).
   - Smart text input (`DurationInput.tsx`) accepting shorthand (`30s`, `15m`, `24h`, `7d`, `1w`, `1h 30m`, `1.5h`, or plain integer seconds) with a live `= 86,400 s` readout, always storing integer seconds in workflow JSON and preserving the existing `{{ }}` template toggle on node inputs.
   - Fixes unchecked `chrono::TimeDelta::seconds(t)` addition in `deduplicate` to use checked arithmetic matching `delay`.
3. **Folders for Types (#14)**:
   - Nested folders (`type_folders` table + `custom_types.folder_id` in migration `0010_type_folders.sql`), rebuilding `custom_types` with `-- no-transaction` + `PRAGMA foreign_keys = OFF` (matching `0005`) to drop the global `UNIQUE` constraint on `custom_types.name` without clearing `workflows.input_type_id`.
   - All runtime & stored type references remain by `Uuid`; moving/renaming types or folders never breaks workflows or nested types.
   - **Per-folder case-insensitive name uniqueness**: `email/result` and `finance/result` coexist, while two types with the same case-insensitive name in the same folder return `409 Conflict`.
   - **Reparent-on-delete with valid identifier auto-suffixing**: deleting a type folder atomically moves its types and subfolders up to `parent_id` (or root). Colliding subfolders get ` (2)`, ` (3)`, …; colliding types get `_2`, `_3`, … (truncating base if needed to respect `MAX_NAME_LEN = 64` and `[A-Za-z0-9_-]`), moving non-colliding items first.
   - **Folder CRUD + lightweight move**: `/api/v1/type-folders` CRUD + `PATCH /api/v1/types/{id}/folder`, firing SSE `DomainChanged { domain: "types" }` on writes so `["types"]` and `["types", "folders"]` refresh live.
   - **Shared frontend folder components**: generalizes `folderUtils.ts` and `FolderModals.tsx` over `FolderLike` so Workflows and Types share one implementation.
   - **Qualified path disambiguation (`folder/name`)**: root types display as `result`, nested types display as `email/result` across `TypePicker`, `TypeFormDrawer`, `JsonImportDrawer`, `TypeSummary`, `StudioTypesDrawer`, `AwaitInputFieldsEditor`, `SubWorkflowPicker`, `RunInputEditor`, `TransformFieldsEditor`, and `TypedObjectForm`.

## SQLite Migration Allocation

| Migration | Task | Purpose |
|---|---|---|
| `0010_type_folders.sql` | Task 03 | Create `type_folders`, rebuild `custom_types` to drop global `UNIQUE(name)` and add `folder_id` |

## Task Execution Order & Dependencies

| # | Task File | Depends On | Area | Done |
|---|---|---|---|---|
| 01 | [01-conditional-if-expression.md](./01-conditional-if-expression.md) | — | Backend `if(cond, then_val, else_val)` expression function (short-circuiting, strict `as_bool`, catalog, docs, tests) | ☑ |
| 02 | [02-duration-input-helper.md](./02-duration-input-helper.md) | — | `NodeField.unit` (`seconds`), `deduplicate` overflow guard, Studio `DurationInput` for `ttl_secs`/`duration_secs`/`timeout_secs`/Retry (#13) | ☑ |
| 03 | [03-type-folders-backend.md](./03-type-folders-backend.md) | — | Migration `0010`, `type_folders` CRUD, reparent-on-delete (`_2` type suffix), per-folder case-insensitive uniqueness, `PATCH /types/{id}/folder` (#14) | ☑ |
| 04 | [04-type-folders-explorer-ui.md](./04-type-folders-explorer-ui.md) | 03 | Shared `FolderLike` utils/modals, `/types?folder=<id>` breadcrumb explorer, drag-and-drop, global search, `TypeFormDrawer`/`JsonImportDrawer` folder support (#14) | ☑ |
| 05 | [05-type-path-disambiguation-ui.md](./05-type-path-disambiguation-ui.md) | 04 | Qualified `folder/name` display & sorting across `TypePicker`, `TypeSummary`, `StudioTypesDrawer`, `AwaitInputFieldsEditor`, `NodeInspector`, drawers (#14) | ☑ |

## Implementation Notes (deviations from the task files)

*Implementation agents: add a bullet here whenever you adjust a spec detail, add a helper, or discover an edge case during execution so it can be reviewed once v1.6 is complete.*

- **Task 02**: the unit of the second-based inputs is asserted in `catalog_api_test.rs` through `field_dto`. Retry duration inputs are remounted when the override checkbox toggles, so an invalid draft does not linger. A stored value the helper cannot express (e.g. negative) is shown as the raw number.
- **Task 03**:
  - `claim_name` (workflow folders) and the folder error/name helpers of `workflows_api.rs` are shared instead of copied. `MAX_NAME_LEN` in `caviar-core` now comes from `type_folders::MAX_TYPE_NAME_LEN`.
  - `TypeFolderRepo` only has the pool-level methods that are used (no unchecked `create`/`update`).
  - `move_folder` reports an unknown type (404) before an unknown folder (422).
  - A migration test upgrades a populated version 9 database and checks that types and `workflows.input_type_id` survive.
  - Names that only differ by case could coexist before v1.6 (the old constraint was case-sensitive). Such types still load, but saving either one returns 409 until it is renamed or moved.
- **Task 04**:
  - The drag-and-drop logic, breadcrumbs, search badge and folder counts of `WorkflowList.tsx` moved to `web/src/components/FolderExplorer.tsx` and are shared with `/types` instead of copied. `WorkflowList.tsx` behaves as before.
  - Search on `/types` also lists matching folders (as `/workflows` does).
  - `FolderModals.tsx` moved to `web/src/components/` and the workflow imports were updated (no re-exports).
- **Task 05**:
  - `TypeContents` reads the folders itself (no `foldersById` prop).
  - The Studio variable picker hints (`typedBranchesFor`, `expandTypeFields`) show qualified names too.
- **UI verification**: the flows of tasks 02, 04 and 05 were exercised in headless Firefox against a throwaway server. Drag-and-drop was driven with synthetic drag events, not a real pointer. The `AwaitInputFieldsEditor`, `StudioTypesDrawer`, `TransformFieldsEditor` and run-form labels were only type-checked.

## Standard Verification Checklist (Every Task)

Every task must pass before being considered complete:

```bash
# Backend checks (Rust Edition 2024, unsafe_code = "forbid")
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Whenever API DTOs or routes change:
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)

# Frontend checks (whenever web/ files change):
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
