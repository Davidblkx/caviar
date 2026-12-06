//! Caviar HTTP server library: Axum `/api/v1/*` router, authentication service,
//! and static Dioxus SPA hosting.

pub mod api;
pub mod auth;
pub mod finance_api;

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use caviar_core::{NodeCatalog, TriggerCatalog, TriggerScheduler, WorkspaceManager};
use caviar_nodes::{AiClient, ProtonSidecarClient, TelegramSenderNode};
use caviar_storage::SqliteStore;
use tokio::sync::Notify;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

pub use auth::{AuthInitError, AuthService, SESSION_COOKIE_NAME};

/// Shared Axum application state.
#[derive(Clone)]
pub struct AppState {
    pub store: Arc<SqliteStore>,
    pub workspaces: Arc<WorkspaceManager>,
    pub documents_dir: PathBuf,
    pub node_catalog: Arc<NodeCatalog>,
    pub trigger_catalog: Arc<TriggerCatalog>,
    pub scheduler: Arc<TriggerScheduler>,
    pub enqueue_notify: Arc<Notify>,
    pub auth: Arc<AuthService>,
    pub proton_sidecar: Option<ProtonSidecarClient>,
    pub ai_client: AiClient,
    pub telegram_sender: Option<Arc<TelegramSenderNode>>,
}

/// Builds the complete Axum router with `/api/v1/*` routes and optional static SPA hosting.
pub fn build_router(state: AppState, ui_dir: Option<PathBuf>) -> Router {
    let mut app = Router::new().nest("/api/v1", api::router());

    if let Some(dir) = ui_dir.filter(|p| p.is_dir()) {
        let index_file = dir.join("index.html");
        tracing::info!(path = %dir.display(), "serving Dioxus static UI bundle");
        let spa_service = ServeDir::new(&dir).not_found_service(ServeFile::new(index_file));
        app = app.fallback_service(spa_service);
    }

    app.layer(TraceLayer::new_for_http()).with_state(state)
}
