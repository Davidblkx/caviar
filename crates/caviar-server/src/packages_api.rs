//! `/api/v1/packages/*`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use caviar_core::domain::MutationCtx;
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::packages::*;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;
use crate::auth::{RequireFull, RequireRead};
use crate::error::{ApiError, ApiJson, ApiQuery, parse_id};

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(fetch, update, remove))
        .routes(routes!(update_status))
}

#[utoipa::path(get, path = "/packages", params(PackageListQuery), responses((status = 200, body = Vec<PackageDto>)), tag = "packages")]
async fn list(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<PackageListQuery>,
) -> Result<Json<Vec<PackageDto>>, ApiError> {
    Ok(Json(state.packages.find(&q).await?))
}

#[utoipa::path(get, path = "/packages/{id}", params(("id" = Uuid, Path)), responses((status = 200, body = PackageDto), (status = 404, body = ApiErrorResponse)), tag = "packages")]
async fn fetch(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<PackageDto>, ApiError> {
    Ok(Json(state.packages.get(parse_id(&id)?).await?))
}

#[utoipa::path(post, path = "/packages", request_body = CreatePackageRequest, responses((status = 201, body = PackageDto), (status = 422, body = ApiErrorResponse)), tag = "packages")]
async fn create(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<CreatePackageRequest>,
) -> Result<(StatusCode, Json<PackageDto>), ApiError> {
    let dto = state.packages.create(req, &MutationCtx::api()).await?;
    Ok((StatusCode::CREATED, Json(dto)))
}

#[utoipa::path(put, path = "/packages/{id}", params(("id" = Uuid, Path)), request_body = CreatePackageRequest, responses((status = 200, body = PackageDto), (status = 404, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = "packages")]
async fn update(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<UpdatePackageRequest>,
) -> Result<Json<PackageDto>, ApiError> {
    Ok(Json(
        state
            .packages
            .update(parse_id(&id)?, req, &MutationCtx::api())
            .await?,
    ))
}

#[utoipa::path(post, path = "/packages/{id}/status", params(("id" = Uuid, Path)), request_body = UpdatePackageStatusRequest, responses((status = 200, body = PackageDto), (status = 404, body = ApiErrorResponse)), tag = "packages")]
async fn update_status(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<UpdatePackageStatusRequest>,
) -> Result<Json<PackageDto>, ApiError> {
    Ok(Json(
        state
            .packages
            .update_status(
                parse_id(&id)?,
                req.status,
                req.delivered_at,
                &MutationCtx::api(),
            )
            .await?,
    ))
}

#[utoipa::path(delete, path = "/packages/{id}", params(("id" = Uuid, Path)), responses((status = 204), (status = 404, body = ApiErrorResponse)), tag = "packages")]
async fn remove(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .packages
        .delete(parse_id(&id)?, &MutationCtx::api())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
