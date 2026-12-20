# Caviar v1.8 Implementation Plan

This folder contains the self-contained implementation tasks for **v1.8**. Each task file is designed to be handed directly to an implementation agent with exact file paths, component APIs, architectural decisions, and verification steps.

## Workflow & Branch Rules

- **Work directly from `main`** (one commit per task or logical milestone, matching v1.4–v1.7).
- Mark each task checkbox (`☐` → `☑`) in the table below as it completes.
- **Keep Implementation Notes up to date**: If during implementation you intentionally deviate from a task spec (e.g., cleaner helper signature, minor UI polish, extra edge case handled, or test adjustment), record a brief bullet in the **Implementation Notes** section below so everything can be reviewed after all tasks are complete.

## Architectural Decisions Locked In

1. **Frictionless Type Editing in Workflow Studio (#1)**:
   - **Frontend-only** (no backend/API/migration changes required; reuses `GET/POST/PUT /api/v1/types`).
   - **Non-modal Docked Type Pane (Task 01)**:
     - Extract the reusable form logic/body from `TypeFormDrawer.tsx` (`TypeFormBody`) so `TypeFormDrawer` (used on `/types`, modals, etc.) remains a thin `Drawer` wrapper while Workflow Studio renders the same form inside a non-modal **`DockedTypePane`**.
     - **Responsive layout**:
       - On wide screens (`wide`, `>= 1280px`), `DockedTypePane` docks **side-by-side** to the left of `NodeInspector` (`Canvas | DockedTypePane | NodeInspector`), so prompts/decision questions and the full type editor are visible and editable simultaneously.
       - On narrower screens (`< 1280px`), the right-hand `aside` switches to a compact **`Node | Type`** tab bar so the user can toggle instantly without losing form state.
     - **Nested-type breadcrumbs**: Inside `DockedTypePane`, struct/enum references (`KindOptions` for `struct`, `enum_ref`, and `array` of `struct`/`enum_ref`) show a small edit/open button that pushes the referenced type onto a breadcrumb stack (e.g. `Invoice › LineItem`), letting users jump into nested types and back without leaving the pane.
     - **Studio routing**: In Workflow Studio, `TypePicker` (Edit / New) and `StudioTypesDrawer` (clicking a type / Edit / New) open in `DockedTypePane` via an optional callback (`onOpenTypeEditor`) on `StudioContext` (closing `StudioTypesDrawer` when switching into the docked pane so the canvas and `NodeInspector` stay visible). Outside Studio (`/types`, `WorkflowSettingsModal`, etc.), `TypePicker` keeps its existing `TypeFormDrawer` modal behavior.
     - **Keyboard shortcut**: `Alt+T` toggles focus/tab between the `NodeInspector` and `DockedTypePane` (or opens the selected node's primary bound type in `DockedTypePane` when none is open).
   - **Inline Description Quick-Edit in `NodeInspector` (Task 02)**:
     - Add `InlineTypeFieldsEditor` directly beneath `TypePicker` in `NodeInspector`'s `OutputTypeField` (for struct output types) and in `DecisionQuestionsEditor`'s `ChoiceSettings` (for `enum_type_id` enum types).
     - Collapsible compact list of fields (for structs) or options (for enums) where each item's **description/comment** is editable inline and **auto-saves on blur** via `useUpdateCustomType` (with a brief inline `Saved` indicator or error message on failure; unchanged values do not fire a request).
     - For **Global** types (`!type.workflow_id`), inline editing is allowed with a subtle **`Global · shared`** warning badge so the user knows edits affect every workflow using that type.
     - Includes a quick **"Edit type"** button in the header to open the full `DockedTypePane` (for renaming, adding/reordering fields, changing types, or viewing JSON Schema preview).

2. **Proton Mail Reader Built-In Deduplication & Cache Management (#2)**:
   - **No DB migration needed**: reuses `dedup_keys` with shared scope prefix `proton_reader:{workflow_id}` (`PROTON_READER_DEDUP_PREFIX`).
   - **`proton_mail_reader` node (`skip_seen`, default `false`)**:
     - When enabled and `!ctx.bypass_dedup()`, prunes expired entries for that scope, computes an automatic TTL of `max(lookback_hours × 2, 30 days)`, and filters out already-seen messages using `message_id` (falling back to `{uid_validity}:{uid}`).
     - Stores compact `{ folder, subject, from, date }` in `metadata_json` and adds `skipped_count` to both `ok` and `empty` branch outputs (routing to `empty` if every matching message was already seen).
     - Respects `ctx.bypass_dedup()` in Studio debug sessions and cleans up `proton_reader:{workflow_id}` when a workflow is deleted.
   - **REST API & Settings UI**:
     - `GET /api/v1/dedup/scopes?prefix=` returns active (non-expired) per-scope counts & latest timestamp; `DELETE /api/v1/dedup/{scope}` clears an entire scope.
     - **Settings → Proton Bridge** shows a **"Seen emails cache"** card listing each workflow's cached count with **Inspect** (deep-links to **Settings → Deduplication** filtered to that scope) and **Clear cache** buttons; **Settings → Deduplication** also gains a **Clear scope** action when filtered.

3. **Proton Mail Folder Preset Picker (#3)**:
   - `proton_mail_reader` echoes the resolved `folder` in its output (`{ folder, uid_validity, messages, count, skipped_count }`) so downstream `proton_mail_download` nodes can bind `{{reader.folder}}`.
   - `NodeInspector` renders a `StructuredOrRaw` dropdown for `folder` on both `proton_mail_reader` and `proton_mail_download` with Proton Bridge's standard folders (`INBOX` default, `All Mail`, `Archive`, `Sent`, `Starred`, `Drafts`, `Spam`, `Trash`) plus `Custom folder / label…` (revealing an `ExpressionInput` for `Folders/...`, `Labels/...`, or templates).

4. **Multi-Tab Workflow Studio (#4)**:
   - **Frontend-only** (`WorkflowsPage.tsx` tab host + `WorkflowTabBar.tsx` + `WorkflowStudioPage.tsx` active-tab gating).
   - **IDE-style mounted tabs**: Open workflow tabs stay mounted inside `WorkflowsPage` (inactive tabs hidden via `invisible pointer-events-none absolute inset-0` so React Flow preserves viewport/pan/zoom without `display: none` resize glitches), keeping unsaved drafts alive when switching tabs.
   - **Pinned `Workflows` list tab + `+` button**: Switching back to the workflow list keeps open workflow tabs alive; tab IDs persist in `sessionStorage` (`caviar.studio.openTabs`) with a soft cap of 10 tabs (evicting the oldest clean inactive tab, never a dirty tab).
   - **Navigation & shortcuts**: `SubWorkflowPicker`'s *"Open sub-workflow"* opens in a Studio tab in the same window (middle-click still opens a browser tab); a lightweight `NavigationGuardContext` in `AppShell` prompts before leaving `/workflows/*` when any tab is dirty; `Alt+]` / `Alt+[` cycle tabs and `Alt+W` closes the active tab.

## Task Execution Order & Dependencies

| # | Task File | Depends On | Area | Done |
|---|---|---|---|---|
| 01 | [01-studio-docked-type-pane.md](./01-studio-docked-type-pane.md) | — | Extract `TypeFormBody`, build non-modal `DockedTypePane` with nested-type breadcrumbs, side-by-side / tabbed Studio layout & `StudioTypesDrawer`/`TypePicker` routing (#1) | ☑ |
| 02 | [02-inline-type-description-editor.md](./02-inline-type-description-editor.md) | 01 | `InlineTypeFieldsEditor` (auto-save on blur, global shared badge) embedded in `NodeInspector` `OutputTypeField` and `DecisionQuestionsEditor` `ChoiceSettings` (#1) | ☑ |
| 03 | [03-proton-reader-dedup-backend.md](./03-proton-reader-dedup-backend.md) | — | `DedupRepo` scope summary/prune/clear, `proton_mail_reader` `skip_seen` + auto-TTL + `skipped_count` + `bypass_dedup`, workflow delete cleanup, `/api/v1/dedup/scopes` & `DELETE /api/v1/dedup/{scope}`, docs & tests (#2) | ☑ |
| 04 | [04-proton-cache-settings-ui.md](./04-proton-cache-settings-ui.md) | 03 | Settings → Proton Bridge per-workflow "Seen emails cache" card (Inspect + Clear cache) and Deduplication tab `?scope=` deep-link + Clear scope button (#2) | ☑ |
| 05 | [05-proton-folder-picker-ui.md](./05-proton-folder-picker-ui.md) | — | Proton Bridge folder preset dropdown (`INBOX` default, `All Mail`, `Archive`, …, + custom/expression input) in `NodeInspector` for `proton_mail_reader` and `proton_mail_download` (#3) | ☑ |
| 06 | [06-studio-multi-tab-architecture.md](./06-studio-multi-tab-architecture.md) | 01 | Multi-instance `WorkflowStudioPage` (active-tab shortcut gating, dirty/title callbacks), `WorkflowTabBar` (pinned Workflows tab + dirty dots + `+`), and `WorkflowsPage` tab host with `sessionStorage` & 10-tab soft cap (#4) | ☑ |
| 07 | [07-studio-tabs-navigation-and-shortcuts.md](./07-studio-tabs-navigation-and-shortcuts.md) | 06 | Sub-workflow in-app tab opening (`SubWorkflowPicker`), `AppShell` `NavigationGuardContext` dirty-leave prompt, and `Alt+]`/`Alt+[`/`Alt+W` tab shortcuts (#4) | ☑ |

## Implementation Notes (deviations from the task files)

*Implementation agents: add a bullet here whenever you adjust a spec detail, add a helper, or discover an edge case during execution so it can be reviewed once v1.8 is complete.*

**Task 01**
- The form is a `useTypeForm` hook shared by `TypeFormDrawer` and `TypeFormBody`, since a `<form>` cannot nest in `Drawer`'s. No `formId`/`showFooter` props.
- The pane takes `onStack` and a lifted `dirty` instead of `onPush`/`onPopTo`/`onReplaceTop`, so Studio can also ask before another type replaces one with unsaved edits.
- Saving does not remount the form (focus and scroll stay). A type changed elsewhere, e.g. by the inline editor, refreshes a clean pane; a pane with edits keeps them and shows a warning with a reload link.
- `onCreated` selects the new type through the picker's latest `onChange`, so it does not undo prompt edits made while the pane was open. If the node was deselected meanwhile, the type is created but not selected.
- Between 1280 and 1600 px, opening a type closes the node palette to leave room for the canvas (the toolbar button reopens it).
- Saved types go straight into the query cache, so pickers do not flash "Deleted type".

**Task 02**
- Saves run one at a time, each from the latest saved version. Text being typed is only sent on blur. Selecting another node or collapsing the list also saves. A failed save keeps the text and offers Retry.

**Task 03**
- All emails of a run are recorded in one transaction (`DedupRepo::insert_new`) instead of `check_and_insert` per message: an error half-way cannot leave unprocessed emails marked as seen.
- If clearing the cache fails after a workflow was deleted, it is logged and the delete still succeeds.
- A scope named exactly `scopes` cannot be cleared through the API (`/dedup/scopes` is the list route).

**Tasks 04–05**
- The cache card is its own component, `SeenEmailsCard.tsx`.

**Tasks 06–07**
- `WorkflowStudioPage` only runs inside the tab host, so its props are required; there is no `inTabHost` and no URL fallback.
- `invisible pointer-events-none` is not enough to hide a tab: React Flow sets both inline on its nodes. Hidden tabs also get `inert` and `opacity-0`, and their Delete key is turned off (React Flow listens on the document).
- Tabs restored from the session mount when first shown, not all at once.
- Each tab keeps its own copy of the workflow, so a failed refetch or an action in the list cannot drop its draft. Moving or (de)activating an open workflow from the list is followed by its tab, and the next save keeps it. Other changes made elsewhere reload a clean tab.
- Unsaved edits in the docked type pane count as unsaved changes of the tab.
- The guard is a module (`lib/navigationGuard.ts`) rather than a context, because toast links, which are outside `AppShell`, use it too. The browser's Back button cannot be guarded with `BrowserRouter`.
- The Workflows tab returns to the folder the list was showing.
