//! `/api/v1/workflows/{id}/debug` and `/api/v1/debug/jobs/{id}/*`.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Path, Request, State};
use axum::http::{StatusCode, header};
use caviar_core::debug::DebugState;
use caviar_core::interpolate::StoredNodeResult;
use caviar_core::workflow::WorkflowDefinition;
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::debug::*;
use caviar_protocol::jobs::{JobStatus, WorkspaceFileDto};
use caviar_protocol::workflows::WorkflowDefinitionDto;
use caviar_storage::jobs::JobRecord;
use rr_value::RRValue;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::AppState;
use crate::auth::RequireFull;
use crate::error::{ApiError, ApiJson, parse_id};
use crate::files_api::MAX_UPLOAD_BYTES;
use crate::uploads::{read_upload, with_files};

pub const TAG: &str = "debug";

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(start_debug))
        .routes(routes!(get_debug_job, stop_debug_job))
        .routes(routes!(advance_debug_job))
        .routes(routes!(preview_debug_job))
        // Debug starts may carry file uploads.
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
}

fn json_or_null(raw: &str) -> serde_json::Value {
    serde_json::from_str(raw).unwrap_or(serde_json::Value::Null)
}

fn definition_from_dto(dto: &WorkflowDefinitionDto) -> Result<WorkflowDefinition, ApiError> {
    serde_json::to_value(dto)
        .and_then(serde_json::from_value)
        .map_err(|e| ApiError::unprocessable("invalid_definition", e.to_string()))
}

async fn debug_job_dto(state: &AppState, job: &JobRecord) -> Result<DebugJobDto, ApiError> {
    let Some(debug_json) = job.debug_state_json.as_deref() else {
        return Err(ApiError::not_found("Debug session not found"));
    };
    let debug: DebugState = serde_json::from_str(debug_json).map_err(ApiError::internal)?;
    let results_map: HashMap<String, StoredNodeResult> =
        serde_json::from_str(&job.results_json).unwrap_or_default();
    let snapshot: Option<WorkflowDefinition> =
        serde_json::from_str(&job.workflow_snapshot_json).ok();

    let paused_node_id = debug
        .paused_node_id
        .clone()
        .or_else(|| (job.status == JobStatus::Failed).then(|| job.current_node_id.clone()));
    let paused_branch = paused_node_id
        .as_deref()
        .and_then(|id| results_map.get(id))
        .map(|r| r.branch.clone());
    let next_node_id = paused_node_id
        .as_deref()
        .and_then(|id| snapshot.as_ref()?.nodes.get(id))
        .and_then(|node| paused_branch.as_deref().and_then(|b| node.branches.get(b)))
        .cloned();
    let finished = job.status == JobStatus::DebugPaused && next_node_id.is_none();

    let mut breakpoints: Vec<String> = debug.breakpoints.into_iter().collect();
    breakpoints.sort();

    let files = state
        .workspaces
        .open_job(job.id)
        .list_files()
        .await
        .map_err(ApiError::internal)?;
    let workspace_files = files
        .into_iter()
        .map(|f| WorkspaceFileDto {
            name: f.name,
            rel_path: f.rel_path,
            size_bytes: f.size_bytes,
            modified_at: f.modified_at,
        })
        .collect();

    Ok(DebugJobDto {
        id: job.id,
        workflow_id: job.workflow_id,
        workflow_name: job.workflow_name.clone(),
        status: job.status,
        current_node_id: job.current_node_id.clone(),
        paused_node_id,
        paused_branch,
        next_node_id,
        finished,
        breakpoints,
        step_mode: debug.step_mode,
        bypass_dedup: debug.bypass_dedup,
        suppress_events: debug.suppress_events,
        input: json_or_null(&job.input_json),
        results: json_or_null(&job.results_json),
        trace: json_or_null(&job.trace_json),
        workflow_snapshot: json_or_null(&job.workflow_snapshot_json),
        waiting_prompt: job.waiting_prompt_json.as_deref().map(json_or_null),
        suppressed_events: debug.suppressed_events,
        workspace_files,
        last_error: job.last_error.clone(),
        created_at: job.created_at,
        updated_at: job.updated_at,
    })
}

/// Multipart form of a debug run: an optional `options` JSON field (`StartDebugRequest`) plus files.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct StartDebugForm {
    /// JSON encoding of `StartDebugRequest`.
    options: Option<String>,
    /// Saved under `uploads/` in the debug job workspace and listed in `$input.files`.
    #[schema(value_type = Vec<String>, format = Binary)]
    files: Vec<Vec<u8>>,
}

/// Starts an interactive Studio debug run. Debug runs never appear in the normal job queue
/// or job history, and respect client-supplied breakpoints, `bypass_dedup`, and `suppress_events`.
#[utoipa::path(post, path = "/workflows/{id}/debug", tag = TAG,
    params(("id" = Uuid, Path)),
    request_body(content(
        (StartDebugRequest = "application/json"),
        (StartDebugForm = "multipart/form-data"),
    )),
    responses(
        (status = 202, body = DebugJobDto),
        (status = 404, body = ApiErrorResponse),
        (status = 422, description = "Invalid input, or the workflow does not validate", body = ApiErrorResponse),
    ))]
async fn start_debug(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    request: Request,
) -> Result<(StatusCode, Json<DebugJobDto>), ApiError> {
    let workflow_id = parse_id(&id)?;
    let is_multipart = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("multipart/form-data"));

    let job = if is_multipart {
        let mut multipart = Multipart::from_request(request, &state)
            .await
            .map_err(|e| ApiError::new(e.status(), "invalid_upload", e.body_text()))?;
        let job_id = Uuid::now_v7();
        let workspace = state.workspaces.open_job(job_id);
        let result = async {
            let upload = read_upload(&mut multipart, &workspace, "options").await?;
            let req: StartDebugRequest = match upload.json {
                Some(v) => serde_json::from_value(v).map_err(|e| {
                    ApiError::unprocessable("invalid_input", format!("invalid `options`: {e}"))
                })?,
                None => StartDebugRequest::default(),
            };
            let input_json = with_files(req.input, &upload.files, "options.input")?;
            let input: RRValue = serde_json::from_value(input_json)
                .map_err(|e| ApiError::unprocessable("invalid_input", e.to_string()))?;
            let def_override = req
                .definition
                .as_ref()
                .map(definition_from_dto)
                .transpose()?;
            let debug = DebugState {
                breakpoints: req.breakpoints.into_iter().collect(),
                step_mode: req.step_mode,
                bypass_dedup: req.bypass_dedup,
                suppress_events: req.suppress_events,
                paused_node_id: None,
                suppressed_events: Vec::new(),
            };
            let mut prepared = state
                .engine
                .prepare_debug(workflow_id, def_override, &input, &debug)
                .await?;
            prepared.id = job_id;
            prepared.correlation_id = job_id;
            Ok::<_, ApiError>(state.engine.submit(&prepared).await?)
        }
        .await;
        if result.is_err() {
            let _ = workspace.delete_workspace().await;
        }
        result?
    } else {
        let has_body = request
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .is_none_or(|v| v != "0");
        let req = if has_body && request.headers().contains_key(header::CONTENT_TYPE) {
            ApiJson::<StartDebugRequest>::from_request(request, &state)
                .await?
                .0
        } else {
            StartDebugRequest::default()
        };
        let input: RRValue =
            serde_json::from_value(req.input.unwrap_or_else(|| serde_json::json!({})))
                .map_err(|e| ApiError::unprocessable("invalid_input", e.to_string()))?;
        let def_override = req
            .definition
            .as_ref()
            .map(definition_from_dto)
            .transpose()?;
        let debug = DebugState {
            breakpoints: req.breakpoints.into_iter().collect(),
            step_mode: req.step_mode,
            bypass_dedup: req.bypass_dedup,
            suppress_events: req.suppress_events,
            paused_node_id: None,
            suppressed_events: Vec::new(),
        };
        state
            .engine
            .start_debug(workflow_id, def_override, &input, &debug)
            .await?
    };

    tracing::info!(job_id = %job.id, %workflow_id, "debug session started");
    Ok((
        StatusCode::ACCEPTED,
        Json(debug_job_dto(&state, &job).await?),
    ))
}

/// Inspects an active Studio debug session (results, trace, workspace files, suppressed events).
#[utoipa::path(get, path = "/debug/jobs/{id}", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 200, body = DebugJobDto), (status = 404, body = ApiErrorResponse)))]
async fn get_debug_job(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<Json<DebugJobDto>, ApiError> {
    let job = state
        .engine
        .jobs()
        .get(parse_id(&id)?)
        .await?
        .filter(JobRecord::is_debug)
        .ok_or_else(|| ApiError::not_found("Debug session not found"))?;
    Ok(Json(debug_job_dto(&state, &job).await?))
}

/// Steps, continues, or re-runs the current node of a paused (or failed) debug session,
/// optionally hot-swapping an updated canvas definition.
#[utoipa::path(post, path = "/debug/jobs/{id}/advance", tag = TAG, params(("id" = Uuid, Path)),
    request_body = DebugAdvanceRequest,
    responses(
        (status = 202, body = DebugJobDto),
        (status = 404, body = ApiErrorResponse),
        (status = 409, body = ApiErrorResponse),
        (status = 422, body = ApiErrorResponse),
    ))]
async fn advance_debug_job(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<DebugAdvanceRequest>,
) -> Result<(StatusCode, Json<DebugJobDto>), ApiError> {
    let job_id = parse_id(&id)?;
    let def_override = req
        .definition
        .as_ref()
        .map(definition_from_dto)
        .transpose()?;
    let job = state
        .engine
        .debug_advance(
            job_id,
            req.action,
            def_override,
            req.breakpoints,
            req.bypass_dedup,
            req.suppress_events,
        )
        .await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(debug_job_dto(&state, &job).await?),
    ))
}

/// Evaluates the next (or requested) node's `{{ ... }}` templates against the debug session's
/// live results without executing the node.
#[utoipa::path(post, path = "/debug/jobs/{id}/preview", tag = TAG, params(("id" = Uuid, Path)),
    request_body = DebugPreviewRequest,
    responses(
        (status = 200, body = DebugPreviewResponse),
        (status = 404, body = ApiErrorResponse),
        (status = 422, body = ApiErrorResponse),
    ))]
async fn preview_debug_job(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<DebugPreviewRequest>,
) -> Result<Json<DebugPreviewResponse>, ApiError> {
    let job_id = parse_id(&id)?;
    let def_override = req
        .definition
        .as_ref()
        .map(definition_from_dto)
        .transpose()?;
    let preview = state
        .engine
        .debug_preview(job_id, def_override, req.node_id)
        .await?;
    Ok(Json(preview))
}

/// Stops and deletes a debug session and its workspace without writing to `job_history`.
#[utoipa::path(delete, path = "/debug/jobs/{id}", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = ApiErrorResponse)))]
async fn stop_debug_job(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let job_id = parse_id(&id)?;
    state.engine.stop_debug(job_id).await?;
    tracing::info!(%job_id, "debug session stopped");
    Ok(StatusCode::NO_CONTENT)
}
