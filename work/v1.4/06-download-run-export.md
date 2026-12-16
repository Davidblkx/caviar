# Task 06: Downloadable Workflow Run Export (`GET /api/v1/jobs/{id}/export`)

## Dependencies
None.

## Goal
Allow users to export any workflow run (live job, archived history entry, or Studio debug run) as a single structured, secret-redacted JSON file for bug reports and debugging:
1. Backend endpoint `GET /api/v1/jobs/{id}/export` (also reusable by Task 07's GitHub report modal when attaching the current run).
2. Automatic recursive redaction of secret-like keys (`authorization`, `token`, `password`, `api_key`, `secret`, etc.) so users don't accidentally leak credentials.
3. **"Export JSON"** button in both `JobDetailPage.tsx` (live & history) and Studio's `DebugPanel.tsx`.

---

## Part 1: Protocol DTO (`crates/caviar-protocol/src/jobs.rs`)

Add `RunExportDto` and `RunExportMetaDto` in `crates/caviar-protocol/src/jobs.rs`:

```rust
/// Normalized job metadata inside a downloaded workflow run export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct RunExportMetaDto {
    pub id: Uuid,
    pub live: bool,
    pub is_debug: bool,
    pub workflow_id: Uuid,
    pub workflow_name: String,
    pub status: JobStatus,
    pub trigger_kind: TriggerKind,
    pub trigger_source: String,
    pub correlation_id: Uuid,
    pub current_node_id: Option<String>,
    pub attempt: Option<u32>,
    pub last_error: Option<String>,
    pub parent_job_id: Option<Uuid>,
    pub parent_node_id: Option<String>,
    pub item_index: Option<i64>,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

/// Self-contained, secret-redacted JSON export of a workflow run (`GET /api/v1/jobs/{id}/export`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct RunExportDto {
    /// Export schema version (currently `1`).
    pub export_version: u32,
    pub exported_at: DateTime<Utc>,
    pub caviar_version: String,
    pub redacted_keys_count: usize,
    pub job: RunExportMetaDto,
    pub workflow_snapshot: serde_json::Value,
    pub input: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<serde_json::Value>,
    pub trace: serde_json::Value,
    pub results: serde_json::Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ChildJobDto>,
}
```

---

## Part 2: Redaction & Export Builder (`crates/caviar-server/src/jobs_api.rs`)

Add two public helpers in `crates/caviar-server/src/jobs_api.rs` (so Task 07 can reuse `build_run_export` directly when attaching a run to a GitHub issue):

### 1. `redact_secrets(value: &mut serde_json::Value) -> usize`
Recursively walk `serde_json::Value`:
- On `Value::Object(map)`:
  - For each `(key, val)`:
    - Normalize `key` to lowercase (`let k = key.to_ascii_lowercase()`).
    - Consider a key secret-like if it matches (or ends/contains as a distinct token) any of:
      - `authorization`, `proxy-authorization`, `x-api-key`, `x-sidecar-token`, `cookie`, `set-cookie`
      - contains `password`, `passwd`, `secret`, `api_key`, `apikey`, `access_token`, `refresh_token`, `bearer`, `private_key`, `bot_token`, `client_secret`, or equals `token` / ends with `_token` / `-token`.
    - **Avoid false positives on safe workflow metadata**: do **not** redact if `val` is `Value::Null` or `Value::Bool(_)` or an empty string `""`, and do **not** redact keys like `token_count` / `prompt_tokens` / `completion_tokens` / `total_tokens` / `max_tokens` (LLM token counts!).
    - When matched on a non-empty string (or non-null scalar): replace `val` with `Value::String("[REDACTED]".into())` and increment count.
    - When matched on an object/array (e.g., `"secrets": { ... }`): either recurse or redact leaves; recursing into objects/arrays when not a scalar avoids hiding structural context while still redacting nested secret strings (or if key is `headers`, recurse into its entries so `Authorization` / `X-Api-Key` inside `headers` gets redacted while `Content-Type` stays visible!).
    - Otherwise recurse into `val`.
- On `Value::Array(items)`: recurse into each element.
- Also sanitize inline `Bearer <token>` values inside any string if a header map or string starts with `"Bearer "` (case-insensitive) → `"Bearer [REDACTED]"`.

### 2. `pub async fn build_run_export(state: &AppState, id: Uuid) -> Result<RunExportDto, ApiError>`
- Look up `id` in live `jobs` (`state.engine.jobs().get(id)`) first; if `None`, look up in `job_history` (`state.engine.jobs().get_history(id)`). If neither exists, return `ApiError::not_found("Job not found")`.
- Fetch `children` via `state.engine.jobs().list_children(id).await?` and map to `Vec<ChildJobDto>`.
- Parse `workflow_snapshot`, `input`, `output` (for history), `trace`, `results` with `json_or_null`.
- Run `redact_secrets` on `workflow_snapshot`, `input`, `output`, `trace`, and `results`, summing `redacted_keys_count`.
- Return `RunExportDto` with `export_version: 1`, `exported_at: Utc::now()`, `caviar_version: crate::CRATE_VERSION.to_string()`, and normalized `RunExportMetaDto`.

### 3. Route: `GET /jobs/{id}/export`
- Register in `jobs_api::routes()` (`RequireRead`).
- Builds `RunExportDto` via `build_run_export(&state, parse_id(&id)?).await?`.
- Serializes with `serde_json::to_vec_pretty(&export)`.
- Computes a safe filename: `caviar-run-{slug}-{short_id}.json` where `slug` is `workflow_name` lowercased with non-alphanumeric chars collapsed to `-` (truncated to ~32 chars, fallback `"workflow"`), and `short_id` is the last 8 chars of `id.to_string()`.
- Returns `Response` with:
  - `Content-Type: application/json; charset=utf-8`
  - `Content-Disposition: attachment; filename="<filename>"`
- Annotate `#[utoipa::path(get, path = "/jobs/{id}/export", tag = TAG, params(("id" = Uuid, Path)), responses((status = 200, body = RunExportDto), (status = 404, body = ApiErrorResponse)))]`.

---

## Part 3: OpenAPI & Frontend Export Buttons

1. Regenerate OpenAPI & TypeScript client types:
   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   cd web && npm run gen:api
   ```
2. Add a small reusable download helper in `web/src/features/jobs/jobActions.ts` (or a new `web/src/features/jobs/runExport.ts`):
   ```ts
   export async function downloadRunExport(jobId: string, fallbackWorkflowName?: string): Promise<void> {
     const res = await fetch(`/api/v1/jobs/${encodeURIComponent(jobId)}/export`, { credentials: "same-origin" });
     if (!res.ok) {
       const text = await res.text().catch(() => "");
       throw new Error(text || `Export failed (HTTP ${res.status})`);
     }
     const blob = await res.blob();
     // Prefer server Content-Disposition filename, fallback to local name.
     const cd = res.headers.get("content-disposition") ?? "";
     const match = /filename="([^"]+)"/.exec(cd);
     const slug = (fallbackWorkflowName ?? "workflow").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 32) || "workflow";
     const filename = match?.[1] ?? `caviar-run-${slug}-${jobId.slice(-8)}.json`;
     const url = URL.createObjectURL(blob);
     try {
       const a = document.createElement("a");
       a.href = url;
       a.download = filename;
       document.body.appendChild(a);
       a.click();
       a.remove();
     } finally {
       URL.revokeObjectURL(url);
     }
   }
   ```
3. **`web/src/features/jobs/JobDetailPage.tsx`**:
   - Add an **"Export JSON"** button (`size="sm"`, `variant="ghost"` or default, `icon={Download}`) in the header action bar (`div.ml-auto.flex.flex-wrap.gap-1.5`), available for **both** live jobs and archived history entries, regardless of status.
   - Show a loading state (`busy`) while downloading and display a toast on error.
4. **`web/src/features/workflows/components/DebugPanel.tsx`**:
   - Add a compact **"Export JSON"** button (`icon={Download}`, `size="sm"`, `variant="ghost"`) in the DebugPanel header controls so an in-progress or failed debug run can be downloaded in one click.

---

## Tests to Write

In `crates/caviar-server/tests/workflows_jobs_api_test.rs` (and unit tests in `jobs_api.rs`):
1. **Unit test for `redact_secrets`**:
   - Redacts `Authorization`, `x-api-key`, `password`, `bot_token`, `api_key`, `secret`, `Bearer xyz` values.
   - Preserves `prompt_tokens`, `completion_tokens`, `total_tokens`, `max_tokens`, `content-type`, normal workflow payloads, booleans, and nulls.
   - Accurately returns `redacted_keys_count`.
2. **HTTP integration test**:
   - Export an archived completed/failed job via `GET /api/v1/jobs/{id}/export` → 200 OK, `Content-Disposition: attachment; filename="caviar-run-..."`, valid `RunExportDto` JSON with `export_version == 1`, `caviar_version`, `workflow_snapshot`, `input`, `trace`, `results`, and secret keys inside input/snapshot redacted.
   - Export a live queued/failed job via the same endpoint → 200 OK, `job.live == true`.
   - Unknown UUID → 404 Not Found.

---

## Files to Touch
- `crates/caviar-protocol/src/jobs.rs`
- `crates/caviar-server/src/jobs_api.rs`
- `crates/caviar-server/tests/workflows_jobs_api_test.rs`
- `web/openapi.json` (generated)
- `web/src/api/schema.d.ts` (generated)
- `web/src/features/jobs/jobActions.ts` (or `web/src/features/jobs/runExport.ts`)
- `web/src/features/jobs/JobDetailPage.tsx`
- `web/src/features/workflows/components/DebugPanel.tsx`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
cd web && npm run gen:api && npm run typecheck && npm run lint && npm run build
```
