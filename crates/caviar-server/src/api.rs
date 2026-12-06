//! Versioned JSON REST API handlers under `/api/v1/*`.

use std::collections::HashMap;
use std::str::FromStr;

use axum::extract::FromRequest;
use axum::extract::{Multipart, Path, Query, Request, State};
use axum::http::header::{CONTENT_TYPE, SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use caviar_core::engine::now_epoch_ms;
use caviar_core::{
    HumanInputSubmitError, JobHistoryEntry, QueueJob, StoreError, TriggerError, TriggerKind,
    WorkflowStore, WorkspaceError, build_catalog_response, submit_job_human_input,
    validate_workflow_definition,
};
use caviar_nodes::SidecarClientError;
use caviar_protocol::{
    ApiErrorResponse, ApiTokenSummary, AuthKind, AuthMeResponse, CatalogResponse,
    CreateTokenRequest, CreateTokenResponse, HealthResponse, HistoryEntrySummary,
    HistoryListResponse, HistoryStatus, HumanInputRequest, HumanInputSubmitResponse, JobId,
    JobStatus, LoginRequest, ProtonAuthRequest, ProtonBridgeStatus, QueueJobSummary,
    TriggerRunResponse, TriggerRunStatus, TriggerSummary, UpsertWorkflowRequest,
    WorkflowDefinition, WorkflowRunResponse, WorkflowSummary, WorkspaceFileContentResponse,
    WorkspaceFilesResponse,
};
use serde::Deserialize;
use serde_json::{Map, Value as JsonValue};

use crate::AppState;
use crate::auth::{
    AuthenticatedCaller, LoginVerifyError, SessionOnlyCaller, extract_session_cookie, hash_token,
    to_token_summary,
};

/// Maximum bytes returned in a read-only workspace file preview.
const MAX_FILE_PREVIEW_BYTES: usize = 64 * 1024;

/// Builds the `/api/v1` router.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/auth/me", get(auth_me))
        .route("/tokens", get(list_tokens).post(create_token))
        .route("/tokens/{id}", delete(revoke_token))
        .route("/catalog", get(get_catalog))
        .route("/workflows", get(list_workflows).post(create_workflow))
        .route(
            "/workflows/{id}",
            get(get_workflow)
                .put(update_workflow)
                .delete(delete_workflow),
        )
        .route("/workflows/{id}/run", post(run_workflow))
        .route("/triggers", get(list_triggers))
        .route("/triggers/{id}/run", post(run_trigger))
        .route("/integrations/protonmail/status", get(proton_status))
        .route("/integrations/protonmail/auth", post(proton_auth))
        .route("/integrations/protonmail/logout", post(proton_logout))
        .route("/queue", get(list_queue))
        .route("/queue/{id}", get(get_queue_job).delete(cancel_queue_job))
        .route("/queue/{id}/files", get(list_job_files))
        .route("/queue/{id}/files/{*filename}", get(read_job_file))
        .route("/queue/{id}/retry", post(retry_queue_job))
        .route("/queue/{id}/submit", post(submit_queue_job_input))
        .route("/history", get(list_history))
        .nest("/finance", crate::finance_api::router())
        .fallback(api_not_found)
}

/// Unified API error response type.
pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    pub(crate) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub(crate) fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }

    pub(crate) fn not_found(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, msg)
    }

    pub(crate) fn internal(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, msg)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ApiErrorResponse {
                error: self.message,
            }),
        )
            .into_response()
    }
}

async fn api_not_found() -> ApiError {
    ApiError::not_found("API endpoint not found")
}

async fn healthz() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    })
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    let valid = state
        .auth
        .verify_password(&payload.password)
        .await
        .map_err(|err| match err {
            LoginVerifyError::PasswordNotConfigured => {
                ApiError::new(StatusCode::SERVICE_UNAVAILABLE, err.to_string())
            }
            LoginVerifyError::RateLimited => {
                ApiError::new(StatusCode::TOO_MANY_REQUESTS, err.to_string())
            }
            LoginVerifyError::Internal(msg) => {
                tracing::error!(error = %msg, "password verification internal error");
                ApiError::internal("authentication failed")
            }
        })?;

    if !valid {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "invalid password"));
    }

    let user_agent = headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(256).collect());

    let raw_token = state
        .auth
        .issue_session(&state.store, user_agent)
        .await
        .map_err(|err| {
            tracing::error!(%err, "failed to create browser session");
            ApiError::internal("failed to create session")
        })?;

    let cookie = state.auth.build_session_cookie(&raw_token);
    let mut response = Json(AuthMeResponse {
        authenticated: true,
        auth_kind: AuthKind::Session,
    })
    .into_response();

    if let Ok(cookie_header) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(SET_COOKIE, cookie_header);
    }

    Ok(response)
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(raw_token) = extract_session_cookie(&headers) {
        let _ = state
            .store
            .delete_session_by_hash(&hash_token(&raw_token))
            .await;
    }

    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(cookie_header) = HeaderValue::from_str(&state.auth.build_clear_cookie()) {
        response.headers_mut().insert(SET_COOKIE, cookie_header);
    }
    response
}

async fn auth_me(caller: AuthenticatedCaller) -> Json<AuthMeResponse> {
    Json(AuthMeResponse {
        authenticated: true,
        auth_kind: caller.kind,
    })
}

async fn list_tokens(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
) -> Result<Json<Vec<ApiTokenSummary>>, ApiError> {
    let records = state
        .store
        .list_api_tokens()
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(Json(records.into_iter().map(to_token_summary).collect()))
}

async fn create_token(
    _session: SessionOnlyCaller,
    State(state): State<AppState>,
    Json(payload): Json<CreateTokenRequest>,
) -> Result<(StatusCode, Json<CreateTokenResponse>), ApiError> {
    let name = payload.name.trim().to_string();
    if name.is_empty() || name.len() > 100 {
        return Err(ApiError::bad_request(
            "token name must be between 1 and 100 characters",
        ));
    }

    let (record, plaintext_token) = state
        .auth
        .create_api_token(&state.store, name, payload.expires_in_days)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;

    Ok((
        StatusCode::CREATED,
        Json(CreateTokenResponse {
            token: to_token_summary(record),
            plaintext_token,
        }),
    ))
}

async fn revoke_token(
    _session: SessionOnlyCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let revoked = state
        .store
        .revoke_api_token(&id, now_epoch_ms())
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;

    if revoked {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(format!(
            "active API token '{id}' not found"
        )))
    }
}

async fn get_catalog(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
) -> Json<CatalogResponse> {
    Json(build_catalog_response(
        &state.trigger_catalog,
        &state.node_catalog,
    ))
}

async fn list_workflows(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
) -> Result<Json<Vec<WorkflowSummary>>, ApiError> {
    let workflows = state
        .store
        .list_workflows()
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    let trigger_states = state
        .store
        .list_trigger_states()
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    let mut states_by_id: HashMap<_, _> = trigger_states
        .into_iter()
        .map(|s| (s.trigger_id.clone(), s))
        .collect();

    let summaries = workflows
        .into_iter()
        .map(|workflow| match states_by_id.remove(&workflow.id) {
            Some(rec) => WorkflowSummary {
                workflow,
                last_run_at_ms: rec.last_run_at_ms,
                last_status: rec.last_status,
                last_error: rec.last_error,
                cursor: rec.cursor,
            },
            None => WorkflowSummary {
                workflow,
                last_run_at_ms: None,
                last_status: TriggerRunStatus::Idle,
                last_error: None,
                cursor: JsonValue::Object(Map::new()),
            },
        })
        .collect();

    Ok(Json(summaries))
}

async fn get_workflow(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<WorkflowDefinition>, ApiError> {
    let workflow = state
        .store
        .get_workflow(&id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("workflow '{id}' not found")))?;
    Ok(Json(workflow))
}

async fn create_workflow(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Json(payload): Json<UpsertWorkflowRequest>,
) -> Result<(StatusCode, Json<WorkflowDefinition>), ApiError> {
    let id = payload
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| slugify_workflow_name(&payload.name));

    let now = now_epoch_ms();
    let candidate = WorkflowDefinition {
        id,
        name: payload.name.trim().to_string(),
        enabled: payload.enabled,
        version: 1,
        trigger: payload.trigger,
        steps: payload.steps,
        created_at_ms: now,
        updated_at_ms: now,
    };

    validate_workflow_definition(&candidate, &state.trigger_catalog, &state.node_catalog)
        .map_err(|err| ApiError::bad_request(err.to_string()))?;

    let created = state
        .store
        .create_workflow(&candidate)
        .await
        .map_err(|err| match err {
            StoreError::WorkflowAlreadyExists(id) => ApiError::new(
                StatusCode::CONFLICT,
                format!("workflow '{id}' already exists"),
            ),
            other => ApiError::internal(other.to_string()),
        })?;

    if let Err(err) = state.scheduler.sync_from_store().await {
        tracing::error!(%err, "failed to sync trigger scheduler after create_workflow");
    }

    Ok((StatusCode::CREATED, Json(created)))
}

async fn update_workflow(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<UpsertWorkflowRequest>,
) -> Result<Json<WorkflowDefinition>, ApiError> {
    let existing = state
        .store
        .get_workflow(&id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("workflow '{id}' not found")))?;

    let now = now_epoch_ms();
    let candidate = WorkflowDefinition {
        id: id.clone(),
        name: payload.name.trim().to_string(),
        enabled: payload.enabled,
        version: existing.version,
        trigger: payload.trigger,
        steps: payload.steps,
        created_at_ms: existing.created_at_ms,
        updated_at_ms: now,
    };

    validate_workflow_definition(&candidate, &state.trigger_catalog, &state.node_catalog)
        .map_err(|err| ApiError::bad_request(err.to_string()))?;

    let updated = state
        .store
        .update_workflow(&candidate)
        .await
        .map_err(|err| match err {
            StoreError::WorkflowNotFound(missing) => {
                ApiError::not_found(format!("workflow '{missing}' not found"))
            }
            other => ApiError::internal(other.to_string()),
        })?;

    if let Err(err) = state.scheduler.sync_from_store().await {
        tracing::error!(%err, "failed to sync trigger scheduler after update_workflow");
    }

    Ok(Json(updated))
}

async fn delete_workflow(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let deleted = state
        .store
        .delete_workflow(&id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;

    if !deleted {
        return Err(ApiError::not_found(format!("workflow '{id}' not found")));
    }

    if let Err(err) = state.scheduler.sync_from_store().await {
        tracing::error!(%err, "failed to sync trigger scheduler after delete_workflow");
    }

    Ok(StatusCode::NO_CONTENT)
}

async fn run_workflow(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<WorkflowRunResponse>, ApiError> {
    match state.scheduler.run_workflow_now(&id).await {
        Ok(report) => Ok(Json(WorkflowRunResponse {
            workflow_id: id,
            jobs_enqueued: report.jobs_enqueued,
            events_skipped: report.events_skipped,
        })),
        Err(TriggerError::NotFound(missing)) => Err(ApiError::not_found(format!(
            "workflow '{missing}' not found"
        ))),
        Err(err) => Err(ApiError::new(StatusCode::BAD_GATEWAY, err.to_string())),
    }
}

fn slugify_workflow_name(name: &str) -> String {
    let mut slug = String::new();
    let mut last_sep = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_sep = false;
        } else if !last_sep && !slug.is_empty() {
            slug.push('_');
            last_sep = true;
        }
    }
    let slug = slug.trim_matches('_').chars().take(48).collect::<String>();
    if slug.is_empty() {
        format!("wf_{}", now_epoch_ms())
    } else {
        slug
    }
}

async fn list_triggers(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
) -> Result<Json<Vec<TriggerSummary>>, ApiError> {
    let persisted = state
        .store
        .list_trigger_states()
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    let mut by_id: HashMap<_, _> = persisted
        .into_iter()
        .map(|s| (s.trigger_id.clone(), s))
        .collect();

    let summaries = state
        .scheduler
        .trigger_descriptors()
        .into_iter()
        .map(|(id, kind)| {
            let schedule = match kind {
                TriggerKind::Interval(d) => format!("every {}s", d.as_secs()),
                TriggerKind::ManualOnly => "manual_only".to_string(),
            };
            match by_id.remove(&id) {
                Some(rec) => TriggerSummary {
                    id,
                    schedule,
                    last_run_at_ms: rec.last_run_at_ms,
                    last_status: rec.last_status,
                    last_error: rec.last_error,
                    cursor: rec.cursor,
                },
                None => TriggerSummary {
                    id,
                    schedule,
                    last_run_at_ms: None,
                    last_status: TriggerRunStatus::Idle,
                    last_error: None,
                    cursor: JsonValue::Object(Map::new()),
                },
            }
        })
        .collect();

    Ok(Json(summaries))
}

async fn run_trigger(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<TriggerRunResponse>, ApiError> {
    match state.scheduler.run_trigger_now(&id).await {
        Ok(report) => Ok(Json(TriggerRunResponse {
            trigger_id: id,
            jobs_enqueued: report.jobs_enqueued,
            events_skipped: report.events_skipped,
        })),
        Err(TriggerError::NotFound(missing)) => Err(ApiError::not_found(format!(
            "trigger '{missing}' not found"
        ))),
        Err(err) => Err(ApiError::new(StatusCode::BAD_GATEWAY, err.to_string())),
    }
}

async fn proton_status(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
) -> Json<ProtonBridgeStatus> {
    let Some(sidecar) = &state.proton_sidecar else {
        return Json(ProtonBridgeStatus {
            configured: true,
            mode: "imap".to_string(),
            reachable: true,
            authenticated: true,
            account: None,
            imap_ready: true,
            error: None,
        });
    };

    match sidecar.status().await {
        Ok(status) => Json(status),
        Err(err) => Json(ProtonBridgeStatus {
            configured: true,
            mode: "sidecar".to_string(),
            reachable: false,
            authenticated: false,
            account: None,
            imap_ready: false,
            error: Some(err.to_string()),
        }),
    }
}

async fn proton_auth(
    _session: SessionOnlyCaller,
    State(state): State<AppState>,
    Json(payload): Json<ProtonAuthRequest>,
) -> Result<Json<ProtonBridgeStatus>, ApiError> {
    let Some(sidecar) = &state.proton_sidecar else {
        return Err(ApiError::bad_request(
            "Proton Mail HTTP sidecar is not configured (set triggers.protonmail_imap.sidecar_url)",
        ));
    };

    let status = sidecar
        .authenticate(&payload)
        .await
        .map_err(map_sidecar_err)?;
    Ok(Json(status))
}

async fn proton_logout(
    _session: SessionOnlyCaller,
    State(state): State<AppState>,
) -> Result<Json<ProtonBridgeStatus>, ApiError> {
    let Some(sidecar) = &state.proton_sidecar else {
        return Err(ApiError::bad_request(
            "Proton Mail HTTP sidecar is not configured",
        ));
    };

    let status = sidecar.logout().await.map_err(map_sidecar_err)?;
    Ok(Json(status))
}

fn map_sidecar_err(err: SidecarClientError) -> ApiError {
    match err {
        SidecarClientError::HttpStatus { status, message } => {
            let code = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
            ApiError::new(code, message)
        }
        SidecarClientError::Transport(err) => ApiError::new(
            StatusCode::BAD_GATEWAY,
            format!("cannot reach Proton Mail Bridge sidecar: {err}"),
        ),
    }
}

async fn list_queue(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
) -> Result<Json<Vec<QueueJobSummary>>, ApiError> {
    let jobs = state
        .store
        .list_queue_jobs()
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;
    Ok(Json(jobs.into_iter().map(to_queue_summary).collect()))
}

async fn get_queue_job(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<QueueJobSummary>, ApiError> {
    let job_id = parse_job_id(&id)?;
    let job = state
        .store
        .get_job(job_id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("queue job '{job_id}' not found")))?;

    Ok(Json(to_queue_summary(job)))
}

async fn list_job_files(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<WorkspaceFilesResponse>, ApiError> {
    let job_id = parse_job_id(&id)?;
    let exists = state
        .store
        .get_job(job_id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?
        .is_some();
    if !exists {
        return Err(ApiError::not_found(format!(
            "queue job '{job_id}' not found"
        )));
    }

    let files = state
        .workspaces
        .handle(job_id)
        .list_files()
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;

    Ok(Json(WorkspaceFilesResponse { job_id, files }))
}

async fn read_job_file(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path((id, filename)): Path<(String, String)>,
) -> Result<Json<WorkspaceFileContentResponse>, ApiError> {
    let job_id = parse_job_id(&id)?;
    let exists = state
        .store
        .get_job(job_id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?
        .is_some();
    if !exists {
        return Err(ApiError::not_found(format!(
            "queue job '{job_id}' not found"
        )));
    }

    let bytes = state
        .workspaces
        .handle(job_id)
        .read_bytes(&filename)
        .await
        .map_err(|err| match err {
            WorkspaceError::InvalidPath(p) => {
                ApiError::bad_request(format!("invalid workspace filename '{p}'"))
            }
            WorkspaceError::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound => {
                ApiError::not_found(format!("workspace file '{filename}' not found"))
            }
            other => ApiError::internal(other.to_string()),
        })?;

    let truncated = bytes.len() > MAX_FILE_PREVIEW_BYTES;
    let slice = if truncated {
        &bytes[..MAX_FILE_PREVIEW_BYTES]
    } else {
        &bytes[..]
    };
    let content = String::from_utf8_lossy(slice).into_owned();

    Ok(Json(WorkspaceFileContentResponse {
        job_id,
        filename,
        content,
        truncated,
    }))
}

async fn retry_queue_job(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<QueueJobSummary>, ApiError> {
    let job_id = parse_job_id(&id)?;
    let existing = state
        .store
        .get_job(job_id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("queue job '{job_id}' not found")))?;

    let retried = state
        .store
        .retry_dead_letter_job(job_id, now_epoch_ms())
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;

    if !retried {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "job '{job_id}' is in status '{}' and cannot be retried (must be dead_letter)",
                existing.status
            ),
        ));
    }

    state.enqueue_notify.notify_one();

    let updated = state
        .store
        .get_job(job_id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("queue job '{job_id}' not found")))?;

    Ok(Json(to_queue_summary(updated)))
}

/// Maximum single uploaded file size (15 MiB) for human-in-the-loop submissions.
const MAX_UPLOAD_FILE_BYTES: usize = 15 * 1024 * 1024;

async fn submit_queue_job_input(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
    req: Request,
) -> Result<Json<HumanInputSubmitResponse>, ApiError> {
    let job_id = parse_job_id(&id)?;
    let existing = state
        .store
        .get_job(job_id)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("queue job '{job_id}' not found")))?;

    if existing.status != JobStatus::WaitingInput {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "job '{job_id}' is in status '{}', expected 'waiting_input'",
                existing.status
            ),
        ));
    }

    let content_type = req
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut fields = Map::new();
    let mut uploaded_files: Vec<String> = Vec::new();

    if content_type.starts_with("multipart/form-data") {
        let mut multipart = Multipart::from_request(req, &state)
            .await
            .map_err(|err| ApiError::bad_request(format!("invalid multipart payload: {err}")))?;
        let workspace = state
            .workspaces
            .open(job_id)
            .await
            .map_err(|err| ApiError::internal(err.to_string()))?;

        while let Some(field) = multipart.next_field().await.map_err(|err| {
            ApiError::bad_request(format!("failed to read multipart field: {err}"))
        })? {
            let field_name = field.name().unwrap_or("").to_string();
            if let Some(raw_filename) = field.file_name().map(ToString::to_string) {
                let bytes = field.bytes().await.map_err(|err| {
                    ApiError::bad_request(format!("failed to read uploaded file: {err}"))
                })?;
                if bytes.is_empty() {
                    continue;
                }
                if bytes.len() > MAX_UPLOAD_FILE_BYTES {
                    return Err(ApiError::bad_request(format!(
                        "uploaded file '{raw_filename}' exceeds 15 MiB limit"
                    )));
                }
                let safe_name = sanitize_uploaded_filename(&raw_filename, uploaded_files.len());
                workspace
                    .write_bytes(&safe_name, &bytes)
                    .await
                    .map_err(|err| ApiError::internal(err.to_string()))?;
                uploaded_files.push(safe_name);
            } else if field_name == "fields_json" {
                let text = field.text().await.map_err(|err| {
                    ApiError::bad_request(format!("failed to read fields_json: {err}"))
                })?;
                if !text.trim().is_empty() {
                    let parsed: JsonValue = serde_json::from_str(&text).map_err(|err| {
                        ApiError::bad_request(format!("invalid fields_json: {err}"))
                    })?;
                    if let JsonValue::Object(map) = parsed {
                        fields.extend(map);
                    }
                }
            } else if !field_name.is_empty() {
                let text = field.text().await.map_err(|err| {
                    ApiError::bad_request(format!("failed to read field '{field_name}': {err}"))
                })?;
                fields.insert(field_name, JsonValue::String(text));
            }
        }
    } else {
        let Json(body) = Json::<JsonValue>::from_request(req, &state)
            .await
            .map_err(|err| ApiError::bad_request(format!("invalid JSON body: {err}")))?;
        if let Some(obj) = body.get("fields").and_then(JsonValue::as_object) {
            fields.extend(obj.clone());
        } else if let JsonValue::Object(obj) = body {
            fields.extend(obj);
        }
    }

    let step_output = serde_json::json!({
        "files": uploaded_files,
        "fields": JsonValue::Object(fields),
        "submitted_at_ms": now_epoch_ms(),
    });

    let remaining = submit_job_human_input(
        state.store.as_ref(),
        state.workspaces.as_ref(),
        state.enqueue_notify.as_ref(),
        job_id,
        step_output,
    )
    .await
    .map_err(|err| match err {
        HumanInputSubmitError::NotFound(_) => {
            ApiError::not_found(format!("queue job '{job_id}' not found"))
        }
        HumanInputSubmitError::InvalidStatus { .. } => {
            ApiError::new(StatusCode::CONFLICT, err.to_string())
        }
        other => ApiError::internal(other.to_string()),
    })?;

    Ok(Json(HumanInputSubmitResponse {
        job_id,
        completed: remaining.is_none(),
        files: uploaded_files,
    }))
}

fn sanitize_uploaded_filename(raw: &str, index: usize) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw).trim();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('.');
    if trimmed.is_empty() {
        format!("upload_{index}.bin")
    } else {
        trimmed.chars().take(120).collect()
    }
}

async fn cancel_queue_job(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let job_id = parse_job_id(&id)?;
    let cancelled = state
        .store
        .cancel_job(job_id, "cancelled via API", now_epoch_ms())
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;

    if !cancelled {
        return Err(ApiError::not_found(format!(
            "queue job '{job_id}' not found"
        )));
    }

    if let Err(err) = state.workspaces.delete_workspace(job_id).await {
        tracing::warn!(%job_id, %err, "failed to delete workspace for cancelled job");
    }

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct HistoryQuery {
    topic: Option<String>,
    status: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
}

async fn list_history(
    _caller: AuthenticatedCaller,
    State(state): State<AppState>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<HistoryListResponse>, ApiError> {
    let topic = query
        .topic
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let status = match query
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(HistoryStatus::from_str(raw).map_err(ApiError::bad_request)?),
        None => None,
    };

    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let offset = query.offset.unwrap_or(0);

    let entries = state
        .store
        .list_history_filtered(topic, status, limit, offset)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))?;

    Ok(Json(HistoryListResponse {
        items: entries.into_iter().map(to_history_summary).collect(),
        limit,
        offset,
    }))
}

fn parse_job_id(raw: &str) -> Result<JobId, ApiError> {
    JobId::from_str(raw).map_err(|_| ApiError::bad_request(format!("invalid job id '{raw}'")))
}

fn to_queue_summary(job: QueueJob) -> QueueJobSummary {
    let input_request = job
        .input_request
        .and_then(|val| serde_json::from_value::<HumanInputRequest>(val).ok());
    QueueJobSummary {
        id: job.id,
        topic: job.topic,
        workflow_name: job.workflow_name,
        step_index: job.step_index,
        current_node_id: job.current_node_id,
        status: job.status,
        attempt: job.attempt,
        max_attempts: job.max_attempts,
        next_run_at_ms: job.next_run_at_ms,
        trigger_source: job.trigger_source,
        metadata: job.metadata,
        node_trace: job.node_trace,
        last_error: job.last_error,
        input_request,
        created_at_ms: job.created_at_ms,
        updated_at_ms: job.updated_at_ms,
    }
}

fn to_history_summary(entry: JobHistoryEntry) -> HistoryEntrySummary {
    HistoryEntrySummary {
        id: entry.id,
        topic: entry.topic,
        workflow_name: entry.workflow_name,
        status: entry.status,
        trigger_source: entry.trigger_source,
        summary: entry.summary,
        node_trace: entry.node_trace,
        started_at_ms: entry.started_at_ms,
        finished_at_ms: entry.finished_at_ms,
    }
}
