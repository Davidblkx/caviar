//! Caviar HTTP server & workflow runtime entrypoint.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use caviar_core::{ConfigManager, TriggerScheduler, WorkflowEngine, WorkspaceManager};
use caviar_nodes::{
    NodeSecrets, ProtonSidecarClient, TelegramSenderConfig, TelegramSenderNode, build_ai_client,
    build_builtin_node_catalog_with_finance, build_builtin_trigger_catalog, load_protonmail_config,
    seed_default_workflow_if_empty,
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
    seed_default_workflow_if_empty(store.as_ref(), &config).await?;

    let documents_dir = config.storage.data_dir.join("documents");
    let ai_client = build_ai_client(&config, &secrets)?;
    let mut tg_cfg: TelegramSenderConfig = config
        .node_config(caviar_nodes::telegram_sender::NODE_ID)?
        .unwrap_or_default();
    if let Some(token) = &secrets.telegram_bot_token {
        tg_cfg.bot_token = token.clone();
    }
    if let Some(chat_id) = &secrets.telegram_chat_id {
        tg_cfg.chat_id = chat_id.clone();
    }
    let telegram_sender = if tg_cfg.bot_token.trim().is_empty() || tg_cfg.chat_id.trim().is_empty()
    {
        None
    } else {
        Some(Arc::new(TelegramSenderNode::from_config(tg_cfg)?))
    };

    let node_catalog = Arc::new(build_builtin_node_catalog_with_finance(
        &config,
        &secrets,
        store.clone(),
        documents_dir.clone(),
    )?);
    let engine = WorkflowEngine::new_dynamic(
        store.clone(),
        node_catalog.clone(),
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
    let trigger_catalog = Arc::new(build_builtin_trigger_catalog(proton_cfg));
    let scheduler = Arc::new(TriggerScheduler::new_dynamic(
        store.clone(),
        trigger_catalog.clone(),
        workspaces.clone(),
        enqueue_notify.clone(),
    ));

    let shutdown = CancellationToken::new();
    scheduler.start_dynamic_schedules(shutdown.clone()).await?;

    let worker_cancel = shutdown.clone();
    let worker_handle = tokio::spawn(async move {
        if let Err(err) = engine.run_worker(worker_cancel).await {
            tracing::error!(%err, "workflow worker terminated with error");
        }
    });

    let app_state = AppState {
        store,
        workspaces,
        documents_dir,
        node_catalog,
        trigger_catalog,
        scheduler,
        enqueue_notify,
        auth,
        proton_sidecar,
        ai_client,
        telegram_sender,
    };

    let addr: SocketAddr = format!("{}:{}", config.server.host, config.server.port).parse()?;
    let app = build_router(app_state, config.server.ui_dir.clone());

    tracing::info!(%addr, "starting caviar-server");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal(shutdown.clone()))
        .await?;

    shutdown.cancel();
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
