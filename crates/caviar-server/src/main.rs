//! Caviar HTTP server & workflow runtime entrypoint.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use caviar_core::{
    ConfigManager, TriggerScheduler, WorkflowEngine, WorkflowRegistry, WorkspaceManager,
};
use caviar_nodes::{
    NodeSecrets, ProtonMailImapTrigger, ProtonSidecarClient, build_ev_invoice_workflow,
    load_protonmail_config,
};
use caviar_server::{AppState, AuthService, build_router};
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

    let auth = Arc::new(AuthService::new(
        config.password.as_deref(),
        config.server.cookie_secure,
    )?);

    let store = Arc::new(SqliteStore::connect(&config.storage.database_path()).await?);
    let workspaces = Arc::new(WorkspaceManager::new(config.storage.workspace_root()));

    let secrets = NodeSecrets::from_env();
    let mut registry = WorkflowRegistry::new();
    let ev_workflow = build_ev_invoice_workflow(&config, &secrets)?;
    registry.register(ev_workflow)?;
    let registry = Arc::new(registry);

    let engine = WorkflowEngine::new(
        store.clone(),
        registry.clone(),
        workspaces.clone(),
        config.worker.clone(),
    );
    let enqueue_notify = engine.enqueue_notify();

    let proton_cfg = load_protonmail_config(&config, &secrets)?;
    let proton_sidecar = if proton_cfg.sidecar_url.trim().is_empty() {
        None
    } else {
        Some(ProtonSidecarClient::new(
            proton_cfg.sidecar_url.clone(),
            proton_cfg.sidecar_token.clone(),
        ))
    };
    let mut scheduler = TriggerScheduler::new(
        store.clone(),
        registry,
        workspaces.clone(),
        enqueue_notify.clone(),
    );
    scheduler.register(Arc::new(ProtonMailImapTrigger::from_config(proton_cfg)));
    let scheduler = Arc::new(scheduler);

    let shutdown = CancellationToken::new();
    let trigger_handles = scheduler.spawn_all(shutdown.clone());

    let worker_cancel = shutdown.clone();
    let worker_handle = tokio::spawn(async move {
        if let Err(err) = engine.run_worker(worker_cancel).await {
            tracing::error!(%err, "workflow worker terminated with error");
        }
    });

    let app_state = AppState {
        store,
        workspaces,
        scheduler,
        enqueue_notify,
        auth,
        proton_sidecar,
    };

    let addr: SocketAddr = format!("{}:{}", config.server.host, config.server.port).parse()?;
    let app = build_router(app_state, config.server.ui_dir.clone());

    tracing::info!(%addr, "starting caviar-server");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal(shutdown.clone()))
        .await?;

    shutdown.cancel();
    for handle in trigger_handles {
        let _ = handle.await;
    }
    let _ = worker_handle.await;

    Ok(())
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
