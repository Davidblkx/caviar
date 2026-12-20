# Task 04: Proton Seen-Emails Cache Settings UI & Scope Clear (#2)

## Dependencies
- **Task 03** (`03-proton-reader-dedup-backend.md`) — provides `GET /api/v1/dedup/scopes?prefix=`, `DELETE /api/v1/dedup/{scope}`, and regenerated `web/src/api/schema.d.ts`.

## Goal
Give users a clear, one-click way to inspect and clear cached Proton seen emails per workflow in Settings, plus a general "Clear scope" action in the Deduplication tab:
1. **Per-workflow Proton cache card in `web/src/features/settings/ProtonBridgeTab.tsx`**:
   - Below the existing `Bridge connection` `<Card>`, render a second `<Card title="Seen emails cache">` (`className="max-w-3xl"`).
   - Fetches `GET /api/v1/dedup/scopes?prefix=proton_reader:` (queryKey `["dedup", "scopes", "proton_reader:"]`) and `useWorkflows()` to resolve each `workflow_id` (extracted by stripping the `proton_reader:` prefix from `scope`) to its workflow name.
   - Displays a compact table/list of workflows that currently have cached seen emails:
     - **Workflow**: clickable `<Link to={`/workflows/${workflowId}`}>` showing the workflow name (or muted `Deleted workflow` with truncated ID if not found in `workflows.data`).
     - **Cached emails**: count (e.g. `14 emails`).
     - **Last seen**: `formatDateTime(s.last_created_at)`.
     - **Actions**:
       - **`Inspect`** link (`<Link to={`/settings?tab=deduplication&scope=${encodeURIComponent(s.scope)}`}>`) to view/delete individual cached emails.
       - **`Clear cache`** button (`variant="ghost"`, `Trash2` icon, hover red): confirms with `window.confirm(...)`, calls `DELETE /api/v1/dedup/{scope}`, shows a success toast (`Cleared ${res.deleted} cached email(s)`), and invalidates `["dedup"]`.
   - Empty state: `"No workflows have cached seen emails yet. Enable \"Skip seen\" on a Proton Mail reader node to track read emails automatically."`
   - Include a `Refresh` button in the card header actions.
   - Wrap the two cards in `ProtonBridgeTab` inside `<div className="flex flex-col gap-6">` so spacing matches the rest of Settings.
2. **Scope deep-linking & "Clear scope" in `web/src/features/settings/DedupKeysTab.tsx` and `web/src/pages/SettingsPage.tsx`**:
   - In `SettingsPage.tsx`:
     - When switching tabs (`onTab`), preserve or clear `scope` cleanly (`setParams({ tab: t }, { replace: true })` already clears `scope` on tab switch, which is good!).
     - Pass `initialScope={params.get("scope") ?? ""}` into `<DedupKeysTab initialScope={...} />` (or read `useSearchParams()` inside `DedupKeysTab` directly and sync when the `scope` param changes).
   - In `DedupKeysTab.tsx`:
     - Initialize `scope` from the `?scope=` URL search param (and update if the param changes via navigation from `ProtonBridgeTab`).
     - When `debounced` is non-empty and `keys.data && keys.data.length > 0`, show a **`Clear scope`** button next to the scope filter input in the card header:
       - Confirms with `window.confirm(\`Clear all deduplication keys in scope "${debounced}"? Matching items will be processed again.\`)`.
       - Calls `DELETE /api/v1/dedup/{scope}` with `{ params: { path: { scope: debounced } } }`.
       - Shows success toast (`Cleared ${res.deleted} key(s)`) and invalidates `["dedup"]`.
3. **Export convenience type if needed (`web/src/api/types.ts`)**:
   - Export `DedupScopeSummary = Schemas["DedupScopeSummaryDto"]` (matching `DedupEntry = Schemas["DedupEntryDto"]`).

---

## Implementation Notes

- Keep `ProtonBridgeTab` resilient when `workflows` is still loading: fall back gracefully to showing the workflow ID until `workflows.data` arrives, and only show `"Deleted workflow"` once `workflows.isSuccess` is true and the ID is absent.
- Remember that `scope` contains a colon (`proton_reader:<uuid>`): openapi-fetch path params encode path segments automatically, and Axum decodes `{scope}` cleanly. Still verify in a browser test that `DELETE /api/v1/dedup/proton_reader:<uuid>` succeeds with `200 OK`.
- Invalidating `queryKey: ["dedup"]` refreshes both `DedupKeysTab` (`["dedup", ...]`) and `ProtonBridgeTab`'s cache card (`["dedup", "scopes", ...]`).

---

## Verification

```bash
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / browser verification:
1. Open **Settings → Proton Bridge** → confirm *Seen emails cache* card renders cleanly below *Bridge connection* (empty state when no cached emails).
2. Run a workflow with `proton_mail_reader` (`skip_seen: true`) → reload **Settings → Proton Bridge** → workflow appears with accurate count and timestamp.
3. Click **Inspect** → navigates to **Settings → Deduplication** pre-filtered to `proton_reader:<workflow_id>`, showing the cached emails with `{ folder, subject, from, date }` metadata.
4. Click **Clear scope** (or **Clear cache** in Proton Bridge tab) → confirmation dialog appears, `DELETE /api/v1/dedup/{scope}` runs, toast reports cleared count, and list empties.
