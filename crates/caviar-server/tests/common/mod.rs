//! Shared harness for server integration tests: in-memory DB, temp config, request helpers.
#![allow(dead_code)] // Each test binary uses a different subset.

use std::path::PathBuf;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use caviar_core::auth::PasswordVerifier;
use caviar_core::config::{ConfigStore, core_config_schema};
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType, NodeOutcome,
    NodeRegistry,
};
use caviar_server::{AppState, build_router};
use serde_json::Value;
use tempfile::TempDir;
use tower::ServiceExt;

pub const PASSWORD: &str = "test-password";

/// A registry with one mock node so catalog responses are non-trivial.
pub fn test_registry() -> NodeRegistry {
    struct Echo;

    #[async_trait::async_trait]
    impl Node for Echo {
        fn key(&self) -> &'static str {
            "echo"
        }
        fn name(&self) -> &'static str {
            "Echo"
        }
        fn category(&self) -> NodeCategory {
            NodeCategory::Flow
        }
        fn description(&self) -> &'static str {
            "Returns its input"
        }
        fn inputs(&self) -> Vec<NodeField> {
            vec![NodeField::optional("value", NodeFieldType::Any, "Anything").with_default(1)]
        }
        fn branches(&self, _: &rr_value::RRValue) -> Vec<NodeBranch> {
            vec![NodeBranch::new("ok", "OK", "Always")]
        }
        async fn run(&self, _: &NodeContext, input: rr_value::RRValue) -> NodeOutcome {
            NodeOutcome::next("ok", input)
        }
    }

    let mut registry = NodeRegistry::new();
    registry.register(std::sync::Arc::new(Echo)).unwrap();
    registry
}

pub struct TestApp {
    pub router: Router,
    pub state: AppState,
    pub data: TempDir,
}

pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl TestResponse {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| {
            panic!(
                "invalid JSON ({e}): {}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }

    pub fn header(&self, name: header::HeaderName) -> Option<&str> {
        self.headers.get(name).map(|v| v.to_str().unwrap())
    }
}

impl TestApp {
    pub async fn new() -> Self {
        Self::with_static_dir(None).await
    }

    pub async fn with_static_dir(static_dir: Option<PathBuf>) -> Self {
        Self::build(static_dir, test_registry()).await
    }

    /// An app with the given nodes (e.g. the built-in ones).
    pub async fn with_registry(registry: NodeRegistry) -> Self {
        Self::build(None, registry).await
    }

    async fn build(static_dir: Option<PathBuf>, registry: NodeRegistry) -> Self {
        let data = TempDir::new().unwrap();
        let config = ConfigStore::load_or_init(data.path(), core_config_schema()).unwrap();
        let db = caviar_storage::connect_in_memory().await.unwrap();
        let verifier = PasswordVerifier::from_plain(PASSWORD).unwrap();
        let state = AppState::new(data.path(), config, db, verifier, false, registry).unwrap();
        Self {
            router: build_router(state.clone(), static_dir),
            state,
            data,
        }
    }

    /// Sends a request; `auth` is a full `Cookie` or `Authorization` header pair.
    pub async fn send(
        &self,
        method: Method,
        uri: &str,
        auth: Option<(header::HeaderName, String)>,
        body: Option<Value>,
    ) -> TestResponse {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some((name, value)) = auth {
            builder = builder.header(name, value);
        }
        let body = match body {
            Some(json) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(serde_json::to_vec(&json).unwrap())
            }
            None => Body::empty(),
        };
        let response = self
            .router
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = to_bytes(response.into_body(), 32 << 20)
            .await
            .unwrap()
            .to_vec();
        TestResponse {
            status,
            headers,
            body,
        }
    }

    /// Sends a raw body with an explicit content type.
    pub async fn send_raw(
        &self,
        method: Method,
        uri: &str,
        auth: Option<(header::HeaderName, String)>,
        content_type: &str,
        body: Vec<u8>,
    ) -> TestResponse {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, content_type);
        if let Some((name, value)) = auth {
            builder = builder.header(name, value);
        }
        let response = self
            .router
            .clone()
            .oneshot(builder.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = to_bytes(response.into_body(), 32 << 20)
            .await
            .unwrap()
            .to_vec();
        TestResponse {
            status,
            headers,
            body,
        }
    }

    pub async fn get(&self, uri: &str, auth: Option<(header::HeaderName, String)>) -> TestResponse {
        self.send(Method::GET, uri, auth, None).await
    }

    /// Logs in and returns the `Cookie` header to use for later requests.
    pub async fn login(&self) -> (header::HeaderName, String) {
        let res = self
            .send(
                Method::POST,
                "/api/v1/auth/login",
                None,
                Some(serde_json::json!({ "password": PASSWORD })),
            )
            .await;
        assert_eq!(
            res.status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&res.body)
        );
        let set_cookie = res.header(header::SET_COOKIE).expect("Set-Cookie");
        let pair = set_cookie.split(';').next().unwrap().to_owned();
        (header::COOKIE, pair)
    }

    /// Creates an API token through the API and returns its `Authorization` header.
    pub async fn api_token(&self, scope: &str) -> (header::HeaderName, String) {
        let session = self.login().await;
        let res = self
            .send(
                Method::POST,
                "/api/v1/tokens",
                Some(session),
                Some(serde_json::json!({ "name": format!("{scope} token"), "scope": scope })),
            )
            .await;
        assert_eq!(res.status, StatusCode::CREATED);
        let token = res.json()["token"].as_str().unwrap().to_owned();
        (header::AUTHORIZATION, format!("Bearer {token}"))
    }
}

pub const BOUNDARY: &str = "caviar-test-boundary";

/// A `multipart/form-data` body: `(field, Some(filename), bytes)` for files,
/// `(field, None, bytes)` for text fields.
pub fn multipart(parts: &[(&str, Option<&str>, &[u8])]) -> (String, Vec<u8>) {
    let mut body = Vec::new();
    for (field, filename, bytes) in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        match filename {
            Some(name) => body.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
                )
                .as_bytes(),
            ),
            None => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{field}\"\r\n\r\n").as_bytes(),
            ),
        }
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}
