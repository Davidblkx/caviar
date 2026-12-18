//! `/api/v1/tickets/*`: real-world events and their tickets (not the pub/sub events under
//! `/api/v1/events`).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use caviar_core::domain::MutationCtx;
use caviar_protocol::ApiErrorResponse;
use caviar_protocol::tickets::*;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;
use crate::auth::{RequireFull, RequireRead};
use crate::error::{ApiError, ApiJson, ApiQuery, parse_id};

pub const TAG: &str = "tickets";

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_ticket_events, create_ticket_event))
        .routes(routes!(
            get_ticket_event,
            update_ticket_event,
            delete_ticket_event
        ))
        .routes(routes!(update_ticket_event_status))
        .routes(routes!(add_event_ticket))
        .routes(routes!(update_event_ticket, delete_event_ticket))
}

#[utoipa::path(get, path = "/tickets/events", params(TicketEventListQuery), responses((status = 200, body = Vec<TicketEventDto>)), tag = TAG)]
async fn list_ticket_events(
    State(state): State<AppState>,
    _: RequireRead,
    ApiQuery(q): ApiQuery<TicketEventListQuery>,
) -> Result<Json<Vec<TicketEventDto>>, ApiError> {
    Ok(Json(state.tickets.find(&q).await?))
}

#[utoipa::path(get, path = "/tickets/events/{id}", params(("id" = Uuid, Path)), responses((status = 200, body = TicketEventDto), (status = 404, body = ApiErrorResponse)), tag = TAG)]
async fn get_ticket_event(
    State(state): State<AppState>,
    _: RequireRead,
    Path(id): Path<String>,
) -> Result<Json<TicketEventDto>, ApiError> {
    Ok(Json(state.tickets.get(parse_id(&id)?).await?))
}

#[utoipa::path(post, path = "/tickets/events", request_body = CreateTicketEventRequest, responses((status = 201, body = TicketEventDto), (status = 422, body = ApiErrorResponse)), tag = TAG)]
async fn create_ticket_event(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<CreateTicketEventRequest>,
) -> Result<(StatusCode, Json<TicketEventDto>), ApiError> {
    let dto = state.tickets.create(req, &MutationCtx::api()).await?;
    Ok((StatusCode::CREATED, Json(dto)))
}

/// Replaces every field and the ticket list.
#[utoipa::path(put, path = "/tickets/events/{id}", params(("id" = Uuid, Path)), request_body = CreateTicketEventRequest, responses((status = 200, body = TicketEventDto), (status = 404, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = TAG)]
async fn update_ticket_event(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<UpdateTicketEventRequest>,
) -> Result<Json<TicketEventDto>, ApiError> {
    let id = parse_id(&id)?;
    Ok(Json(
        state.tickets.update(id, req, &MutationCtx::api()).await?,
    ))
}

/// Deletes an event with its tickets; their stored files are kept.
#[utoipa::path(delete, path = "/tickets/events/{id}", params(("id" = Uuid, Path)), responses((status = 204), (status = 404, body = ApiErrorResponse)), tag = TAG)]
async fn delete_ticket_event(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&id)?;
    state.tickets.delete(id, &MutationCtx::api()).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post, path = "/tickets/events/{id}/status", params(("id" = Uuid, Path)), request_body = UpdateTicketEventStatusRequest, responses((status = 200, body = TicketEventDto), (status = 404, body = ApiErrorResponse)), tag = TAG)]
async fn update_ticket_event_status(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<UpdateTicketEventStatusRequest>,
) -> Result<Json<TicketEventDto>, ApiError> {
    let id = parse_id(&id)?;
    Ok(Json(
        state
            .tickets
            .update_status(id, req.status, &MutationCtx::api())
            .await?,
    ))
}

#[utoipa::path(post, path = "/tickets/events/{id}/tickets", params(("id" = Uuid, Path)), request_body = EventTicketInput, responses((status = 201, body = EventTicketDto), (status = 404, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = TAG)]
async fn add_event_ticket(
    State(state): State<AppState>,
    _: RequireFull,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<EventTicketInput>,
) -> Result<(StatusCode, Json<EventTicketDto>), ApiError> {
    let id = parse_id(&id)?;
    let dto = state
        .tickets
        .add_ticket(id, req, &MutationCtx::api())
        .await?;
    Ok((StatusCode::CREATED, Json(dto)))
}

#[utoipa::path(put, path = "/tickets/events/{id}/tickets/{ticket_id}", params(("id" = Uuid, Path), ("ticket_id" = Uuid, Path)), request_body = EventTicketInput, responses((status = 200, body = EventTicketDto), (status = 404, body = ApiErrorResponse), (status = 422, body = ApiErrorResponse)), tag = TAG)]
async fn update_event_ticket(
    State(state): State<AppState>,
    _: RequireFull,
    Path((id, ticket_id)): Path<(String, String)>,
    ApiJson(req): ApiJson<EventTicketInput>,
) -> Result<Json<EventTicketDto>, ApiError> {
    let (id, ticket_id) = (parse_id(&id)?, parse_id(&ticket_id)?);
    Ok(Json(
        state
            .tickets
            .update_ticket(id, ticket_id, req, &MutationCtx::api())
            .await?,
    ))
}

#[utoipa::path(delete, path = "/tickets/events/{id}/tickets/{ticket_id}", params(("id" = Uuid, Path), ("ticket_id" = Uuid, Path)), responses((status = 204), (status = 404, body = ApiErrorResponse)), tag = TAG)]
async fn delete_event_ticket(
    State(state): State<AppState>,
    _: RequireFull,
    Path((id, ticket_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let (id, ticket_id) = (parse_id(&id)?, parse_id(&ticket_id)?);
    state
        .tickets
        .delete_ticket(id, ticket_id, &MutationCtx::api())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
