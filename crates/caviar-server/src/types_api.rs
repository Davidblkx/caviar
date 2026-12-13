//! `/api/v1/types/*`: global Complex Types.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::types::{BatchCreateTypesRequest, CustomTypeDto, CustomTypeInput};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;
use crate::auth::{RequireFull, RequireRead};
use crate::error::{ApiError, ApiJson, parse_id};

pub const TAG: &str = "types";

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_types, create_type))
        .routes(routes!(batch_create_types))
        .routes(routes!(get_type, update_type, delete_type))
        .routes(routes!(type_schema))
}

/// Every Complex Type, by name.
#[utoipa::path(get, path = "/types", tag = TAG,
    responses((status = 200, body = Vec<CustomTypeDto>)))]
async fn list_types(
    State(state): State<AppState>,
    _: RequireRead,
) -> Result<Json<Vec<CustomTypeDto>>, ApiError> {
    Ok(Json(state.types.list().await?))
}

/// Creates a type. Nested `struct` fields must refer to existing types, without cycles.
#[utoipa::path(post, path = "/types", tag = TAG, request_body = CustomTypeInput,
    responses(
        (status = 201, body = CustomTypeDto),
        (status = 409, description = "Name already used", body = ApiErrorResponse),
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

/// Replaces a type (name, description and fields).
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
