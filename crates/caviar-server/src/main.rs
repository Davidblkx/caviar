use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use caviar_core::config::{ConfigStore, core_config_schema};
use caviar_core::env::AppEnv;
use caviar_server::{AppState, CRATE_VERSION, build_router};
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

    let env = AppEnv::from_os_env()?;
    tracing::debug!(?env, "loaded environment");

    let config = ConfigStore::load_or_init(&env.data_folder, core_config_schema())?;
    tracing::info!(path = %config.file_path().display(), "configuration loaded");

    let static_dir = resolve_static_dir();
    match &static_dir {
        Some(dir) => tracing::info!(path = %dir.display(), "serving web UI"),
        None => tracing::warn!("no web UI build found; serving the API only"),
    }

    let state = AppState {
        config: Arc::new(config),
    };
    let app = build_router(state, static_dir);

    let listener = tokio::net::TcpListener::bind(env.bind_addr).await?;
    tracing::info!(addr = %listener.local_addr()?, "listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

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
