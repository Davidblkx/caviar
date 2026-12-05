//! HTTP sidecar wrapping a co-located `proton-bridge` instance so Caviar can
//! authenticate ephemerally from its dashboard and fetch emails + attachments
//! over plain internal HTTP without storing IMAP secrets.

pub mod bridge;
pub mod imap;

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use caviar_protocol::{
    ApiErrorResponse, HealthResponse, ProtonAuthRequest, ProtonBridgeStatus, ProtonSearchRequest,
    ProtonSearchResponse,
};
use serde::Deserialize;

use crate::bridge::{BridgeController, BridgeError};
use crate::imap::{LocalImapClient, LocalImapError};

/// Optional shared internal header name protecting sidecar endpoints.
pub const SIDECAR_TOKEN_HEADER: &str = "x-sidecar-token";

/// Shared application state for the Proton Bridge sidecar server.
#[derive(Clone)]
pub struct SidecarState {
    pub bridge: Arc<dyn BridgeController>,
    pub imap: Arc<dyn LocalImapClient>,
    pub shared_token: Option<String>,
}

/// Builds the Axum router for the sidecar HTTP API.
pub fn build_router(state: SidecarState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/status", get(status))
        .route("/auth", post(authenticate))
        .route("/logout", post(logout))
        .route("/messages/search", post(search_messages))
        .route(
            "/messages/{uid}/attachments/{index}",
            get(download_attachment),
        )
        .with_state(state)
}

fn verify_token(state: &SidecarState, headers: &HeaderMap) -> Result<(), Response> {
    let Some(expected) = state.shared_token.as_deref().filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let provided = headers
        .get(SIDECAR_TOKEN_HEADER)
        .and_then(|v| v.to_str().ok());
    if provided == Some(expected) {
        Ok(())
    } else {
        Err(error_response(
            StatusCode::UNAUTHORIZED,
            "invalid sidecar token",
        ))
    }
}

fn error_response(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(ApiErrorResponse { error: msg.into() })).into_response()
}

async fn healthz() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    })
}

async fn status(
    State(state): State<SidecarState>,
    headers: HeaderMap,
) -> Result<Json<ProtonBridgeStatus>, Response> {
    verify_token(&state, &headers)?;

    let Some(creds) = state.bridge.credentials().await else {
        return Ok(Json(ProtonBridgeStatus {
            configured: true,
            mode: "sidecar".to_string(),
            reachable: true,
            authenticated: false,
            account: None,
            imap_ready: false,
            error: None,
        }));
    };

    match state.imap.health_check(&creds).await {
        Ok(()) => Ok(Json(ProtonBridgeStatus {
            configured: true,
            mode: "sidecar".to_string(),
            reachable: true,
            authenticated: true,
            account: Some(creds.username),
            imap_ready: true,
            error: None,
        })),
        Err(err) => Ok(Json(ProtonBridgeStatus {
            configured: true,
            mode: "sidecar".to_string(),
            reachable: true,
            authenticated: true,
            account: Some(creds.username),
            imap_ready: false,
            error: Some(err.to_string()),
        })),
    }
}

async fn authenticate(
    State(state): State<SidecarState>,
    headers: HeaderMap,
    Json(payload): Json<ProtonAuthRequest>,
) -> Result<Json<ProtonBridgeStatus>, Response> {
    verify_token(&state, &headers)?;

    let creds = state.bridge.authenticate(payload).await.map_err(|err| {
        let code = match &err {
            BridgeError::BadRequest(_) => StatusCode::BAD_REQUEST,
            BridgeError::AuthFailed(_) => StatusCode::UNAUTHORIZED,
            BridgeError::Process(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        error_response(code, err.to_string())
    })?;

    let (imap_ready, error) = match state.imap.health_check(&creds).await {
        Ok(()) => (true, None),
        Err(err) => (false, Some(err.to_string())),
    };

    Ok(Json(ProtonBridgeStatus {
        configured: true,
        mode: "sidecar".to_string(),
        reachable: true,
        authenticated: true,
        account: Some(creds.username),
        imap_ready,
        error,
    }))
}

async fn logout(
    State(state): State<SidecarState>,
    headers: HeaderMap,
) -> Result<Json<ProtonBridgeStatus>, Response> {
    verify_token(&state, &headers)?;

    state
        .bridge
        .logout()
        .await
        .map_err(|err| error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;

    Ok(Json(ProtonBridgeStatus {
        configured: true,
        mode: "sidecar".to_string(),
        reachable: true,
        authenticated: false,
        account: None,
        imap_ready: false,
        error: None,
    }))
}

async fn search_messages(
    State(state): State<SidecarState>,
    headers: HeaderMap,
    Json(req): Json<ProtonSearchRequest>,
) -> Result<Json<ProtonSearchResponse>, Response> {
    verify_token(&state, &headers)?;

    let Some(creds) = state.bridge.credentials().await else {
        return Err(error_response(
            StatusCode::UNAUTHORIZED,
            "Proton Mail Bridge is not authenticated; sign in from the Caviar dashboard",
        ));
    };

    let result = state
        .imap
        .search_messages(&creds, &req)
        .await
        .map_err(|err| error_response(StatusCode::BAD_GATEWAY, err.to_string()))?;

    Ok(Json(result))
}

#[derive(Debug, Deserialize)]
struct AttachmentQuery {
    #[serde(default = "default_folder")]
    folder: String,
}

fn default_folder() -> String {
    "INBOX".to_string()
}

async fn download_attachment(
    State(state): State<SidecarState>,
    headers: HeaderMap,
    Path((uid, index)): Path<(u32, usize)>,
    Query(query): Query<AttachmentQuery>,
) -> Result<Response, Response> {
    verify_token(&state, &headers)?;

    let Some(creds) = state.bridge.credentials().await else {
        return Err(error_response(
            StatusCode::UNAUTHORIZED,
            "Proton Mail Bridge is not authenticated",
        ));
    };

    let blob = state
        .imap
        .download_attachment(&creds, &query.folder, uid, index)
        .await
        .map_err(|err| match err {
            LocalImapError::NotFound => error_response(StatusCode::NOT_FOUND, err.to_string()),
            other => error_response(StatusCode::BAD_GATEWAY, other.to_string()),
        })?;

    let mut response = (StatusCode::OK, blob.bytes).into_response();
    if let Ok(ct) = HeaderValue::from_str(&blob.content_type) {
        response.headers_mut().insert(CONTENT_TYPE, ct);
    }
    let disposition = format!("attachment; filename=\"{}\"", blob.filename);
    if let Ok(cd) = HeaderValue::from_str(&disposition) {
        response.headers_mut().insert(CONTENT_DISPOSITION, cd);
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::BridgeCredentials;
    use crate::imap::AttachmentBlob;
    use async_trait::async_trait;
    use axum::body::{Body, to_bytes};
    use axum::http::{Method, Request};
    use caviar_protocol::{ProtonAttachmentMeta, ProtonMessageSummary};
    use tokio::sync::Mutex;
    use tower::ServiceExt;

    struct MockBridge {
        creds: Mutex<Option<BridgeCredentials>>,
    }

    #[async_trait]
    impl BridgeController for MockBridge {
        async fn credentials(&self) -> Option<BridgeCredentials> {
            self.creds.lock().await.clone()
        }

        async fn bootstrap(&self) -> Result<Option<BridgeCredentials>, BridgeError> {
            Ok(self.creds.lock().await.clone())
        }

        async fn authenticate(
            &self,
            req: ProtonAuthRequest,
        ) -> Result<BridgeCredentials, BridgeError> {
            if req.password != "valid-pass" {
                return Err(BridgeError::AuthFailed("bad password".to_string()));
            }
            let creds = BridgeCredentials {
                username: req.email,
                password: "bridge-generated-local-pass".to_string(),
            };
            *self.creds.lock().await = Some(creds.clone());
            Ok(creds)
        }

        async fn logout(&self) -> Result<(), BridgeError> {
            *self.creds.lock().await = None;
            Ok(())
        }

        async fn shutdown(&self) {}
    }

    struct MockImap;

    #[async_trait]
    impl LocalImapClient for MockImap {
        async fn health_check(&self, _creds: &BridgeCredentials) -> Result<(), LocalImapError> {
            Ok(())
        }

        async fn search_messages(
            &self,
            _creds: &BridgeCredentials,
            _req: &ProtonSearchRequest,
        ) -> Result<ProtonSearchResponse, LocalImapError> {
            Ok(ProtonSearchResponse {
                uid_validity: Some(11),
                messages: vec![ProtonMessageSummary {
                    uid: 7,
                    message_id: "ev-1@example.com".to_string(),
                    from: "no-reply@ev.example".to_string(),
                    subject: "EV Session".to_string(),
                    date: Some("2026-12-05T19:00:00Z".to_string()),
                    body_text: "Total: 9.39 EUR".to_string(),
                    attachments: vec![ProtonAttachmentMeta {
                        index: 0,
                        filename: "invoice.pdf".to_string(),
                        content_type: "application/pdf".to_string(),
                        size_bytes: 9,
                    }],
                }],
            })
        }

        async fn download_attachment(
            &self,
            _creds: &BridgeCredentials,
            _folder: &str,
            uid: u32,
            attachment_index: usize,
        ) -> Result<AttachmentBlob, LocalImapError> {
            if uid == 7 && attachment_index == 0 {
                Ok(AttachmentBlob {
                    filename: "invoice.pdf".to_string(),
                    content_type: "application/pdf".to_string(),
                    bytes: b"%PDF-1.4!".to_vec(),
                })
            } else {
                Err(LocalImapError::NotFound)
            }
        }
    }

    #[tokio::test]
    async fn full_sidecar_auth_search_attachment_and_logout_flow() {
        let state = SidecarState {
            bridge: Arc::new(MockBridge {
                creds: Mutex::new(None),
            }),
            imap: Arc::new(MockImap),
            shared_token: Some("internal-secret".to_string()),
        };
        let app = build_router(state);

        // Missing token -> 401
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // Initial status -> not authenticated
        let st_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/status")
                    .header(SIDECAR_TOKEN_HEADER, "internal-secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(st_resp.status(), StatusCode::OK);
        let st: ProtonBridgeStatus =
            serde_json::from_slice(&to_bytes(st_resp.into_body(), 64 * 1024).await.unwrap())
                .unwrap();
        assert!(!st.authenticated);

        // Auth with valid ephemeral credentials
        let auth_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/auth")
                    .header(SIDECAR_TOKEN_HEADER, "internal-secret")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"email":"me@proton.me","password":"valid-pass"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(auth_resp.status(), StatusCode::OK);
        let st: ProtonBridgeStatus =
            serde_json::from_slice(&to_bytes(auth_resp.into_body(), 64 * 1024).await.unwrap())
                .unwrap();
        assert!(st.authenticated);
        assert!(st.imap_ready);
        assert_eq!(st.account.as_deref(), Some("me@proton.me"));

        // Search messages (metadata only)
        let search_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/messages/search")
                    .header(SIDECAR_TOKEN_HEADER, "internal-secret")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"folder":"INBOX","lookback_hours":24}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(search_resp.status(), StatusCode::OK);
        let batch: ProtonSearchResponse =
            serde_json::from_slice(&to_bytes(search_resp.into_body(), 64 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(batch.messages.len(), 1);
        assert_eq!(batch.messages[0].attachments[0].filename, "invoice.pdf");

        // Download raw binary attachment
        let dl_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/messages/7/attachments/0?folder=INBOX")
                    .header(SIDECAR_TOKEN_HEADER, "internal-secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(dl_resp.status(), StatusCode::OK);
        assert_eq!(
            dl_resp.headers().get(CONTENT_TYPE).unwrap(),
            "application/pdf"
        );
        let bytes = to_bytes(dl_resp.into_body(), 64 * 1024).await.unwrap();
        assert_eq!(&bytes[..], b"%PDF-1.4!");

        // Logout clears in-memory session
        let logout_resp = app
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/logout")
                    .header(SIDECAR_TOKEN_HEADER, "internal-secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(logout_resp.status(), StatusCode::OK);
    }
}
