use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use caviar_core::auth::PasswordVerifier;
use caviar_core::config::{ConfigStore, core_config_schema};
use caviar_core::env::AppEnv;
use caviar_core::events::EventCatalog;
use caviar_core::workflow::audit_workflows_on_startup;
use caviar_server::{AppState, CRATE_VERSION, build_router};
use caviar_storage::db::DB_FILE_NAME;
use caviar_storage::workflows::WorkflowRepo;
use tracing_subscriber::EnvFilter;

const ENV_WEB_DIR: &str = "CAVIAR_WEB_DIR";
const DEFAULT_WEB_DIR: &str = "web/dist";

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!("{err}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    tracing::info!(version = CRATE_VERSION, "caviar-server starting");

    let mut env = AppEnv::from_os_env()?;
    tracing::debug!(?env, "loaded environment");

    let registry = caviar_nodes::build_default_registry(caviar_server::http_client()?)?;
    tracing::info!(nodes = registry.len(), "built-in nodes registered");
    // Core settings first; nodes may add their own (a path is declared once).
    let mut schema = core_config_schema();
    for field in registry.collect_config_schemas() {
        if !schema.iter().any(|f| f.path == field.path) {
            schema.push(field);
        }
    }
    let config = ConfigStore::load_or_init(&env.data_folder, schema)?;
    tracing::info!(path = %config.file_path().display(), "configuration loaded");

    let static_dir = resolve_static_dir();
    match &static_dir {
        Some(dir) => tracing::info!(path = %dir.display(), "serving web UI"),
        None => tracing::warn!("no web UI build found; serving the API only"),
    }

    let db_path = env.data_folder.join(DB_FILE_NAME);
    let db = caviar_storage::connect_sqlite(&db_path).await?;
    tracing::info!(path = %db_path.display(), "database ready");

    // Hash the password once at boot; the plain text is dropped right after.
    let password = std::mem::take(&mut env.password);
    let verifier =
        tokio::task::spawn_blocking(move || PasswordVerifier::from_plain(&password)).await??;

    let invalidated = audit_workflows_on_startup(
        &WorkflowRepo::new(db.clone()),
        &registry,
        &EventCatalog::new(),
    )
    .await?;
    if invalidated > 0 {
        tracing::warn!(
            count = invalidated,
            "workflows marked invalid by the startup audit"
        );
    }

    let state = AppState::new(
        &env.data_folder,
        config,
        db,
        verifier,
        env.secure_cookies,
        registry,
    )?;
    let engine = state.engine.clone();
    let shutdown = state.shutdown.clone();
    let engine_handle = engine.start().await?;
    let app = build_router(state, static_dir);

    let listener = tokio::net::TcpListener::bind(env.bind_addr).await?;
    tracing::info!(addr = %listener.local_addr()?, "listening");
    // Connect info provides the client address for login rate limiting.
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal().await;
        shutdown.cancel();
    })
    .await?;

    // Let steps in flight finish (bounded) before the database closes.
    engine_handle.shutdown().await;

    tracing::info!("shut down cleanly");
    Ok(())
}

/// `CAVIAR_WEB_DIR` when set, otherwise `./web/dist` if it exists.
fn resolve_static_dir() -> Option<PathBuf> {
    match std::env::var(ENV_WEB_DIR) {
        Ok(dir) if !dir.trim().is_empty() => {
            let dir = PathBuf::from(dir);
            if !dir.is_dir() {
                tracing::warn!(path = %dir.display(), "{ENV_WEB_DIR} is not a directory");
                return None;
            }
            Some(dir)
        }
        _ => Some(PathBuf::from(DEFAULT_WEB_DIR)).filter(|dir| dir.is_dir()),
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!("failed to listen for Ctrl+C: {err}");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut sigterm) => {
                sigterm.recv().await;
            }
            Err(err) => {
                tracing::error!("failed to listen for SIGTERM: {err}");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutdown signal received");
}
