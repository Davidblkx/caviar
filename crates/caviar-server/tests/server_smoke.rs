use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use caviar_core::config::{ConfigStore, core_config_schema};
use caviar_protocol::{ApiErrorResponse, HealthResponse};
use caviar_server::{AppState, build_router};
use tempfile::TempDir;
use tower::ServiceExt;

const INDEX_HTML: &str = "<!doctype html><title>Caviar test shell</title>";

struct TestApp {
    router: Router,
    _data: TempDir,
    _web: Option<TempDir>,
}

fn app(with_static: bool) -> TestApp {
    let data = TempDir::new().unwrap();
    let config = ConfigStore::load_or_init(data.path(), core_config_schema()).unwrap();
    let state = AppState {
        config: Arc::new(config),
    };

    let web = with_static.then(|| {
        let web = TempDir::new().unwrap();
        std::fs::write(web.path().join("index.html"), INDEX_HTML).unwrap();
        std::fs::create_dir(web.path().join("assets")).unwrap();
        std::fs::write(web.path().join("assets/app.js"), "console.log(1)").unwrap();
        web
    });
    let static_dir: Option<PathBuf> = web.as_ref().map(|w| w.path().to_path_buf());

    TestApp {
        router: build_router(state, static_dir),
        _data: data,
        _web: web,
    }
}

async fn get(app: &TestApp, uri: &str) -> (StatusCode, Option<String>, Vec<u8>) {
    let response = app
        .router
        .clone()
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_string());
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, content_type, body.to_vec())
}

#[tokio::test]
async fn healthz_returns_ok() {
    for with_static in [false, true] {
        let app = app(with_static);
        let (status, content_type, body) = get(&app, "/healthz").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("application/json"));
        let health: HealthResponse = serde_json::from_slice(&body).unwrap();
        assert_eq!(health.status, "ok");
        assert_eq!(health.version, env!("CARGO_PKG_VERSION"));
    }
}

#[tokio::test]
async fn unknown_api_route_is_json_404_not_spa() {
    for with_static in [false, true] {
        let app = app(with_static);
        for uri in ["/api/v1/does-not-exist", "/api", "/api/"] {
            let (status, content_type, body) = get(&app, uri).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
            assert_eq!(content_type.as_deref(), Some("application/json"), "{uri}");
            let err: ApiErrorResponse = serde_json::from_slice(&body).unwrap();
            assert_eq!(err.code, "not_found");
        }
    }
}

#[tokio::test]
async fn client_routes_fall_back_to_index_html() {
    let app = app(true);
    for uri in ["/", "/workflows/123", "/finance/invoices"] {
        let (status, content_type, body) = get(&app, uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert!(content_type.unwrap().starts_with("text/html"), "{uri}");
        assert_eq!(body, INDEX_HTML.as_bytes(), "{uri}");
    }

    let (status, _, body) = get(&app, "/assets/app.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"console.log(1)");
}

#[tokio::test]
async fn without_static_dir_unknown_paths_are_404() {
    let app = app(false);
    let (status, _, _) = get(&app, "/workflows/123").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
