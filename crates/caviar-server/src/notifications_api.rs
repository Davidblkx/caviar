//! `/api/v1/notifications` and `/api/v1/devices/push`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::notifications::*;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;
use crate::auth::{AuthPrincipal, RequireFull, RequireRead};
use crate::error::{ApiError, ApiJson, ApiQuery, parse_id};

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_notifications))
        .routes(routes!(mark_all_notifications_read))
        .routes(routes!(mark_notification_read))
        .routes(routes!(delete_notification))
        .routes(routes!(list_push_devices, register_push_device))
        .routes(routes!(unregister_push_device))
}

#[utoipa::path(get, path = "/notifications", params(NotificationListQuery), responses((status = 200, body = NotificationListResponse)), tag = "notifications")]
async fn list_notifications(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<NotificationListQuery>,
) -> Result<Json<NotificationListResponse>, ApiError> {
    Ok(Json(state.notifications.list(&q).await?))
}

#[utoipa::path(post, path = "/notifications/{id}/read", params(("id" = Uuid, Path)), responses((status = 200, body = NotificationDto), (status = 404, body = ApiErrorResponse)), tag = "notifications")]
async fn mark_notification_read(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<Json<NotificationDto>, ApiError> {
    Ok(Json(state.notifications.mark_read(parse_id(&id)?).await?))
}

#[utoipa::path(post, path = "/notifications/read-all", responses((status = 200, body = MarkAllReadResponse)), tag = "notifications")]
async fn mark_all_notifications_read(
    State(state): State<AppState>,
    _: RequireFull,
) -> Result<Json<MarkAllReadResponse>, ApiError> {
    let updated = state.notifications.mark_all_read().await?;
    Ok(Json(MarkAllReadResponse { updated }))
}

#[utoipa::path(delete, path = "/notifications/{id}", params(("id" = Uuid, Path)), responses((status = 204), (status = 404, body = ApiErrorResponse)), tag = "notifications")]
async fn delete_notification(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.notifications.delete(parse_id(&id)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, path = "/devices/push", responses((status = 200, body = Vec<PushDeviceDto>)), tag = "notifications")]
async fn list_push_devices(
    State(state): State<AppState>,
    _: RequireRead,
) -> Result<Json<Vec<PushDeviceDto>>, ApiError> {
    Ok(Json(state.notifications.list_push_devices().await?))
}

/// Registers a UnifiedPush endpoint, or replaces the one of the same `client_device_id`.
/// Revoking the API token used here removes the device.
#[utoipa::path(post, path = "/devices/push", request_body = RegisterPushDeviceRequest, responses((status = 200, body = PushDeviceDto), (status = 422, body = ApiErrorResponse)), tag = "notifications")]
async fn register_push_device(
    State(state): State<AppState>,
    RequireFull(principal): RequireFull,
    ApiJson(req): ApiJson<RegisterPushDeviceRequest>,
) -> Result<Json<PushDeviceDto>, ApiError> {
    let token_id = match principal {
        AuthPrincipal::ApiToken { token_id, .. } => Some(token_id),
        AuthPrincipal::Session { .. } => None,
    };
    Ok(Json(
        state
            .notifications
            .register_push_device(token_id, req)
            .await?,
    ))
}

#[utoipa::path(delete, path = "/devices/push/{id}", params(("id" = Uuid, Path)), responses((status = 204), (status = 404, body = ApiErrorResponse)), tag = "notifications")]
async fn unregister_push_device(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .notifications
        .unregister_push_device(parse_id(&id)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
