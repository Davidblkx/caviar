//! `/api/v1/packages/*`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use caviar_core::domain::MutationCtx;
use caviar_protocol::packages::*;

use crate::AppState;
use crate::auth::{RequireFull, RequireRead};
use crate::error::{ApiError, ApiJson, ApiQuery, parse_id};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/packages", get(list).post(create))
        .route("/packages/{id}", get(fetch).put(update).delete(remove))
        .route("/packages/{id}/status", post(update_status))
}

async fn list(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<PackageListQuery>,
) -> Result<Json<Vec<PackageDto>>, ApiError> {
    Ok(Json(state.packages.find(&q).await?))
}

async fn fetch(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<PackageDto>, ApiError> {
    Ok(Json(state.packages.get(parse_id(&id)?).await?))
}

async fn create(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<CreatePackageRequest>,
) -> Result<(StatusCode, Json<PackageDto>), ApiError> {
    let dto = state.packages.create(req, &MutationCtx::api()).await?;
    Ok((StatusCode::CREATED, Json(dto)))
}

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
