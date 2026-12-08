mod common;

use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use tower::ServiceExt;

const BOUNDARY: &str = "caviar-test-boundary";

fn multipart_body(parts: &[(&str, Option<&str>, &str, &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, filename, content_type, bytes) in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        match filename {
            Some(f) => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{f}\"\r\n")
                    .as_bytes(),
            ),
            None => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n").as_bytes(),
            ),
        }
        body.extend_from_slice(format!("Content-Type: {content_type}\r\n\r\n").as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

async fn upload(
    app: &TestApp,
    auth: (header::HeaderName, String),
    body: Vec<u8>,
) -> (StatusCode, serde_json::Value) {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/files")
        .header(auth.0, auth.1)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(body))
        .unwrap();
    let response = app.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

#[tokio::test]
async fn upload_download_delete_roundtrip() {
    let app = TestApp::new().await;
    let session = app.login().await;
    let pdf: &[u8] = b"%PDF-1.7\nsynthetic invoice\n%%EOF";

    let (status, body) = upload(
        &app,
        session.clone(),
        multipart_body(&[
            ("note", None, "text/plain", b"ignored form field"),
            (
                "file",
                Some("Fatura Luz (março).pdf"),
                "application/pdf",
                pdf,
            ),
            (
                "file",
                Some("page.html"),
                "text/html",
                b"<script>alert(1)</script>",
            ),
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let files = body.as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["mime_type"], "application/pdf");
    assert_eq!(files[0]["size_bytes"], pdf.len());
    assert_eq!(files[0]["original_filename"], "Fatura Luz (março).pdf");
    let pdf_id = files[0]["id"].as_str().unwrap().to_owned();
    let html_id = files[1]["id"].as_str().unwrap().to_owned();

    // Metadata without the content.
    let res = app
        .get(
            &format!("/api/v1/files/{pdf_id}/meta"),
            Some(session.clone()),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let meta = res.json();
    assert_eq!(meta["original_filename"], "Fatura Luz (março).pdf");
    assert_eq!(meta["mime_type"], "application/pdf");

    // Exact bytes and safe headers.
    let res = app
        .get(&format!("/api/v1/files/{pdf_id}"), Some(session.clone()))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body, pdf);
    assert_eq!(res.header(header::CONTENT_TYPE), Some("application/pdf"));
    assert_eq!(
        res.header(header::CONTENT_DISPOSITION),
        Some("inline; filename=\"Fatura_Luz_mar_o_.pdf\"")
    );
    assert_eq!(res.header(header::X_CONTENT_TYPE_OPTIONS), Some("nosniff"));

    // Active content is never served inline.
    let res = app
        .get(&format!("/api/v1/files/{html_id}"), Some(session.clone()))
        .await;
    assert_eq!(
        res.header(header::CONTENT_TYPE),
        Some("application/octet-stream")
    );
    assert!(
        res.header(header::CONTENT_DISPOSITION)
            .unwrap()
            .starts_with("attachment;")
    );

    // A read-only token may download but not delete.
    let reader = app.api_token("read_only").await;
    let res = app
        .get(&format!("/api/v1/files/{pdf_id}"), Some(reader.clone()))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let res = app
        .send(
            Method::DELETE,
            &format!("/api/v1/files/{pdf_id}"),
            Some(reader),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    let res = app
        .send(
            Method::DELETE,
            &format!("/api/v1/files/{pdf_id}"),
            Some(session.clone()),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = app
        .get(&format!("/api/v1/files/{pdf_id}"), Some(session.clone()))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = app
        .send(
            Method::DELETE,
            &format!("/api/v1/files/{pdf_id}"),
            Some(session),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn upload_requires_full_scope_and_a_file() {
    let app = TestApp::new().await;
    let trigger = app.api_token("trigger").await;
    let (status, _) = upload(
        &app,
        trigger,
        multipart_body(&[("file", Some("a.txt"), "text/plain", b"x")]),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let session = app.login().await;
    let (status, body) = upload(
        &app,
        session,
        multipart_body(&[("note", None, "text/plain", b"no files here")]),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "no_files");

    let res = app.get("/api/v1/files/not-a-uuid", None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn upload_body_limit_is_enforced() {
    let app = TestApp::new().await;
    let session = app.login().await;
    let big = vec![b'x'; caviar_server::files_api::MAX_UPLOAD_BYTES + 1];
    let (status, _) = upload(
        &app,
        session,
        multipart_body(&[("file", Some("big.bin"), "application/octet-stream", &big)]),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}
