//! Caviar server: Axum HTTP API, static SPA serving and process wiring.

use std::path::PathBuf;
use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use caviar_core::config::ConfigStore;
use caviar_protocol::{ApiErrorResponse, HealthResponse};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

/// Version of this crate, as declared in the workspace manifest.
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Shared state handed to every request handler.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<ConfigStore>,
}

/// Builds the HTTP router.
///
/// `/healthz` and `/api/*` are always JSON; an unknown `/api/*` path is a JSON 404. Every
/// other path is served from `static_dir` when it exists, falling back to its `index.html`
/// so client-side routes work on reload.
pub fn build_router(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new().fallback(api_not_found);

    let router = Router::new()
        .route("/healthz", get(healthz))
        // The nested fallback covers `/api` and `/api/...`, but not the bare `/api/`.
        .route("/api/", any(api_not_found))
        .nest("/api", api);

    let router = match static_dir.filter(|dir| dir.is_dir()) {
        Some(dir) => {
            let index = dir.join("index.html");
            router.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)))
        }
        None => router.fallback(api_not_found),
    };

    router.layer(TraceLayer::new_for_http()).with_state(state)
}

async fn healthz() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".into(),
        version: CRATE_VERSION.into(),
    })
}

async fn api_not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(ApiErrorResponse {
            error: "Resource not found".into(),
            code: "not_found".into(),
            details: None,
        }),
    )
        .into_response()
}
