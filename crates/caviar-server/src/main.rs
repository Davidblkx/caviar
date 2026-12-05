//! Caviar HTTP server & workflow runtime entrypoint.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::routing::get;
use axum::{Json, Router};
use caviar_core::{ConfigManager, WorkflowEngine, WorkflowRegistry, WorkspaceManager};
use caviar_protocol::HealthResponse;
use caviar_storage::SqliteStore;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config_path = std::env::var_os("CAVIAR_CONFIG").map(PathBuf::from);
    let manager = ConfigManager::new(config_path, false)?;
    let config = manager.load()?;

    let env_filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(config.server.log_level.clone()));
    tracing_subscriber::fmt().with_env_filter(env_filter).init();

    let store = Arc::new(SqliteStore::connect(&config.storage.database_path()).await?);
    let workspaces = Arc::new(WorkspaceManager::new(config.storage.workspace_root()));
    let registry = Arc::new(WorkflowRegistry::new());
    let engine = WorkflowEngine::new(store, registry, workspaces, config.worker.clone());

    let shutdown = CancellationToken::new();
    let worker_cancel = shutdown.clone();
    let worker_handle = tokio::spawn(async move {
        if let Err(err) = engine.run_worker(worker_cancel).await {
            tracing::error!(%err, "workflow worker terminated with error");
        }
    });

    let addr: SocketAddr = format!("{}:{}", config.server.host, config.server.port).parse()?;
    let app = Router::new().route("/api/v1/healthz", get(healthz));

    tracing::info!(%addr, "starting caviar-server");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal(shutdown.clone()))
        .await?;

    shutdown.cancel();
    let _ = worker_handle.await;

    Ok(())
}

async fn healthz() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    })
}

async fn shutdown_signal(cancel: CancellationToken) {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(%err, "failed to listen for ctrl-c signal");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(err) => {
                tracing::error!(%err, "failed to listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }

    tracing::info!("shutdown signal received");
    cancel.cancel();
}
