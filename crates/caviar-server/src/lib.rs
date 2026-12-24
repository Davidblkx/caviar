//! Caviar server: Axum HTTP API, static SPA serving and process wiring.

pub mod auth;
pub mod catalog_api;
pub mod config_api;
pub mod debug_api;
pub mod error;
pub mod expression_assist;
pub mod files_api;
pub mod finance_api;
pub mod github_api;
pub mod jobs_api;
pub mod notifications_api;
pub mod openapi;
pub mod packages_api;
pub mod proton_api;
pub mod run_export;
pub mod sse_api;
pub mod tickets_api;
pub mod types_api;
pub mod uploads;
pub mod workflows_api;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use caviar_core::auth::{LoginRateLimiter, PasswordVerifier};
use caviar_core::config::ConfigStore;
use caviar_core::custom_types::CustomTypeService;
use caviar_core::engine::{Engine, EngineDeps};
use caviar_core::events::EventCatalog;
use caviar_core::files::StoredFileService;
use caviar_core::finance::FinanceService;
use caviar_core::node::{NodeRegistry, NodeServices};
use caviar_core::notifications::NotificationService;
use caviar_core::packages::PackageService;
use caviar_core::sse::SseHub;
use caviar_core::tickets::TicketService;
use caviar_core::workspace::WorkspaceManager;
use caviar_protocol::HealthResponse;
use caviar_storage::SqlitePool;
use caviar_storage::auth::AuthRepo;
use tokio_util::sync::CancellationToken;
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
    /// GitHub REST API root (tests point it at a mock server).
    pub github_api_base: String,
    /// Gemini REST API root for the expression assistant (tests point it at a mock server).
    pub gemini_api_base: String,
    pub files: Arc<StoredFileService>,
    pub workspaces: Arc<WorkspaceManager>,
    pub registry: Arc<NodeRegistry>,
    pub events: Arc<EventCatalog>,
    /// Job runner; [`Engine::start`] is called by `main`, not here.
    pub engine: Arc<Engine>,
    pub finance: Arc<FinanceService>,
    pub packages: Arc<PackageService>,
    pub tickets: Arc<TicketService>,
    pub types: Arc<CustomTypeService>,
    pub notifications: Arc<NotificationService>,
    /// Cancelled when the server starts shutting down, so long-lived responses (SSE) end
    /// and graceful shutdown is not held open by connected dashboards.
    pub shutdown: CancellationToken,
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
        let http = http_client()?;
        let config = Arc::new(config);
        let files = Arc::new(StoredFileService::new(data_folder, db.clone()));
        let workspaces = Arc::new(WorkspaceManager::new(data_folder));
        let registry = Arc::new(registry);
        let events = Arc::new(EventCatalog::new());
        let engine = Arc::new(Engine::new(EngineDeps {
            db: db.clone(),
            config: config.clone(),
            registry: registry.clone(),
            events: events.clone(),
            services: Arc::new(NodeServices {
                db: db.clone(),
                files: files.clone(),
                workspaces: workspaces.clone(),
            }),
            sse: SseHub::new(),
        }));
        let finance = engine.domain().finance.clone();
        let packages = engine.domain().packages.clone();
        let tickets = engine.domain().tickets.clone();
        let types = engine.domain().types.clone();
        let notifications = engine.domain().notifications.clone();
        Ok(Self {
            finance,
            packages,
            tickets,
            types,
            notifications,
            config,
            auth: Arc::new(AuthState {
                verifier,
                limiter: LoginRateLimiter::default(),
                repo: AuthRepo::new(db.clone()),
                secure_cookies,
            }),
            files,
            workspaces,
            registry,
            events,
            engine,
            shutdown: CancellationToken::new(),
            db,
            http,
            github_api_base: github_api::DEFAULT_API_BASE.to_owned(),
            gemini_api_base: caviar_nodes::gemini::GEMINI_API.to_owned(),
        })
    }
}

/// The HTTP client used by the server and by HTTP nodes (rustls with the ring provider).
pub fn http_client() -> Result<reqwest::Client, reqwest::Error> {
    install_crypto_provider();
    reqwest::Client::builder()
        .user_agent(concat!("caviar/", env!("CARGO_PKG_VERSION")))
        .build()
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
    let (v1, _) = openapi::v1_routes().split_for_parts();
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
