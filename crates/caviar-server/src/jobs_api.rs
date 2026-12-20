//! `/api/v1/jobs/*`, `/api/v1/history/*` and `/api/v1/dedup/*`.

use axum::Json;
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Path, Request, State};
use axum::http::{StatusCode, header};
use axum::response::Response;
use caviar_core::files::guess_mime;
use caviar_core::workspace::WorkspaceError;
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::jobs::*;
use caviar_storage::dedup::DedupRepo;
use caviar_storage::jobs::{ChildSummary, HistoryFilter, HistoryRecord, JobFilter, JobRecord};
use rr_value::RRValue;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{RequireFull, RequireRead};
use crate::error::{ApiError, ApiJson, ApiQuery, parse_id};
use crate::files_api::{MAX_UPLOAD_BYTES, file_response};
use crate::uploads::{read_upload, with_files};

pub const TAG: &str = "jobs";

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_jobs))
        .routes(routes!(get_job))
        .routes(routes!(list_children))
        .routes(routes!(crate::run_export::export_run))
        .routes(routes!(list_workspace))
        .routes(routes!(download_workspace_file))
        .routes(routes!(resume_job))
        .routes(routes!(retry_job))
        .routes(routes!(cancel_job))
        .routes(routes!(dismiss_job))
        .routes(routes!(list_history))
        .routes(routes!(get_history))
        .routes(routes!(list_dedup))
        .routes(routes!(list_dedup_scopes))
        .routes(routes!(clear_dedup_scope))
        .routes(routes!(delete_dedup))
        // Resumes may carry file uploads.
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
}

pub(crate) fn json_or_null(raw: &str) -> serde_json::Value {
    serde_json::from_str(raw).unwrap_or(serde_json::Value::Null)
}

pub fn job_summary(job: &JobRecord) -> JobSummaryDto {
    let waiting_title = job
        .waiting_prompt_json
        .as_deref()
        .map(json_or_null)
        .and_then(|p| p["title"].as_str().map(str::to_owned));
    JobSummaryDto {
        id: job.id,
        workflow_id: job.workflow_id,
        workflow_name: job.workflow_name.clone(),
        status: job.status,
        trigger_kind: job.trigger_kind,
        trigger_source: job.trigger_source.clone(),
        correlation_id: job.correlation_id,
        event_depth: job.event_depth,
        current_node_id: job.current_node_id.clone(),
        attempt: job.attempt,
        next_run_at: job.next_run_at,
        last_error: job.last_error.clone(),
        waiting_title,
        parent_job_id: job.parent.as_ref().map(|p| p.parent_job_id),
        parent_node_id: job.parent.as_ref().map(|p| p.parent_node_id.clone()),
        item_index: job.parent.as_ref().map(|p| p.item_index),
        created_at: job.created_at,
        updated_at: job.updated_at,
    }
}

fn history_entry(record: &HistoryRecord) -> HistoryEntryDto {
    HistoryEntryDto {
        id: record.id,
        workflow_id: record.workflow_id,
        workflow_name: record.workflow_name.clone(),
        trigger_kind: record.trigger_kind,
        trigger_source: record.trigger_source.clone(),
        correlation_id: record.correlation_id,
        status: record.status,
        last_error: record.last_error.clone(),
        parent_job_id: record.parent.as_ref().map(|p| p.parent_job_id),
        parent_node_id: record.parent.as_ref().map(|p| p.parent_node_id.clone()),
        item_index: record.parent.as_ref().map(|p| p.item_index),
        started_at: record.started_at,
        finished_at: record.finished_at,
    }
}

pub(crate) fn child_dto(c: ChildSummary) -> ChildJobDto {
    ChildJobDto {
        id: c.id,
        workflow_id: c.workflow_id,
        workflow_name: c.workflow_name,
        parent_node_id: c.link.parent_node_id,
        item_index: c.link.item_index,
        batch_id: c.link.batch_id,
        status: c.status,
        live: c.live,
        last_error: c.last_error,
        started_at: c.started_at,
        finished_at: c.finished_at,
    }
}

async fn live_job(state: &AppState, id: Uuid) -> Result<JobRecord, ApiError> {
    state
        .engine
        .jobs()
        .get(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Job not found"))
}

/// Jobs still in the queue (ready, running, waiting or failed), newest first.
#[utoipa::path(get, path = "/jobs", tag = TAG, params(JobListQuery),
    responses((status = 200, body = JobListResponse)))]
async fn list_jobs(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<JobListQuery>,
) -> Result<Json<JobListResponse>, ApiError> {
    let jobs = state.engine.jobs();
    let filter = JobFilter {
        status: q.status,
        workflow_id: q.workflow_id,
        limit: q.limit,
        offset: q.offset,
    };
    Ok(Json(JobListResponse {
        jobs: jobs.list(&filter).await?.iter().map(job_summary).collect(),
        waiting_user_count: u64::try_from(jobs.count_waiting_user().await?).unwrap_or(0),
    }))
}

/// A queued job with its input, results, trace, snapshot and prompt.
#[utoipa::path(get, path = "/jobs/{id}", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 200, body = JobDetailDto), (status = 404, body = ApiErrorResponse)))]
async fn get_job(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<JobDetailDto>, ApiError> {
    let job = live_job(&state, parse_id(&id)?).await?;
    Ok(Json(JobDetailDto {
        job: job_summary(&job),
        input: json_or_null(&job.input_json),
        results: json_or_null(&job.results_json),
        trace: json_or_null(&job.trace_json),
        workflow_snapshot: json_or_null(&job.workflow_snapshot_json),
        waiting_prompt: job.waiting_prompt_json.as_deref().map(json_or_null),
    }))
}

/// Child jobs started by a job's `for_each` steps, live or archived (the parent may be
/// either): newest batch first, then by element index.
#[utoipa::path(get, path = "/jobs/{id}/children", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<ChildJobDto>), (status = 404, body = ApiErrorResponse)))]
async fn list_children(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<Vec<ChildJobDto>>, ApiError> {
    let id = parse_id(&id)?;
    let repo = state.engine.jobs();
    if repo.get(id).await?.is_none() && repo.get_history(id).await?.is_none() {
        return Err(ApiError::not_found("job"));
    }
    let children = repo.list_children(id).await?;
    Ok(Json(children.into_iter().map(child_dto).collect()))
}

/// Files in a queued job's workspace.
#[utoipa::path(get, path = "/jobs/{id}/workspace", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<WorkspaceFileDto>), (status = 404, body = ApiErrorResponse)))]
async fn list_workspace(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<Vec<WorkspaceFileDto>>, ApiError> {
    let job = live_job(&state, parse_id(&id)?).await?;
    let files = state
        .workspaces
        .open_job(job.id)
        .list_files()
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(
        files
            .into_iter()
            .map(|f| WorkspaceFileDto {
                name: f.name,
                rel_path: f.rel_path,
                size_bytes: f.size_bytes,
                modified_at: f.modified_at,
            })
            .collect(),
    ))
}

/// Downloads a workspace file (never sniffed; unsafe types as attachments).
#[utoipa::path(get, path = "/jobs/{id}/workspace/{*path}", tag = TAG,
    params(("id" = Uuid, Path), ("path" = String, Path, description = "Workspace-relative path")),
    responses(
        (status = 200, description = "File content", content_type = "application/octet-stream", body = String),
        (status = 404, body = ApiErrorResponse),
    ))]
async fn download_workspace_file(
    State(state): State<AppState>,
    _: RequireRead,
    Path((id, rel_path)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let job = live_job(&state, parse_id(&id)?).await?;
    let bytes = match state
        .workspaces
        .open_job(job.id)
        .read_bytes(&rel_path)
        .await
    {
        Ok(bytes) => bytes,
        Err(WorkspaceError::NotFound(_) | WorkspaceError::UnsafePath { .. }) => {
            return Err(ApiError::not_found("File not found"));
        }
        Err(e) => return Err(ApiError::internal(e)),
    };
    let filename = rel_path.rsplit('/').next().unwrap_or(&rel_path);
    Ok(file_response(bytes, guess_mime(filename), filename))
}

/// Multipart form of a resume: an optional `payload` JSON field plus files.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct ResumeForm {
    /// JSON object merged into the resume payload.
    payload: Option<String>,
    /// Saved under `uploads/` in the job workspace and listed in the payload's `files`.
    #[schema(value_type = Vec<String>, format = Binary)]
    files: Vec<Vec<u8>>,
}

/// Answers a job waiting for a person. JSON for validations and forms; multipart with
/// files for `file_upload` (they are saved in the workspace and passed as `files`).
#[utoipa::path(post, path = "/jobs/{id}/resume", tag = TAG, params(("id" = Uuid, Path)),
    request_body(content(
        (std::collections::BTreeMap<String, serde_json::Value> = "application/json"),
        (ResumeForm = "multipart/form-data"),
    )),
    responses(
        (status = 202, body = JobSummaryDto),
        (status = 404, body = ApiErrorResponse),
        (status = 409, description = "The job is not waiting for a person", body = ApiErrorResponse),
    ))]
async fn resume_job(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    request: Request,
) -> Result<(StatusCode, Json<JobSummaryDto>), ApiError> {
    let job = live_job(&state, parse_id(&id)?).await?;
    if job.status != JobStatus::WaitingUser {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "invalid_state",
            format!("job is {}, not waiting for a response", job.status),
        ));
    }
    let is_multipart = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("multipart/form-data"));
    let payload = if is_multipart {
        let mut multipart = Multipart::from_request(request, &state)
            .await
            .map_err(|e| ApiError::new(e.status(), "invalid_upload", e.body_text()))?;
        let upload = read_upload(
            &mut multipart,
            &state.workspaces.open_job(job.id),
            "payload",
        )
        .await?;
        with_files(upload.json, &upload.files, "payload")?
    } else {
        ApiJson::<serde_json::Value>::from_request(request, &state)
            .await?
            .0
    };
    let payload: RRValue = serde_json::from_value(payload)
        .map_err(|e| ApiError::unprocessable("invalid_input", e.to_string()))?;
    let job = state.engine.resume(job.id, &payload).await?;
    tracing::info!(job_id = %job.id, "job resumed");
    Ok((StatusCode::ACCEPTED, Json(job_summary(&job))))
}

/// Retries a failed job: `step` re-runs the failed node on the original snapshot,
/// `latest` restarts from the entry on the workflow's current version.
#[utoipa::path(post, path = "/jobs/{id}/retry", tag = TAG, params(("id" = Uuid, Path)),
    request_body = RetryJobRequest,
    responses(
        (status = 202, body = JobSummaryDto),
        (status = 404, body = ApiErrorResponse),
        (status = 409, description = "The job is not failed", body = ApiErrorResponse),
        (status = 422, description = "`latest`: the workflow no longer validates", body = ApiErrorResponse),
    ))]
async fn retry_job(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<RetryJobRequest>,
) -> Result<(StatusCode, Json<JobSummaryDto>), ApiError> {
    let id = parse_id(&id)?;
    let job = state.engine.retry_failed(id, req.mode).await?;
    tracing::info!(job_id = %id, mode = %req.mode, "job retried");
    Ok((StatusCode::ACCEPTED, Json(job_summary(&job))))
}

/// Cancels a job in any state; it is archived as `cancelled` and its workspace deleted.
#[utoipa::path(post, path = "/jobs/{id}/cancel", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = ApiErrorResponse), (status = 409, body = ApiErrorResponse)))]
async fn cancel_job(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&id)?;
    state.engine.cancel(id).await?;
    tracing::info!(job_id = %id, "job cancelled");
    Ok(StatusCode::NO_CONTENT)
}

/// Archives a failed job as `failed` and deletes its workspace.
#[utoipa::path(post, path = "/jobs/{id}/dismiss", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = ApiErrorResponse), (status = 409, body = ApiErrorResponse)))]
async fn dismiss_job(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&id)?;
    state.engine.dismiss(id).await?;
    tracing::info!(job_id = %id, "failed job dismissed");
    Ok(StatusCode::NO_CONTENT)
}

/// Finished jobs, newest first.
#[utoipa::path(get, path = "/history", tag = TAG, params(HistoryQuery),
    responses((status = 200, body = Vec<HistoryEntryDto>)))]
async fn list_history(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<HistoryQuery>,
) -> Result<Json<Vec<HistoryEntryDto>>, ApiError> {
    let filter = HistoryFilter {
        status: q.status,
        workflow_id: q.workflow_id,
        limit: q.limit,
        offset: q.offset,
    };
    let records = state.engine.jobs().list_history(&filter).await?;
    Ok(Json(records.iter().map(history_entry).collect()))
}

/// A finished job with its input, output and trace.
#[utoipa::path(get, path = "/history/{id}", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 200, body = HistoryDetailDto), (status = 404, body = ApiErrorResponse)))]
async fn get_history(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<HistoryDetailDto>, ApiError> {
    let record = state
        .engine
        .jobs()
        .get_history(parse_id(&id)?)
        .await?
        .ok_or_else(|| ApiError::not_found("History entry not found"))?;
    Ok(Json(HistoryDetailDto {
        entry: history_entry(&record),
        input: json_or_null(&record.input_json),
        output: json_or_null(&record.output_json),
        trace: json_or_null(&record.trace_json),
        workflow_snapshot: json_or_null(&record.workflow_snapshot_json),
        results: json_or_null(&record.results_json),
    }))
}

/// Keys remembered by `deduplicate` and `proton_mail_reader` nodes.
#[utoipa::path(get, path = "/dedup", tag = TAG, params(DedupQuery),
    responses((status = 200, body = Vec<DedupEntryDto>)))]
async fn list_dedup(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<DedupQuery>,
) -> Result<Json<Vec<DedupEntryDto>>, ApiError> {
    let scope = q.scope.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let limit = q.limit.unwrap_or(100).clamp(1, 1000);
    let records = DedupRepo::new(state.db.clone())
        .list(scope, limit, q.offset)
        .await?;
    Ok(Json(
        records
            .into_iter()
            .map(|r| DedupEntryDto {
                scope: r.scope,
                key: r.key,
                metadata: r.metadata_json.as_deref().map(json_or_null),
                created_at: r.created_at,
                expires_at: r.expires_at,
            })
            .collect(),
    ))
}

/// Scopes with active (non-expired) keys, latest first.
#[utoipa::path(get, path = "/dedup/scopes", tag = TAG, params(DedupScopesQuery),
    responses((status = 200, body = Vec<DedupScopeSummaryDto>)))]
async fn list_dedup_scopes(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<DedupScopesQuery>,
) -> Result<Json<Vec<DedupScopeSummaryDto>>, ApiError> {
    let prefix = q.prefix.as_deref().map(str::trim).filter(|p| !p.is_empty());
    let scopes = DedupRepo::new(state.db.clone())
        .list_scopes(prefix, caviar_storage::time::now())
        .await?;
    Ok(Json(
        scopes
            .into_iter()
            .map(|s| DedupScopeSummaryDto {
                scope: s.scope,
                count: s.count.unsigned_abs(),
                last_created_at: s.last_created_at,
            })
            .collect(),
    ))
}

/// Forgets every key of a scope, so its items are processed again next time.
#[utoipa::path(delete, path = "/dedup/{scope}", tag = TAG,
    params(("scope" = String, Path)),
    responses((status = 200, body = DedupScopeClearResponse)))]
async fn clear_dedup_scope(
    State(state): State<AppState>,
    _: RequireFull,
    Path(scope): Path<String>,
) -> Result<Json<DedupScopeClearResponse>, ApiError> {
    let deleted = DedupRepo::new(state.db.clone())
        .delete_scope(&scope)
        .await?;
    tracing::info!(%scope, deleted, "deduplication scope cleared");
    Ok(Json(DedupScopeClearResponse { deleted }))
}

/// Forgets a key, so the item is processed again next time.
#[utoipa::path(delete, path = "/dedup/{scope}/{key}", tag = TAG,
    params(("scope" = String, Path), ("key" = String, Path)),
    responses((status = 204), (status = 404, body = ApiErrorResponse)))]
async fn delete_dedup(
    State(state): State<AppState>,
    _: RequireFull,
    Path((scope, key)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    if DedupRepo::new(state.db.clone())
        .delete(&scope, &key)
        .await?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("Dedup key not found"))
    }
}
