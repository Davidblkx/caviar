//! `GET /api/v1/stream`: live job and domain updates as Server-Sent Events.

use std::convert::Infallible;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::{Stream, StreamExt};
use tokio::sync::broadcast::error::RecvError;

use crate::AppState;
use crate::auth::RequireRead;
use caviar_protocol::sse::SseEvent;

/// Sent when a client fell behind and missed events: it should refetch what it shows.
pub const RESYNC_EVENT: &str = "resync";

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(stream))
}

#[utoipa::path(get, path = "/stream", responses((status = 200, description = "Server-sent events; each `data` is an SseEvent", content_type = "text/event-stream", body = SseEvent)), tag = "stream")]
async fn stream(
    State(state): State<AppState>,
    _auth: RequireRead,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.engine.sse().subscribe();
    let events = futures_util::stream::unfold(rx, |mut rx| async move {
        let event = match rx.recv().await {
            Ok(update) => Event::default()
                .event(update.name())
                .json_data(&update)
                .unwrap_or_else(|_| Event::default().event(RESYNC_EVENT).data("{}")),
            Err(RecvError::Lagged(missed)) => Event::default()
                .event(RESYNC_EVENT)
                .data(format!("{{\"missed\":{missed}}}")),
            Err(RecvError::Closed) => return None,
        };
        Some((Ok(event), rx))
    })
    .take_until(state.shutdown.clone().cancelled_owned());
    // Comment pings every 15 s keep proxies from closing idle streams.
    Sse::new(events).keep_alive(KeepAlive::default())
}
