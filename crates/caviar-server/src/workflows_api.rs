//! `/api/v1/workflows/*`, `/api/v1/workflow-folders/*` and `/api/v1/events/emit`.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Path, Request, State};
use axum::http::{StatusCode, header};
use caviar_core::custom_types::copy_local_types;
use caviar_core::events::is_reserved;
use caviar_core::node::EmittedEvent;
use caviar_core::workflow::{WorkflowDefinition, WorkflowRecord, validate_workflow};
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::jobs::JobSummaryDto;
use caviar_protocol::workflows::*;
use caviar_storage::dedup::{DedupRepo, PROTON_READER_DEDUP_PREFIX};
use caviar_storage::workflow_folders::{FolderWriteError, WorkflowFolderRepo, WorkflowFolderRow};
use caviar_storage::workflows::{self, WorkflowRepo, WorkflowWriteError};
use caviar_storage::{StorageError, begin_write, custom_types, type_folders};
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
        .routes(routes!(duplicate_workflow))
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

/// Type id → `folder/name`, or just the name for types in the root or local to a workflow.
async fn type_names(state: &AppState) -> Result<HashMap<Uuid, String>, ApiError> {
    let mut conn = state.db.acquire().await.map_err(StorageError::from)?;
    let folders = type_folders::list_in(&mut conn).await?;
    let types = custom_types::list(&mut conn).await?;
    Ok(types
        .into_iter()
        .map(|ty| {
            let name = match ty.folder_id {
                Some(id) => format!("{}/{}", type_folders::folder_path(&folders, id), ty.name),
                None => ty.name,
            };
            (ty.id, name)
        })
        .collect())
}

fn summary(record: &WorkflowRecord, type_names: &HashMap<Uuid, String>) -> WorkflowSummaryDto {
    WorkflowSummaryDto {
        id: record.id,
        name: record.name.clone(),
        description: record.description.clone(),
        status: record.status,
        validation_errors: record.validation_errors.clone(),
        cron: record.cron.clone(),
        subscribed_events: record.subscribed_events.clone(),
        input_type_id: record.input_type_id,
        input_type_name: record
            .input_type_id
            .and_then(|id| type_names.get(&id).cloned()),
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

fn map_workflow_write_err(err: WorkflowWriteError) -> ApiError {
    match err {
        WorkflowWriteError::NotFound => ApiError::not_found("Workflow not found"),
        WorkflowWriteError::UnknownInputType(_)
        | WorkflowWriteError::InputTypeNotStruct(_)
        | WorkflowWriteError::InputTypeWrongWorkflow(_)
        | WorkflowWriteError::UnknownFolder(_) => {
            ApiError::unprocessable("invalid_input", err.to_string())
        }
        WorkflowWriteError::DuplicateName(_) => ApiError::new(
            StatusCode::CONFLICT,
            "duplicate_workflow_name",
            err.to_string(),
        ),
        WorkflowWriteError::Storage(e) => e.into(),
    }
}

pub(crate) fn map_folder_write_err(err: FolderWriteError) -> ApiError {
    match err {
        FolderWriteError::NotFound => ApiError::not_found("Folder not found"),
        FolderWriteError::UnknownParent(_) | FolderWriteError::Cycle => {
            ApiError::unprocessable("invalid_input", err.to_string())
        }
        FolderWriteError::DuplicateName(_) => ApiError::new(
            StatusCode::CONFLICT,
            "duplicate_folder_name",
            err.to_string(),
        ),
        FolderWriteError::Storage(e) => e.into(),
    }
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
    let type_names = type_names(&state).await?;
    let mut out = Vec::new();
    for row in repo(&state).list().await? {
        out.push(summary(
            &WorkflowRecord::from_row(row).map_err(ApiError::internal)?,
            &type_names,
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
    let record = build_record(&state, Uuid::now_v7(), input, now)?;
    let row = record.to_row().map_err(ApiError::internal)?;
    repo(&state)
        .create_checked(&row)
        .await
        .map_err(map_workflow_write_err)?;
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
    let id = parse_id(&id)?;
    let now = caviar_storage::time::now();
    let record = build_record(&state, id, input, now)?;
    let row = record.to_row().map_err(ApiError::internal)?;
    let updated = repo(&state)
        .update_checked(&row)
        .await
        .map_err(map_workflow_write_err)?;
    let record = WorkflowRecord::from_row(updated).map_err(ApiError::internal)?;
    tracing::info!(workflow_id = %record.id, status = %record.status, "workflow updated");
    Ok(Json(workflow_dto(&record)?))
}

/// Deletes a workflow, its local types and its seen-emails cache. Jobs already started keep running on their snapshot.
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
        state.types.notify_changed();
        tracing::info!(workflow_id = %id, "workflow deleted");
        // The workflow is gone either way: a leftover cache only takes space until it is cleared.
        let scope = format!("{PROTON_READER_DEDUP_PREFIX}{id}");
        if let Err(e) = DedupRepo::new(state.db.clone()).delete_scope(&scope).await {
            tracing::warn!(workflow_id = %id, error = %e, "could not clear the seen-emails cache");
        }
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("Workflow not found"))
    }
}

/// Copies a workflow and its local types, atomically. The copy is inactive, sits in the same
/// folder and refers to its own copies of the local types; global types stay shared.
#[utoipa::path(post, path = "/workflows/{id}/duplicate", tag = TAG,
    request_body = DuplicateWorkflowRequest, params(("id" = Uuid, Path)),
    responses(
        (status = 201, body = WorkflowDto),
        (status = 404, body = ApiErrorResponse),
        (status = 409, description = "`duplicate_workflow_name`", body = ApiErrorResponse),
    ))]
async fn duplicate_workflow(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<DuplicateWorkflowRequest>,
) -> Result<(StatusCode, Json<WorkflowDto>), ApiError> {
    let source_id = parse_id(&id)?;
    let mut tx = begin_write(&state.db).await.map_err(StorageError::from)?;
    let row = workflows::get_in(&mut tx, source_id)
        .await?
        .ok_or_else(|| ApiError::not_found("Workflow not found"))?;
    let mut copy = WorkflowRecord::from_row(row).map_err(ApiError::internal)?;

    let wanted = req.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
    copy.name = match wanted {
        Some(name) => {
            if workflows::name_exists_in(&mut tx, name, None).await? {
                return Err(map_workflow_write_err(WorkflowWriteError::DuplicateName(
                    name.to_owned(),
                )));
            }
            name.to_owned()
        }
        None => {
            let base = format!("Copy of {}", copy.name);
            let mut name = base.clone();
            let mut n = 2;
            while workflows::name_exists_in(&mut tx, &name, None).await? {
                name = format!("{base} ({n})");
                n += 1;
            }
            name
        }
    };
    copy.id = Uuid::now_v7();
    copy.status = WorkflowStatus::Inactive;
    copy.validation_errors = issues_of(&state, &copy);
    copy.created_at = caviar_storage::time::now();
    copy.updated_at = copy.created_at;

    // The types need their workflow to exist, and the workflow then refers to them.
    let row = copy.to_row().map_err(ApiError::internal)?;
    workflows::create_in(&mut tx, &row).await?;
    let ids = copy_local_types(&mut tx, source_id, copy.id, copy.created_at).await?;
    copy.remap_types(&ids);
    let row = copy.to_row().map_err(ApiError::internal)?;
    workflows::update_in(&mut tx, &row).await?;
    tx.commit().await.map_err(StorageError::from)?;
    if !ids.is_empty() {
        state.types.notify_changed();
    }
    tracing::info!(workflow_id = %copy.id, %source_id, "workflow duplicated");
    Ok((StatusCode::CREATED, Json(workflow_dto(&copy)?)))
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
    let updated = repo(&state)
        .move_folder_checked(id, req.folder_id, caviar_storage::time::now())
        .await
        .map_err(map_workflow_write_err)?;
    let record = WorkflowRecord::from_row(updated).map_err(ApiError::internal)?;
    Ok(Json(summary(&record, &type_names(&state).await?)))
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

pub(crate) fn require_folder_name(raw: &str) -> Result<String, ApiError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(ApiError::unprocessable(
            "invalid_input",
            "`name` must not be empty",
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
    let name = require_folder_name(&input.name)?;
    let row = folder_repo(&state)
        .create_checked(name, input.parent_id, caviar_storage::time::now())
        .await
        .map_err(map_folder_write_err)?;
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
    let name = require_folder_name(&input.name)?;
    let row = folder_repo(&state)
        .update_checked(id, name, input.parent_id, caviar_storage::time::now())
        .await
        .map_err(map_folder_write_err)?;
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
            "Only custom event names (not system.*, finance.*, packages.* or tickets.*) may be emitted",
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
