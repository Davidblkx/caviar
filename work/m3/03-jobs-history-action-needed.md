# M3.3 — Action Needed Queue, Jobs/DLQ, Workspace Inspector & Run Trace

## Goal
Build the **Action Needed** screen (handling `AwaitValidation`, `AwaitInput`, and `FileUpload` paused jobs) and the **Jobs & History** operational screens (live active/paused/DLQ table, retry `step` vs `latest`, workspace file inspector, and read-only execution trace overlay on the React Flow canvas).

## Prerequisites
- M3.2

## Files to Create / Modify
- **Modify**: `web/src/App.tsx` (add `/jobs/:id` and `/history/:id` routes), `web/src/pages/ActionNeededPage.tsx`, `web/src/pages/JobsPage.tsx`
- **Create**:
  - `web/src/features/action-needed/ActionCard.tsx` (renders Validation / Form Input / File Upload UI + external links)
  - `web/src/features/jobs/ActiveJobsTable.tsx`
  - `web/src/features/jobs/HistoryTable.tsx`
  - `web/src/features/jobs/JobDetailPage.tsx` (splits horizontally on wide screens: visual canvas trace overlay + step trace inspector + workspace file browser)
  - `web/src/features/jobs/WorkspaceFilesPanel.tsx` (list & preview/download files from `/api/v1/jobs/{id}/workspace`)

## Detailed Specification

1. **Action Needed (`ActionNeededPage.tsx` + `ActionCard.tsx`)**:
   - Queries `GET /api/v1/jobs?status=waiting_user` (auto-updated live via SSE!).
   - Each paused job renders an `ActionCard` using `job.waiting_prompt`:
     - Header: workflow name, job ID (short monospace), waiting duration, title, message.
     - Optional `links` rendered as prominent external buttons (`target="_blank" rel="noopener noreferrer"` — e.g. *"Open Invoice Portal"*).
     - Optional collapsible `details` JSON viewer.
     - **Kind = `Validation`**: optional note input + **Approve** (green) and **Reject** (red) buttons → `POST /api/v1/jobs/{id}/resume` with `{ approved, note }`.
     - **Kind = `Input`**: dynamically renders form inputs for `fields` (`text`, `number`, `bool`, `select`), validates required fields, **Submit** / **Cancel** buttons → `POST /api/v1/jobs/{id}/resume`.
     - **Kind = `FileUpload`**: drag-and-drop / file picker filtered by `accepted_extensions` (`multiple` if `allow_multiple_files`), displays selected files, **Upload & Resume** button sending multipart `POST /api/v1/jobs/{id}/resume` (plus **Cancel** button).

2. **Jobs & History (`JobsPage.tsx`)**:
   - Sub-tabs: **Active & Failed (`jobs`)** and **History (`job_history`)** with filters (workflow dropdown, status pills).
   - **Active & Failed Table**:
     - Columns: Job ID (UUIDv7 short), Workflow, Trigger (`manual`/`cron`/`event` + source), Current Node, Status Badge, Attempts / Next Run, Updated, Actions.
     - Actions:
       - `waiting_user` → **Resolve** (links to `/action-needed`).
       - `failed` (DLQ) → **Retry Step** (`mode: "step"`), **Restart Latest** (`mode: "latest"`), **Dismiss to History** (`POST /dismiss`).
       - `ready` / `waiting_retry` / `waiting_time` / `waiting_user` → **Cancel** (`POST /cancel`).
       - All rows → click to open **Job Detail** (`/jobs/:id`).
   - **History Table**:
     - Paginated chronological table (`completed` / `failed` / `cancelled`), duration, trigger source, error snippet, click to open `/history/:id`.

3. **Job / History Detail & Live Trace Overlay (`JobDetailPage.tsx`)**:
   - Works for both `/jobs/:id` and `/history/:id`.
   - **Top Header**: Status badge, workflow link, trigger kind/source, correlation ID, timestamps, and action buttons (Retry Step / Restart Latest / Cancel / Dismiss if active/failed).
   - **Main Split View** (side-by-side on desktop/ultra-wide, stacked on `768px`):
     - **Left/Center**: Read-only `@xyflow/react` canvas rendering `job.workflow_snapshot` with color-coded execution badges on every node from `job.trace` (green completed + duration ms, blue pulsing running, amber waiting, red failed, muted unreached).
     - **Right Inspector Tabs**:
       1. **Step Trace**: Clicking any node on the canvas (or in the chronological step list) shows its `branch`, `duration_ms`, `resolved_input` JSON, `output` JSON, `emitted_events`, and `error`.
       2. **Job I/O**: Initial `input_json` and final `output_json`.
       3. **Workspace Files** (for active/DLQ jobs): `WorkspaceFilesPanel` listing files from `GET /api/v1/jobs/{id}/workspace`, inline text/JSON preview for `.json`/`.txt`/`.csv` files, and download link for PDFs/binaries.

## Verification
```bash
cd web
npm run lint
npm run typecheck
npm run build
```
Once green, check off **M3.3** in `work/index.md`.
