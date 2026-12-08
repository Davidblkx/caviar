//! Session-only proxy to the Proton Mail Bridge sidecar. Credentials pass through in memory
//! and are never stored or logged.

use caviar_protocol::ApiErrorResponse;
use std::time::Duration;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use caviar_protocol::proton::{ProtonAuthRequest, ProtonBridgeStatus};
use serde::Deserialize;

use crate::AppState;
use crate::auth::RequireSession;
use crate::error::{ApiError, ApiJson};

pub const SIDECAR_TOKEN_HEADER: &str = "x-sidecar-token";
const STATUS_TIMEOUT: Duration = Duration::from_secs(10);
/// Bridge login can take a while (SRP + key unlock + vault sync).
const AUTH_TIMEOUT: Duration = Duration::from_secs(90);

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(status))
        .routes(routes!(auth))
        .routes(routes!(logout))
}

struct Sidecar {
    base_url: String,
    token: String,
}

async fn sidecar(state: &AppState) -> Sidecar {
    let config = &state.config;
    Sidecar {
        base_url: config
            .get_string("nodes.proton.sidecar_url")
            .await
            .unwrap_or_default()
            .trim()
            .trim_end_matches('/')
            .to_owned(),
        token: config
            .get_string("nodes.proton.sidecar_token")
            .await
            .unwrap_or_default(),
    }
}

impl Sidecar {
    fn request(
        &self,
        client: &reqwest::Client,
        method: reqwest::Method,
        path: &str,
        timeout: Duration,
    ) -> reqwest::RequestBuilder {
        let builder = client
            .request(method, format!("{}{path}", self.base_url))
            .timeout(timeout);
        if self.token.is_empty() {
            builder
        } else {
            builder.header(SIDECAR_TOKEN_HEADER, &self.token)
        }
    }
}

fn unreachable_status(configured: bool, error: String) -> ProtonBridgeStatus {
    ProtonBridgeStatus {
        configured,
        mode: "sidecar".into(),
        reachable: false,
        authenticated: false,
        account: None,
        imap_ready: false,
        error: Some(error),
    }
}

#[derive(Deserialize)]
struct SidecarError {
    error: String,
}

/// Reads a sidecar response as a status, or as its `{ error }` body.
async fn read_status(
    response: reqwest::Response,
) -> Result<ProtonBridgeStatus, (StatusCode, String)> {
    let status = response.status();
    if status.is_success() {
        return response.json().await.map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                format!("Invalid sidecar response: {e}"),
            )
        });
    }
    let message = match response.json::<SidecarError>().await {
        Ok(body) => body.error,
        Err(_) => format!("Sidecar returned HTTP {status}"),
    };
    Err((status, message))
}

/// Always `200`: an unreachable or misconfigured sidecar is reported in the body.
#[utoipa::path(get, path = "/integrations/proton/status", responses((status = 200, description = "Always 200; problems are reported in the body", body = ProtonBridgeStatus)), tag = "proton")]
async fn status(
    State(state): State<AppState>,
    _session: RequireSession,
) -> Json<ProtonBridgeStatus> {
    let sidecar = sidecar(&state).await;
    if sidecar.base_url.is_empty() {
        return Json(unreachable_status(
            false,
            "Sidecar URL is not configured".into(),
        ));
    }
    let result = sidecar
        .request(&state.http, reqwest::Method::GET, "/status", STATUS_TIMEOUT)
        .send()
        .await;
    let response = match result {
        Ok(response) => response,
        Err(err) => {
            tracing::warn!("Proton sidecar unreachable: {err}");
            return Json(unreachable_status(
                true,
                format!("Sidecar unreachable: {err}"),
            ));
        }
    };
    match read_status(response).await {
        Ok(status) => Json(status),
        Err((_, message)) => Json(ProtonBridgeStatus {
            reachable: true,
            ..unreachable_status(true, message)
        }),
    }
}

/// Maps a failed sidecar call to an API error. Sidecar `4xx` (bad credentials, bad token)
/// become `422`, never `401`, so the UI does not mistake them for an expired session.
fn proxy_error((status, message): (StatusCode, String)) -> ApiError {
    if status.is_client_error() {
        ApiError::unprocessable("proton_rejected", message)
    } else {
        ApiError::new(StatusCode::BAD_GATEWAY, "proton_unavailable", message)
    }
}

async fn forward(
    state: &AppState,
    path: &str,
    timeout: Duration,
    body: Option<&ProtonAuthRequest>,
) -> Result<Json<ProtonBridgeStatus>, ApiError> {
    let sidecar = sidecar(state).await;
    if sidecar.base_url.is_empty() {
        return Err(ApiError::unprocessable(
            "proton_not_configured",
            "Sidecar URL is not configured",
        ));
    }
    let mut request = sidecar.request(&state.http, reqwest::Method::POST, path, timeout);
    if let Some(body) = body {
        request = request.json(body);
    }
    let response = request.send().await.map_err(|err| {
        tracing::warn!("Proton sidecar unreachable: {err}");
        ApiError::new(
            StatusCode::BAD_GATEWAY,
            "proton_unavailable",
            format!("Sidecar unreachable: {err}"),
        )
    })?;
    read_status(response).await.map(Json).map_err(proxy_error)
}

#[utoipa::path(post, path = "/integrations/proton/auth", request_body = ProtonAuthRequest, responses((status = 200, body = ProtonBridgeStatus), (status = 502, body = ApiErrorResponse)), tag = "proton")]
async fn auth(
    State(state): State<AppState>,
    _session: RequireSession,
    ApiJson(body): ApiJson<ProtonAuthRequest>,
) -> Result<Json<ProtonBridgeStatus>, ApiError> {
    tracing::info!(email = %body.email, "forwarding Proton Bridge login to sidecar");
    forward(&state, "/auth", AUTH_TIMEOUT, Some(&body)).await
}

#[utoipa::path(post, path = "/integrations/proton/logout", responses((status = 200, body = ProtonBridgeStatus), (status = 502, body = ApiErrorResponse)), tag = "proton")]
async fn logout(
    State(state): State<AppState>,
    _session: RequireSession,
) -> Result<Json<ProtonBridgeStatus>, ApiError> {
    forward(&state, "/logout", STATUS_TIMEOUT, None).await
}
