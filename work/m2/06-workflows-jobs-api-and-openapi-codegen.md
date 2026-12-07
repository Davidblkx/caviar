# M2.6 — Workflows/Jobs/History/Dedup REST Routes & OpenAPI → TS Codegen

## Goal
Expose the remaining REST endpoints (`/api/v1/workflows/*`, `/api/v1/events/emit`, `/api/v1/jobs/*`, `/api/v1/history/*`, `/api/v1/dedup/*`), annotate all `/api/v1/*` DTOs and routes with `utoipa` OpenAPI 3.1, generate `web/src/api/schema.d.ts` via `openapi-typescript`, and enforce OpenAPI freshness in CI.

## Prerequisites
- M2.1, M2.2, M2.5

## Files to Create / Modify
- **Modify**: `Cargo.toml` (add `utoipa = { version = "5", features = ["axum_extras", "chrono", "uuid"] }`), `crates/caviar-protocol/Cargo.toml`, `crates/caviar-server/Cargo.toml`, `crates/caviar-server/src/lib.rs`, `web/package.json`, `.github/workflows/ci.yml`
- **Create**:
  - `crates/caviar-server/src/workflows_api.rs`
  - `crates/caviar-server/src/jobs_api.rs`
  - `crates/caviar-server/src/openapi.rs`
  - `crates/caviar-server/src/bin/export_openapi.rs` (prints OpenAPI 3.1 JSON to stdout or `--out <path>`)
  - `crates/caviar-server/tests/workflows_jobs_api_test.rs`
  - `web/openapi.json` (generated) and `web/src/api/schema.d.ts` (generated via `openapi-typescript`)

## Detailed Specification

1. **Workflow & Event Routes (`crates/caviar-server/src/workflows_api.rs`)**:
   - `GET /api/v1/workflows` (`RequireRead`) → list all workflows (summary + status + validation issues).
   - `POST /api/v1/workflows` (`RequireFull`) → create workflow; runs static validator; rejects `status == Active` with `422` if validation fails, allows saving `Inactive`/`Invalid` drafts.
   - `GET /api/v1/workflows/{id}` (`RequireRead`) → full workflow definition.
   - `PUT /api/v1/workflows/{id}` (`RequireFull`) → update workflow (same validation rules; reloads cron scheduler).
   - `DELETE /api/v1/workflows/{id}` (`RequireFull`) → delete workflow (`204 No Content`).
   - `POST /api/v1/workflows/{id}/validate` (`RequireRead`) → dry-run validation returning `{ valid: bool, issues: Vec<ValidationIssue> }`.
   - `POST /api/v1/workflows/{id}/run` (`RequireTrigger`):
     - Accepts **either** `application/json` (`{ input?: Value }`) **or** `multipart/form-data` (optional `input` JSON field + 0..N uploaded files saved directly into the new job's `workspace/<job_id>/` and attached to `$input.files`!).
     - Creates job with `workflow_snapshot_json`, pokes worker via `Notify`, returns `202 Accepted` with `JobDto`.
   - `POST /api/v1/events/emit` (`RequireTrigger`):
     - Accepts `{ name: String, data?: Value }`, dispatches via `EventDispatcher`, returns `{ spawned_job_ids: Vec<Uuid> }`.

2. **Jobs, History & Dedup Routes (`crates/caviar-server/src/jobs_api.rs`)**:
   - `GET /api/v1/jobs` (`RequireRead`) → list active/paused/failed jobs (query params: `status?`, `workflow_id?`, `limit?`, `offset?`), plus `waiting_user_count`.
   - `GET /api/v1/jobs/{id}` (`RequireRead`) → full job details (including `workflow_snapshot`, `results`, `trace`, `waiting_prompt`, `last_error`).
   - `GET /api/v1/jobs/{id}/workspace` (`RequireRead`) → list workspace files.
   - `GET /api/v1/jobs/{id}/workspace/{*path}` (`RequireRead`) → download workspace file safely via `WorkspaceHandle::read_bytes` (`X-Content-Type-Options: nosniff`).
   - `POST /api/v1/jobs/{id}/resume` (`RequireFull`):
     - Accepts **either** `application/json` (for `AwaitValidation` / `AwaitInput`) **or** `multipart/form-data` (for `FileUpload`, saving files into `workspace/<job_id>/` and passing their metadata in `resume_payload`!).
     - Calls `JobRepo::resume_waiting_user` + notifies worker.
   - `POST /api/v1/jobs/{id}/retry` (`RequireFull`): `{ mode: "step" | "latest" }` (only valid for `failed` jobs).
   - `POST /api/v1/jobs/{id}/cancel` (`RequireFull`): cancels non-running/active job, archives to `job_history` (`cancelled`), cleans workspace.
   - `POST /api/v1/jobs/{id}/dismiss` (`RequireFull`): archives a `failed` DLQ job to `job_history` (`failed`) and cleans workspace.
   - `GET /api/v1/history` (`RequireRead`) → paginated history (`workflow_id?`, `status?`, `limit?`, `offset?`).
   - `GET /api/v1/history/{id}` (`RequireRead`) → full archived job detail + trace.
   - `GET /api/v1/dedup` (`RequireRead`) → list dedup keys (`scope?`, `limit?`, `offset?`).
   - `DELETE /api/v1/dedup/{scope}/{key}` (`RequireFull`) → delete dedup key (`204`).

3. **OpenAPI 3.1 & TypeScript Codegen**:
   - Derive `utoipa::ToSchema` on all DTOs in `caviar-protocol`.
   - Define `ApiDoc` (`#[derive(utoipa::OpenApi)]`) in `crates/caviar-server/src/openapi.rs` covering every `/api/v1/*` path and schema.
   - Expose `GET /api/v1/openapi.json` (`RequireRead`).
   - Add `export_openapi` binary: `cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json`.
   - In `web/package.json`, add devDependency `openapi-typescript` and script `"gen:api": "openapi-typescript openapi.json -o src/api/schema.d.ts"`.
   - Update `.github/workflows/ci.yml` to run `export_openapi` + `npm run gen:api` and verify `git diff --exit-code web/openapi.json web/src/api/schema.d.ts` so Rust DTOs and TS types can never drift!

## Edge Cases & Gotchas
- `RRValue` does not natively derive `utoipa::ToSchema` — represent dynamic JSON payloads in `caviar-protocol` DTOs as `serde_json::Value` (converting at the `caviar-core` boundary via `rr_value::to_value`/`from_value`) so `utoipa` emits clean `type: object` / any-value OpenAPI schemas with zero hacks!
- Ensure multipart upload on `/workflows/{id}/run` and `/jobs/{id}/resume` enforces body size limits (e.g. 25 MB) and rejects empty filenames or path traversal.

## Tests Required
- `workflows_jobs_api_test.rs`:
  1. Create invalid draft (`status = inactive`) succeeds; trying to set `active` returns `422` with `ValidationIssue`s; fixing graph and activating succeeds.
  2. Multipart `POST /api/v1/workflows/{id}/run` uploads a CSV file into workspace and runs `csv_reader` end-to-end.
  3. `WaitingUser` (`file_upload`) job pauses → multipart `POST /api/v1/jobs/{id}/resume` uploads a PDF → job completes and moves to `/api/v1/history`.
  4. Failed job stays in `/api/v1/jobs` → workspace file downloadable via `/api/v1/jobs/{id}/workspace/{file}` → `retry` (`step` and `latest`) and `dismiss` work cleanly.
  5. `GET /api/v1/openapi.json` returns valid JSON containing paths for auth, workflows, jobs, finance, packages, config, and proton.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm install && npm run gen:api && npm run lint && npm run typecheck && npm run build
```
Once green, check off **M2.6** in `work/index.md`.
