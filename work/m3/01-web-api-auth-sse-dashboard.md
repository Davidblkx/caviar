# M3.1 — Typed API Client, Auth Guard, SSE Live Updates & Dashboard

## Goal
Build the typed frontend HTTP + SSE layer (consuming `web/src/api/schema.d.ts`), single-password Login screen & route guard, real-time SSE TanStack Query sync + live Action Needed sidebar badge, and the Dashboard Overview screen.

## Prerequisites
- M2.6

## Files to Create / Modify
- **Modify**: `web/package.json` (add `openapi-fetch` if desired, or thin typed wrapper over `fetch`), `web/src/App.tsx`, `web/src/components/AppShell.tsx`, `web/src/pages/LoginPage.tsx`, `web/src/pages/DashboardPage.tsx`
- **Create**:
  - `web/src/api/client.ts` (typed fetch wrapper handling credentials, JSON errors, multipart uploads, 401 redirect)
  - `web/src/api/sse.ts` (`useEventStream` hook connecting to `/api/v1/stream` with auto-reconnect)
  - `web/src/features/auth/AuthContext.tsx`
  - `web/src/components/Toast.tsx` & `web/src/components/StatusBadge.tsx` & `web/src/components/MoneyText.tsx`

## Detailed Specification

1. **Typed API Client (`web/src/api/client.ts`)**:
   - Uses `credentials: "include"` so the `HttpOnly` session cookie works seamlessly.
   - Typed helper functions backed by `paths` / `components["schemas"]` from `src/api/schema.d.ts`.
   - Parses `ApiErrorResponse` into a typed `ApiError(status, code, message, details)`.
   - On `401 Unauthorized` from any endpoint except `/api/v1/auth/login`, notifies `AuthContext` to redirect cleanly to `/login`.
   - Supports multipart helpers for `/api/v1/workflows/{id}/run`, `/api/v1/jobs/{id}/resume`, and `/api/v1/files`.

2. **Authentication & Login (`AuthContext.tsx`, `LoginPage.tsx`)**:
   - Calls `GET /api/v1/auth/me` on mount to determine session status.
   - `LoginPage`: single password field (matching `CAVIAR_PASSWORD`), clean Zed OneDark card, clear error display (including `429` rate limit message), redirects to originally requested route on success.
   - Protected layout wraps all app routes; Logout button in `AppShell` calls `POST /api/v1/auth/logout`, clears TanStack Query cache, and redirects to `/login`.

3. **Real-Time SSE Sync (`web/src/api/sse.ts`)**:
   - Opens `new EventSource("/api/v1/stream", { withCredentials: true })` whenever authenticated.
   - Handles server events:
     - `job.updated` / `job.step` / `job.archived` → invalidates `["jobs"]`, `["jobs", jobId]`, `["history"]`.
     - `job.waiting_user` → invalidates `["jobs"]` + triggers a subtle toast notification linking to `/action-needed`.
     - `domain.changed` (`finance` | `packages`) → invalidates `["finance"]` or `["packages"]`.
   - Displays a tiny connection indicator dot (green connected / amber reconnecting) in the sidebar footer.
   - Wires the live `waiting_user_count` badge onto the **Action Needed** link in `AppShell.tsx`.

4. **Shared UI Primitives**:
   - `MoneyText`: formats integer `amount_cents: number` + `currency: string` accurately using `Intl.NumberFormat` (dividing cents by 100 ONLY for display; monospace font `tabular-nums`).
   - `StatusBadge`: consistent OneDark color-coded pills for job statuses, workflow statuses, invoice statuses, and package statuses.
   - `Toast`: lightweight non-blocking toast stack in the bottom-right corner.

5. **Dashboard Overview (`DashboardPage.tsx`)**:
   - Ultra-wide-friendly responsive grid (`1 col` at `768px`, `2 cols` at `1280px`, `4 cols` on ultra-wide) showing:
     - **Attention Cards**: Waiting-User count (link to `/action-needed`), Failed/DLQ jobs count (link to `/jobs`), Overdue/Unpaid invoices total, Active packages count.
     - **Monthly Finance Snapshot**: Income / Expense / Net cards + top budget progress bars (from `GET /api/v1/finance/summary`).
     - **Recent Jobs**: Latest 8 active/completed jobs with status badge, duration, and link to inspect.
     - **Active Packages**: Next 5 in-flight deliveries with quick link to `/packages`.

## Edge Cases & Gotchas
- Never store passwords or tokens in `localStorage`. Only UI preferences (`theme`, `sidebar.collapsed`) go in `localStorage`.
- Clean up `EventSource.close()` on unmount and logout to avoid leaked connections.

## Verification
```bash
cd web
npm run lint
npm run typecheck
npm run build
```
Once green, check off **M3.1** in `work/index.md`.
