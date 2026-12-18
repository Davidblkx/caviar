//! `/api/v1/types/*` and `/api/v1/type-folders/*`: Complex Types, global or local
//! to a workflow.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::types::{
    BatchCreateTypesRequest, CustomTypeDto, CustomTypeInput, MoveTypeFolderRequest,
    PromoteTypeRequest, TypeFolderDto, TypeFolderInput, TypeListQuery,
};
use caviar_storage::time;
use caviar_storage::type_folders::{TypeFolderRepo, TypeFolderRow};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;
use crate::auth::{RequireFull, RequireRead};
use crate::error::{ApiError, ApiJson, ApiQuery, parse_id};
use crate::workflows_api::{map_folder_write_err, require_folder_name};

pub const TAG: &str = "types";

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_types, create_type))
        .routes(routes!(batch_create_types))
        .routes(routes!(get_type, update_type, delete_type))
        .routes(routes!(type_schema))
        .routes(routes!(move_type_folder))
        .routes(routes!(promote_type))
        .routes(routes!(list_type_folders, create_type_folder))
        .routes(routes!(update_type_folder, delete_type_folder))
}

/// Complex Types, by name: the global ones, and with `workflow_id` also (or with
/// `local_only` just) that workflow's local types.
#[utoipa::path(get, path = "/types", tag = TAG, params(TypeListQuery),
    responses((status = 200, body = Vec<CustomTypeDto>)))]
async fn list_types(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(query): ApiQuery<TypeListQuery>,
) -> Result<Json<Vec<CustomTypeDto>>, ApiError> {
    Ok(Json(state.types.list_filtered(&query).await?))
}

/// Creates a type, global or (with `workflow_id`) local to a workflow. Nested `struct` fields
/// must refer to existing types, without cycles; a global type only to global ones.
#[utoipa::path(post, path = "/types", tag = TAG, request_body = CustomTypeInput,
    responses(
        (status = 201, body = CustomTypeDto),
        (status = 409, description = "Name already used in the folder or workflow", body = ApiErrorResponse),
        (status = 422, description = "Invalid fields, unknown reference or cycle", body = ApiErrorResponse),
    ))]
async fn create_type(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(input): ApiJson<CustomTypeInput>,
) -> Result<(StatusCode, Json<CustomTypeDto>), ApiError> {
    let dto = state.types.create(input).await?;
    tracing::info!(type_id = %dto.id, name = %dto.name, "custom type created");
    Ok((StatusCode::CREATED, Json(dto)))
}

/// Creates several types atomically. Items may nest each other through their placeholder
/// `client_id`; the response lists the created types in request order.
#[utoipa::path(post, path = "/types/batch", tag = TAG, request_body = BatchCreateTypesRequest,
    responses(
        (status = 201, body = Vec<CustomTypeDto>),
        (status = 409, description = "Name already used or duplicated in batch", body = ApiErrorResponse),
        (status = 422, description = "Invalid fields, unknown reference or cycle", body = ApiErrorResponse),
    ))]
async fn batch_create_types(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<BatchCreateTypesRequest>,
) -> Result<(StatusCode, Json<Vec<CustomTypeDto>>), ApiError> {
    let created = state.types.create_batch(req).await?;
    tracing::info!(count = created.len(), "custom types batch created");
    Ok((StatusCode::CREATED, Json(created)))
}

#[utoipa::path(get, path = "/types/{id}", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 200, body = CustomTypeDto), (status = 404, body = ApiErrorResponse)))]
async fn get_type(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<CustomTypeDto>, ApiError> {
    Ok(Json(state.types.get(parse_id(&id)?).await?))
}

/// Replaces a type (name, description, folder and fields). Leaving `folder_id` out moves it
/// to the root. A local type must be sent with its `workflow_id`, which cannot change.
#[utoipa::path(put, path = "/types/{id}", tag = TAG, params(("id" = Uuid, Path)),
    request_body = CustomTypeInput,
    responses(
        (status = 200, body = CustomTypeDto),
        (status = 404, body = ApiErrorResponse),
        (status = 409, body = ApiErrorResponse),
        (status = 422, body = ApiErrorResponse),
    ))]
async fn update_type(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(input): ApiJson<CustomTypeInput>,
) -> Result<Json<CustomTypeDto>, ApiError> {
    Ok(Json(state.types.update(parse_id(&id)?, input).await?))
}

/// Deletes a type. Refused while another type nests it; workflows using it as their input
/// type lose it.
#[utoipa::path(delete, path = "/types/{id}", tag = TAG, params(("id" = Uuid, Path)),
    responses(
        (status = 204),
        (status = 404, body = ApiErrorResponse),
        (status = 409, description = "Nested in another type", body = ApiErrorResponse),
    ))]
async fn delete_type(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&id)?;
    state.types.delete(id).await?;
    tracing::info!(type_id = %id, "custom type deleted");
    Ok(StatusCode::NO_CONTENT)
}

/// The type compiled to a self-contained JSON Schema (nested types inlined), as sent to
/// LLM structured-output APIs.
#[utoipa::path(get, path = "/types/{id}/schema", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 200, body = serde_json::Value), (status = 404, body = ApiErrorResponse)))]
async fn type_schema(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(state.types.json_schema(parse_id(&id)?).await?))
}

/// Moves a type to a folder without touching its contents.
#[utoipa::path(patch, path = "/types/{id}/folder", tag = TAG, params(("id" = Uuid, Path)),
    request_body = MoveTypeFolderRequest,
    responses(
        (status = 200, body = CustomTypeDto),
        (status = 404, body = ApiErrorResponse),
        (status = 409, description = "Name already used in the folder", body = ApiErrorResponse),
        (status = 422, description = "Unknown folder, or a workflow-local type", body = ApiErrorResponse),
    ))]
async fn move_type_folder(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<MoveTypeFolderRequest>,
) -> Result<Json<CustomTypeDto>, ApiError> {
    let id = parse_id(&id)?;
    Ok(Json(state.types.move_folder(id, req.folder_id).await?))
}

/// Makes a workflow-local type global, along with the local types it refers to. Returns the
/// promoted types, the requested one first.
#[utoipa::path(post, path = "/types/{id}/promote", tag = TAG, params(("id" = Uuid, Path)),
    request_body = PromoteTypeRequest,
    responses(
        (status = 200, body = Vec<CustomTypeDto>),
        (status = 404, body = ApiErrorResponse),
        (status = 409, description = "A name is already used in the target folder", body = ApiErrorResponse),
        (status = 422, description = "Already global, or unknown folder", body = ApiErrorResponse),
    ))]
async fn promote_type(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<PromoteTypeRequest>,
) -> Result<Json<Vec<CustomTypeDto>>, ApiError> {
    let id = parse_id(&id)?;
    let promoted = state.types.promote_to_global(id, req.folder_id).await?;
    tracing::info!(type_id = %id, count = promoted.len(), "custom types promoted to global");
    Ok(Json(promoted))
}

// ----------------------------------------------------------------- folders

fn folder_repo(state: &AppState) -> TypeFolderRepo {
    TypeFolderRepo::new(state.db.clone())
}

fn folder_dto(row: TypeFolderRow) -> TypeFolderDto {
    TypeFolderDto {
        id: row.id,
        name: row.name,
        parent_id: row.parent_id,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

/// Every type folder, by name. `parent_id` gives the tree.
#[utoipa::path(get, path = "/type-folders", tag = TAG,
    responses((status = 200, body = Vec<TypeFolderDto>)))]
async fn list_type_folders(
    State(state): State<AppState>,
    _: RequireRead,
) -> Result<Json<Vec<TypeFolderDto>>, ApiError> {
    let rows = folder_repo(&state).list().await?;
    Ok(Json(rows.into_iter().map(folder_dto).collect()))
}

#[utoipa::path(post, path = "/type-folders", tag = TAG, request_body = TypeFolderInput,
    responses(
        (status = 201, body = TypeFolderDto),
        (status = 409, description = "`duplicate_folder_name`", body = ApiErrorResponse),
        (status = 422, body = ApiErrorResponse),
    ))]
async fn create_type_folder(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(input): ApiJson<TypeFolderInput>,
) -> Result<(StatusCode, Json<TypeFolderDto>), ApiError> {
    let name = require_folder_name(&input.name)?;
    let row = folder_repo(&state)
        .create_checked(name, input.parent_id, time::now())
        .await
        .map_err(map_folder_write_err)?;
    state.types.notify_changed();
    Ok((StatusCode::CREATED, Json(folder_dto(row))))
}

/// Renames and/or moves a type folder.
#[utoipa::path(put, path = "/type-folders/{id}", tag = TAG, params(("id" = Uuid, Path)),
    request_body = TypeFolderInput,
    responses(
        (status = 200, body = TypeFolderDto),
        (status = 404, body = ApiErrorResponse),
        (status = 409, description = "`duplicate_folder_name`", body = ApiErrorResponse),
        (status = 422, body = ApiErrorResponse),
    ))]
async fn update_type_folder(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(input): ApiJson<TypeFolderInput>,
) -> Result<Json<TypeFolderDto>, ApiError> {
    let id = parse_id(&id)?;
    let name = require_folder_name(&input.name)?;
    let row = folder_repo(&state)
        .update_checked(id, name, input.parent_id, time::now())
        .await
        .map_err(map_folder_write_err)?;
    state.types.notify_changed();
    Ok(Json(folder_dto(row)))
}

/// Deletes a type folder. Its types and subfolders move up to its parent; where a name is
/// taken there, a type gets a `_2` suffix and a subfolder a ` (2)` suffix.
#[utoipa::path(delete, path = "/type-folders/{id}", tag = TAG, params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = ApiErrorResponse)))]
async fn delete_type_folder(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let deleted = folder_repo(&state)
        .delete_and_reparent(parse_id(&id)?, time::now())
        .await?;
    if !deleted {
        return Err(ApiError::not_found("Folder not found"));
    }
    state.types.notify_changed();
    Ok(StatusCode::NO_CONTENT)
}
