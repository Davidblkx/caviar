//! Caviar server: Axum HTTP API, static SPA serving and process wiring.

pub mod auth;
pub mod catalog_api;
pub mod config_api;
pub mod error;
pub mod files_api;
pub mod proton_api;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use caviar_core::auth::{LoginRateLimiter, PasswordVerifier};
use caviar_core::config::ConfigStore;
use caviar_core::events::EventCatalog;
use caviar_core::files::StoredFileService;
use caviar_core::node::NodeRegistry;
use caviar_core::workspace::WorkspaceManager;
use caviar_protocol::HealthResponse;
use caviar_storage::SqlitePool;
use caviar_storage::auth::AuthRepo;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use crate::auth::AuthState;
use crate::error::ApiError;

/// Version of this crate, as declared in the workspace manifest.
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Shared state handed to every request handler.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<ConfigStore>,
    pub db: SqlitePool,
    pub auth: Arc<AuthState>,
    /// Shared outbound HTTP client (rustls).
    pub http: reqwest::Client,
    pub files: Arc<StoredFileService>,
    pub workspaces: Arc<WorkspaceManager>,
    pub registry: Arc<NodeRegistry>,
    pub events: Arc<EventCatalog>,
}

impl AppState {
    pub fn new(
        data_folder: &Path,
        config: ConfigStore,
        db: SqlitePool,
        verifier: PasswordVerifier,
        secure_cookies: bool,
        registry: NodeRegistry,
    ) -> Result<Self, reqwest::Error> {
        install_crypto_provider();
        let http = reqwest::Client::builder()
            .user_agent(concat!("caviar/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            config: Arc::new(config),
            auth: Arc::new(AuthState {
                verifier,
                limiter: LoginRateLimiter::default(),
                repo: AuthRepo::new(db.clone()),
                secure_cookies,
            }),
            files: Arc::new(StoredFileService::new(data_folder, db.clone())),
            workspaces: Arc::new(WorkspaceManager::new(data_folder)),
            registry: Arc::new(registry),
            events: Arc::new(EventCatalog::new()),
            db,
            http,
        })
    }
}

/// Installs ring as the process-wide rustls provider (reqwest is built without one).
/// Safe to call repeatedly.
///
/// ring is the workspace-wide choice (smaller, no C/cmake build); its provider is deprecated
/// in rustls 0.23.48 only for lacking post-quantum key exchange, same as in the sidecar.
#[allow(deprecated)]
pub fn install_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Builds the HTTP router.
///
/// `/healthz` and `/api/*` are always JSON; an unknown `/api/*` path is a JSON 404. Every
/// other path is served from `static_dir` when it exists, falling back to its `index.html`
/// so client-side routes work on reload.
pub fn build_router(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let v1 = Router::new()
        .merge(auth::routes())
        .merge(config_api::routes())
        .merge(proton_api::routes())
        .merge(files_api::routes())
        .merge(catalog_api::routes());
    let api = Router::new().nest("/v1", v1).fallback(api_not_found);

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
    ApiError::not_found("Resource not found").into_response()
}
