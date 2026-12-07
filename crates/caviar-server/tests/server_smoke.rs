mod common;

use axum::http::{StatusCode, header};
use caviar_protocol::{ApiErrorResponse, HealthResponse};
use common::TestApp;
use tempfile::TempDir;

const INDEX_HTML: &str = "<!doctype html><title>Caviar test shell</title>";

async fn app(with_static: bool) -> (TestApp, Option<TempDir>) {
    let web = with_static.then(|| {
        let web = TempDir::new().unwrap();
        std::fs::write(web.path().join("index.html"), INDEX_HTML).unwrap();
        std::fs::create_dir(web.path().join("assets")).unwrap();
        std::fs::write(web.path().join("assets/app.js"), "console.log(1)").unwrap();
        web
    });
    let app = TestApp::with_static_dir(web.as_ref().map(|w| w.path().to_path_buf())).await;
    (app, web)
}

#[tokio::test]
async fn healthz_returns_ok() {
    for with_static in [false, true] {
        let (app, _web) = app(with_static).await;
        let res = app.get("/healthz", None).await;
        assert_eq!(res.status, StatusCode::OK);
        assert_eq!(res.header(header::CONTENT_TYPE), Some("application/json"));
        let health: HealthResponse = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(health.status, "ok");
        assert_eq!(health.version, env!("CARGO_PKG_VERSION"));
    }
}

#[tokio::test]
async fn unknown_api_route_is_json_404_not_spa() {
    for with_static in [false, true] {
        let (app, _web) = app(with_static).await;
        for uri in [
            "/api/v1/does-not-exist",
            "/api/v2/x",
            "/api",
            "/api/",
            "/api/v1",
        ] {
            let res = app.get(uri, None).await;
            assert_eq!(res.status, StatusCode::NOT_FOUND, "{uri}");
            assert_eq!(
                res.header(header::CONTENT_TYPE),
                Some("application/json"),
                "{uri}"
            );
            let err: ApiErrorResponse = serde_json::from_slice(&res.body).unwrap();
            assert_eq!(err.code, "not_found");
        }
    }
}

#[tokio::test]
async fn client_routes_fall_back_to_index_html() {
    let (app, _web) = app(true).await;
    for uri in ["/", "/workflows/123", "/finance/invoices"] {
        let res = app.get(uri, None).await;
        assert_eq!(res.status, StatusCode::OK, "{uri}");
        assert!(
            res.header(header::CONTENT_TYPE)
                .unwrap()
                .starts_with("text/html")
        );
        assert_eq!(res.body, INDEX_HTML.as_bytes(), "{uri}");
    }
    let res = app.get("/assets/app.js", None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body, b"console.log(1)");
}

#[tokio::test]
async fn without_static_dir_unknown_paths_are_404() {
    let (app, _web) = app(false).await;
    assert_eq!(
        app.get("/workflows/123", None).await.status,
        StatusCode::NOT_FOUND
    );
}
