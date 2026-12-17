//! `/api/v1/workflows/*`, `/api/v1/workflow-folders/*` and `/api/v1/events/emit`.

use axum::Json;
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Path, Request, State};
use axum::http::{StatusCode, header};
use caviar_core::events::is_reserved;
use caviar_core::node::EmittedEvent;
use caviar_core::workflow::{WorkflowDefinition, WorkflowRecord, validate_workflow};
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::jobs::JobSummaryDto;
use caviar_protocol::workflows::*;
use caviar_storage::workflow_folders::{WorkflowFolderRepo, WorkflowFolderRow};
use caviar_storage::workflows::WorkflowRepo;
use rr_value::RRValue;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::AppState;
use crate::auth::{RequireFull, RequireRead, RequireTrigger};
use crate::error::{ApiError, ApiJson, parse_id};
use crate::files_api::MAX_UPLOAD_BYTES;
use crate::jobs_api::job_summary;
use crate::uploads::{read_upload, with_files};

pub const TAG: &str = "workflows";

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_workflows, create_workflow))
        .routes(routes!(get_workflow, update_workflow, delete_workflow))
        .routes(routes!(move_workflow_folder))
        .routes(routes!(list_folders, create_folder))
        .routes(routes!(update_folder, delete_folder))
        .routes(routes!(validate))
        .routes(routes!(validate_draft))
        .routes(routes!(run_workflow))
        .routes(routes!(emit_event))
        // Runs may carry file uploads.
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
}

fn repo(state: &AppState) -> WorkflowRepo {
    WorkflowRepo::new(state.db.clone())
}

fn folder_repo(state: &AppState) -> WorkflowFolderRepo {
    WorkflowFolderRepo::new(state.db.clone())
}

fn definition_from_dto(dto: &WorkflowDefinitionDto) -> Result<WorkflowDefinition, ApiError> {
    serde_json::to_value(dto)
        .and_then(serde_json::from_value)
        .map_err(|e| ApiError::unprocessable("invalid_definition", e.to_string()))
}

fn definition_to_dto(definition: &WorkflowDefinition) -> Result<WorkflowDefinitionDto, ApiError> {
    serde_json::to_value(definition)
        .and_then(serde_json::from_value)
        .map_err(ApiError::internal)
}

fn summary(record: &WorkflowRecord) -> WorkflowSummaryDto {
    WorkflowSummaryDto {
        id: record.id,
        name: record.name.clone(),
        description: record.description.clone(),
        status: record.status,
        validation_errors: record.validation_errors.clone(),
        cron: record.cron.clone(),
        subscribed_events: record.subscribed_events.clone(),
        input_type_id: record.input_type_id,
        folder_id: record.folder_id,
        node_count: record.definition.nodes.len() as u32,
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

fn workflow_dto(record: &WorkflowRecord) -> Result<WorkflowDto, ApiError> {
    Ok(WorkflowDto {
        id: record.id,
        name: record.name.clone(),
        description: record.description.clone(),
        status: record.status,
        validation_errors: record.validation_errors.clone(),
        cron: record.cron.clone(),
        subscribed_events: record.subscribed_events.clone(),
        input_type_id: record.input_type_id,
        folder_id: record.folder_id,
        definition: definition_to_dto(&record.definition)?,
        created_at: record.created_at,
        updated_at: record.updated_at,
    })
}

fn issues_of(state: &AppState, record: &WorkflowRecord) -> Vec<ValidationIssue> {
    validate_workflow(
        &record.definition,
        record.cron.as_deref(),
        &record.subscribed_events,
        &state.registry,
        &state.events,
    )
    .err()
    .unwrap_or_default()
}

async fn load(state: &AppState, id: Uuid) -> Result<WorkflowRecord, ApiError> {
    let row = repo(state)
        .get(id)
        .await?
        .ok_or_else(|| ApiError::not_found("Workflow not found"))?;
    WorkflowRecord::from_row(row).map_err(ApiError::internal)
}

/// A workflow's input type must be a stored Complex Type.
async fn check_input_type(state: &AppState, input: &WorkflowInput) -> Result<(), ApiError> {
    match input.input_type_id {
        Some(id) if !state.types.exists(id).await? => Err(ApiError::unprocessable(
            "invalid_input",
            format!("`input_type_id` refers to unknown type {id}"),
        )),
        _ => Ok(()),
    }
}

/// A referenced folder (`field` of the request) must exist.
async fn check_folder(
    state: &AppState,
    field: &str,
    folder_id: Option<Uuid>,
) -> Result<(), ApiError> {
    match folder_id {
        Some(id) if folder_repo(state).get(id).await?.is_none() => Err(ApiError::unprocessable(
            "invalid_input",
            format!("`{field}` refers to unknown folder {id}"),
        )),
        _ => Ok(()),
    }
}

/// Workflow names are unique across all folders. Checked here rather than by a unique
/// index, so databases that already hold duplicates keep working.
async fn check_name(state: &AppState, name: &str, own_id: Option<Uuid>) -> Result<(), ApiError> {
    if repo(state).name_exists(name, own_id).await? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "duplicate_workflow_name",
            format!("A workflow named `{name}` already exists"),
        ));
    }
    Ok(())
}

/// Builds the record to store. A workflow may only be `active` when it is valid; drafts
/// keep their issues so the editor can show them.
fn build_record(
    state: &AppState,
    id: Uuid,
    input: WorkflowInput,
    created_at: chrono::DateTime<chrono::Utc>,
) -> Result<WorkflowRecord, ApiError> {
    let name = input.name.trim().to_owned();
    if name.is_empty() {
        return Err(ApiError::unprocessable(
            "invalid_input",
            "`name` must not be empty",
        ));
    }
    let mut record = WorkflowRecord {
        id,
        name,
        description: input.description.trim().to_owned(),
        status: input.status,
        validation_errors: Vec::new(),
        cron: input
            .cron
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty()),
        subscribed_events: input
            .subscribed_events
            .into_iter()
            .map(|e| e.trim().to_owned())
            .filter(|e| !e.is_empty())
            .collect(),
        input_type_id: input.input_type_id,
        folder_id: input.folder_id,
        definition: definition_from_dto(&input.definition)?,
        created_at,
        updated_at: caviar_storage::time::now(),
    };
    record.validation_errors = issues_of(state, &record);
    if record.status == WorkflowStatus::Active && !record.validation_errors.is_empty() {
        return Err(ApiError::unprocessable(
            "validation_failed",
            "Only a valid workflow can be active",
        )
        .with_details(serde_json::json!({ "issues": record.validation_errors })));
    }
    Ok(record)
}

/// Lists workflows by name.
#[utoipa::path(get, path = "/workflows", tag = TAG,
    responses((status = 200, body = Vec<WorkflowSummaryDto>)))]
async fn list_workflows(
    State(state): State<AppState>,
    _: RequireRead,
) -> Result<Json<Vec<WorkflowSummaryDto>>, ApiError> {
    let mut out = Vec::new();
    for row in repo(&state).list().await? {
        out.push(summary(
            &WorkflowRecord::from_row(row).map_err(ApiError::internal)?,
        ));
    }
    Ok(Json(out))
}

/// Creates a workflow. `active` requires a valid graph (`422` lists the issues).
#[utoipa::path(post, path = "/workflows", tag = TAG, request_body = WorkflowInput,
    responses(
        (status = 201, body = WorkflowDto),
        (status = 409, description = "`duplicate_workflow_name`", body = ApiErrorResponse),
        (status = 422, description = "Invalid input, or `active` with validation issues", body = ApiErrorResponse),
    ))]
async fn create_workflow(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(input): ApiJson<WorkflowInput>,
) -> Result<(StatusCode, Json<WorkflowDto>), ApiError> {
    let now = caviar_storage::time::now();
    check_input_type(&state, &input).await?;
    check_folder(&state, "folder_id", input.folder_id).await?;
    let record = build_record(&state, Uuid::now_v7(), input, now)?;
    check_name(&state, &record.name, None).await?;
    repo(&state)
        .create(&record.to_row().map_err(ApiError::internal)?)
        .await?;
    tracing::info!(workflow_id = %record.id, name = %record.name, status = %record.status, "workflow created");
    Ok((StatusCode::CREATED, Json(workflow_dto(&record)?)))
}

/// A workflow with its graph.
#[utoipa::path(get, path = "/workflows/{id}", tag = TAG,
    params(("id" = Uuid, Path)),
    responses((status = 200, body = WorkflowDto), (status = 404, body = ApiErrorResponse)))]
async fn get_workflow(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<WorkflowDto>, ApiError> {
    Ok(Json(workflow_dto(&load(&state, parse_id(&id)?).await?)?))
}

/// Replaces a workflow. Cron and event subscriptions apply from the next tick.
#[utoipa::path(put, path = "/workflows/{id}", tag = TAG, request_body = WorkflowInput,
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, body = WorkflowDto),
        (status = 404, body = ApiErrorResponse),
        (status = 409, description = "`duplicate_workflow_name`", body = ApiErrorResponse),
        (status = 422, body = ApiErrorResponse),
    ))]
async fn update_workflow(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(input): ApiJson<WorkflowInput>,
) -> Result<Json<WorkflowDto>, ApiError> {
    let current = load(&state, parse_id(&id)?).await?;
    check_input_type(&state, &input).await?;
    check_folder(&state, "folder_id", input.folder_id).await?;
    let record = build_record(&state, current.id, input, current.created_at)?;
    check_name(&state, &record.name, Some(current.id)).await?;
    if !repo(&state)
        .update(&record.to_row().map_err(ApiError::internal)?)
        .await?
    {
        return Err(ApiError::not_found("Workflow not found"));
    }
    tracing::info!(workflow_id = %record.id, status = %record.status, "workflow updated");
    Ok(Json(workflow_dto(&record)?))
}

/// Deletes a workflow. Jobs already started keep running on their snapshot.
#[utoipa::path(delete, path = "/workflows/{id}", tag = TAG,
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = ApiErrorResponse)))]
async fn delete_workflow(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&id)?;
    if repo(&state).delete(id).await? {
        tracing::info!(workflow_id = %id, "workflow deleted");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("Workflow not found"))
    }
}

/// Moves a workflow to a folder without touching its graph.
#[utoipa::path(patch, path = "/workflows/{id}/folder", tag = TAG,
    request_body = MoveWorkflowFolderRequest, params(("id" = Uuid, Path)),
    responses(
        (status = 200, body = WorkflowSummaryDto),
        (status = 404, body = ApiErrorResponse),
        (status = 422, body = ApiErrorResponse),
    ))]
async fn move_workflow_folder(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<MoveWorkflowFolderRequest>,
) -> Result<Json<WorkflowSummaryDto>, ApiError> {
    let id = parse_id(&id)?;
    check_folder(&state, "folder_id", req.folder_id).await?;
    // A missing workflow is reported by `load`.
    repo(&state)
        .set_folder(id, req.folder_id, caviar_storage::time::now())
        .await?;
    Ok(Json(summary(&load(&state, id).await?)))
}

// ----------------------------------------------------------------- folders

fn folder_dto(row: WorkflowFolderRow) -> WorkflowFolderDto {
    WorkflowFolderDto {
        id: row.id,
        name: row.name,
        parent_id: row.parent_id,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

/// Validates a folder's name and parent; returns the trimmed name.
async fn check_folder_input(
    state: &AppState,
    input: &WorkflowFolderInput,
    own_id: Option<Uuid>,
) -> Result<String, ApiError> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err(ApiError::unprocessable(
            "invalid_input",
            "`name` must not be empty",
        ));
    }
    check_folder(state, "parent_id", input.parent_id).await?;
    let folders = folder_repo(state);
    if let (Some(own), Some(parent)) = (own_id, input.parent_id)
        && folders.is_descendant(own, parent).await?
    {
        return Err(ApiError::unprocessable(
            "invalid_input",
            "Cannot move a folder into itself or one of its subfolders",
        ));
    }
    if folders
        .sibling_name_exists(input.parent_id, name, own_id)
        .await?
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "duplicate_folder_name",
            format!("A folder named `{name}` already exists here"),
        ));
    }
    Ok(name.to_owned())
}

/// Every workflow folder, by name. `parent_id` gives the tree.
#[utoipa::path(get, path = "/workflow-folders", tag = TAG,
    responses((status = 200, body = Vec<WorkflowFolderDto>)))]
async fn list_folders(
    State(state): State<AppState>,
    _: RequireRead,
) -> Result<Json<Vec<WorkflowFolderDto>>, ApiError> {
    let rows = folder_repo(&state).list().await?;
    Ok(Json(rows.into_iter().map(folder_dto).collect()))
}

#[utoipa::path(post, path = "/workflow-folders", tag = TAG, request_body = WorkflowFolderInput,
    responses(
        (status = 201, body = WorkflowFolderDto),
        (status = 409, description = "`duplicate_folder_name`", body = ApiErrorResponse),
        (status = 422, body = ApiErrorResponse),
    ))]
async fn create_folder(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(input): ApiJson<WorkflowFolderInput>,
) -> Result<(StatusCode, Json<WorkflowFolderDto>), ApiError> {
    let name = check_folder_input(&state, &input, None).await?;
    let now = caviar_storage::time::now();
    let row = WorkflowFolderRow {
        id: Uuid::now_v7(),
        name,
        parent_id: input.parent_id,
        created_at: now,
        updated_at: now,
    };
    folder_repo(&state).create(&row).await?;
    Ok((StatusCode::CREATED, Json(folder_dto(row))))
}

/// Renames and/or moves a folder.
#[utoipa::path(put, path = "/workflow-folders/{id}", tag = TAG,
    request_body = WorkflowFolderInput, params(("id" = Uuid, Path)),
    responses(
        (status = 200, body = WorkflowFolderDto),
        (status = 404, body = ApiErrorResponse),
        (status = 409, description = "`duplicate_folder_name`", body = ApiErrorResponse),
        (status = 422, body = ApiErrorResponse),
    ))]
async fn update_folder(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(input): ApiJson<WorkflowFolderInput>,
) -> Result<Json<WorkflowFolderDto>, ApiError> {
    let id = parse_id(&id)?;
    let folders = folder_repo(&state);
    let not_found = || ApiError::not_found("Folder not found");
    folders.get(id).await?.ok_or_else(not_found)?;
    let name = check_folder_input(&state, &input, Some(id)).await?;
    folders
        .update(id, &name, input.parent_id, caviar_storage::time::now())
        .await?;
    let row = folders.get(id).await?.ok_or_else(not_found)?;
    Ok(Json(folder_dto(row)))
}

/// Deletes a folder. Its workflows and subfolders move up to its parent; a subfolder whose
/// name is taken there gets a ` (2)` suffix.
#[utoipa::path(delete, path = "/workflow-folders/{id}", tag = TAG,
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = ApiErrorResponse)))]
async fn delete_folder(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let deleted = folder_repo(&state)
        .delete_and_reparent(parse_id(&id)?, caviar_storage::time::now())
        .await?;
    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("Folder not found"))
    }
}

/// Validates the stored workflow against the current node and event catalogs.
#[utoipa::path(post, path = "/workflows/{id}/validate", tag = TAG,
    params(("id" = Uuid, Path)),
    responses((status = 200, body = ValidationResultDto), (status = 404, body = ApiErrorResponse)))]
async fn validate(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<ValidationResultDto>, ApiError> {
    let record = load(&state, parse_id(&id)?).await?;
    let issues = issues_of(&state, &record);
    Ok(Json(ValidationResultDto {
        valid: issues.is_empty(),
        issues,
    }))
}

/// Validates an unsaved workflow (the studio's live diagnostics); nothing is stored.
#[utoipa::path(post, path = "/workflows/validate", tag = TAG, request_body = WorkflowInput,
    responses((status = 200, body = ValidationResultDto), (status = 422, body = ApiErrorResponse)))]
async fn validate_draft(
    State(state): State<AppState>,
    _: RequireRead,
    ApiJson(mut input): ApiJson<WorkflowInput>,
) -> Result<Json<ValidationResultDto>, ApiError> {
    // Only the graph and triggers matter here; an inactive draft is never refused.
    input.status = WorkflowStatus::Inactive;
    if input.name.trim().is_empty() {
        input.name = "draft".into();
    }
    let record = build_record(&state, Uuid::nil(), input, caviar_storage::time::now())?;
    Ok(Json(ValidationResultDto {
        valid: record.validation_errors.is_empty(),
        issues: record.validation_errors,
    }))
}

/// Multipart form of a run: an optional `input` JSON field plus files.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct RunWorkflowForm {
    /// JSON object used as `$input`.
    input: Option<String>,
    /// Saved under `uploads/` in the job workspace and listed in `$input.files`.
    #[schema(value_type = Vec<String>, format = Binary)]
    files: Vec<Vec<u8>>,
}

/// Starts a job now. Send JSON (`{ input }`), or `multipart/form-data` with an `input`
/// JSON field and files, which are saved in the job workspace before it starts and
/// listed in `$input.files`.
#[utoipa::path(post, path = "/workflows/{id}/run", tag = TAG,
    params(("id" = Uuid, Path)),
    request_body(content(
        (RunWorkflowRequest = "application/json"),
        (RunWorkflowForm = "multipart/form-data"),
    )),
    responses(
        (status = 202, body = JobSummaryDto),
        (status = 404, body = ApiErrorResponse),
        (status = 422, description = "Invalid input, or the workflow does not validate", body = ApiErrorResponse),
    ))]
async fn run_workflow(
    State(state): State<AppState>,
    _: RequireTrigger,
    Path(id): Path<String>,
    request: Request,
) -> Result<(StatusCode, Json<JobSummaryDto>), ApiError> {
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
        let mut job = state
            .engine
            .prepare_manual(workflow_id, &RRValue::empty_map())
            .await?;
        let workspace = state.workspaces.open_job(job.id);
        let result = async {
            let upload = read_upload(&mut multipart, &workspace, "input").await?;
            let input = with_files(upload.json, &upload.files, "input")?;
            job.input_json = input.to_string();
            Ok::<_, ApiError>(state.engine.submit(&job).await?)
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
        let body = if has_body && request.headers().contains_key(header::CONTENT_TYPE) {
            ApiJson::<RunWorkflowRequest>::from_request(request, &state)
                .await?
                .0
        } else {
            RunWorkflowRequest::default()
        };
        let input: RRValue =
            serde_json::from_value(body.input.unwrap_or_else(|| serde_json::json!({})))
                .map_err(|e| ApiError::unprocessable("invalid_input", e.to_string()))?;
        state.engine.trigger_manual(workflow_id, &input).await?
    };

    tracing::info!(job_id = %job.id, %workflow_id, "workflow run requested");
    Ok((StatusCode::ACCEPTED, Json(job_summary(&job))))
}

/// Emits a `custom.*` event; subscribed active workflows start.
#[utoipa::path(post, path = "/events/emit", tag = TAG, request_body = EmitEventRequest,
    responses((status = 200, body = EmitEventResponse), (status = 422, body = ApiErrorResponse)))]
async fn emit_event(
    State(state): State<AppState>,
    _: RequireTrigger,
    ApiJson(req): ApiJson<EmitEventRequest>,
) -> Result<Json<EmitEventResponse>, ApiError> {
    let name = req.name.trim();
    if name.is_empty() || is_reserved(name) {
        return Err(ApiError::unprocessable(
            "invalid_event",
            "Only custom event names (not system.*, finance.* or packages.*) may be emitted",
        ));
    }
    let data: RRValue = serde_json::from_value(req.data.unwrap_or_else(|| serde_json::json!({})))
        .map_err(|e| ApiError::unprocessable("invalid_input", e.to_string()))?;
    let spawned_job_ids = state
        .engine
        .emit_event(EmittedEvent::new(name, data))
        .await?;
    tracing::info!(
        event = name,
        spawned = spawned_job_ids.len(),
        "event emitted"
    );
    Ok(Json(EmitEventResponse { spawned_job_ids }))
}
