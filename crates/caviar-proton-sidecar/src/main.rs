//! Entrypoint for the Proton Mail Bridge HTTP sidecar container.

use std::net::SocketAddr;
use std::sync::Arc;

use caviar_proton_sidecar::bridge::{BridgeController, CliBridgeController};
use caviar_proton_sidecar::imap::BridgeLocalImap;
use caviar_proton_sidecar::{SidecarState, build_router};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(env_filter).init();

    let bind_addr: SocketAddr = std::env::var("PROTON_SIDECAR_BIND")
        .unwrap_or_else(|_| "0.0.0.0:8090".to_string())
        .parse()?;
    let bridge_bin =
        std::env::var("PROTON_BRIDGE_BIN").unwrap_or_else(|_| "proton-bridge".to_string());
    let imap_host = std::env::var("PROTON_IMAP_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let imap_port: u16 = std::env::var("PROTON_IMAP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1143);
    let shared_token = std::env::var("CAVIAR_SIDECAR_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty());

    let bridge = Arc::new(CliBridgeController::new(
        bridge_bin,
        imap_host.clone(),
        imap_port,
    ));
    if let Err(err) = bridge.bootstrap().await {
        tracing::warn!(%err, "failed to bootstrap existing proton-bridge session; waiting for /auth");
    }

    let imap = Arc::new(BridgeLocalImap::new(imap_host, imap_port));
    let state = SidecarState {
        bridge: bridge.clone(),
        imap,
        shared_token,
    };

    let app = build_router(state);
    tracing::info!(%bind_addr, "starting caviar-proton-sidecar");
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    bridge.shutdown().await;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
    tracing::info!("proton sidecar shutdown signal received");
}
