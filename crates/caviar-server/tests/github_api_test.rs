mod common;

use axum::http::{Method, StatusCode, header};
use caviar_server::build_router;
use common::{TestApp, TestResponse};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, header as has_header, method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PAT: &str = "github_pat_synthetic";
const ISSUES: &str = "/api/v1/integrations/github/issues";
const STATUS: &str = "/api/v1/integrations/github/status";

type Auth = (header::HeaderName, String);

/// An app whose GitHub is a mock server, with the given `integrations.github` settings.
async fn app(settings: Value) -> (TestApp, Auth, MockServer) {
    let github = MockServer::start().await;
    let registry =
        caviar_nodes::build_default_registry(caviar_server::http_client().unwrap()).unwrap();
    let mut app = TestApp::with_registry(registry).await;
    app.state.github_api_base = github.uri();
    app.router = build_router(app.state.clone(), None);
    let update = json!({ "integrations": { "github": settings } });
    app.state
        .config
        .update(serde_json::from_value(update).unwrap())
        .await
        .unwrap();
    let auth = app.login().await;
    (app, auth, github)
}

async fn report(app: &TestApp, auth: &Auth, body: Value) -> TestResponse {
    let res = app
        .send(Method::POST, ISSUES, Some(auth.clone()), Some(body))
        .await;
    assert!(!String::from_utf8_lossy(&res.body).contains(PAT));
    res
}

async fn mock_issue_created(github: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/repos/acme/app/issues"))
        .and(has_header("authorization", format!("Bearer {PAT}")))
        .and(has_header("accept", "application/vnd.github+json"))
        .and(has_header("x-github-api-version", "2022-11-28"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "number": 7, "html_url": "https://github.com/acme/app/issues/7"
        })))
        .expect(1)
        .mount(github)
        .await;
}

/// Bodies of the requests GitHub got at `path`.
async fn bodies(github: &MockServer, path: &str) -> Vec<Value> {
    let requests = github.received_requests().await.unwrap();
    requests
        .iter()
        .filter(|r| r.url.path() == path)
        .inspect(|r| {
            let agent = r.headers.get("user-agent").unwrap().to_str().unwrap();
            assert!(agent.starts_with("caviar/"), "{agent}");
        })
        .map(|r| r.body_json().unwrap())
        .collect()
}

#[tokio::test]
async fn status_reports_configuration_without_the_token() {
    let (app, auth, _github) = app(json!({})).await;
    let res = app.get(STATUS, Some(auth.clone())).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json(),
        json!({
            "configured": false, "repo": "Davidblkx/caviar",
            "attachments_branch": "caviar-attachments", "default_labels": []
        })
    );
    let set = async |settings: Value| {
        let update = json!({ "integrations": { "github": settings } });
        let update = serde_json::from_value(update).unwrap();
        app.state.config.update(update).await.unwrap();
        let res = app.get(STATUS, Some(auth.clone())).await;
        assert!(!String::from_utf8_lossy(&res.body).contains(PAT));
        res.json()
    };
    let status = set(json!({ "token": PAT, "default_labels": "triage, from-app ,," })).await;
    assert_eq!(status["configured"], true);
    assert_eq!(status["default_labels"], json!(["triage", "from-app"]));
    let status = set(json!({ "repo": "not a repo" })).await;
    assert_eq!(status["configured"], false);
    assert_eq!(status["repo"], "not a repo");

    assert_eq!(app.get(STATUS, None).await.status, StatusCode::UNAUTHORIZED);
    let reader = app.api_token("read_only").await;
    let res = app
        .send(
            Method::POST,
            ISSUES,
            Some(reader),
            Some(json!({ "title": "x" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn issue_has_labels_context_and_text_attachments() {
    let (app, auth, github) =
        app(json!({ "token": PAT, "repo": "acme/app", "default_labels": "triage, Bug" })).await;
    mock_issue_created(&github).await;
    let res = report(
        &app,
        &auth,
        json!({
            "title": "  Chart is empty ",
            "description": "Nothing shows up.",
            "kind": "bug",
            "context": { "screen": "/finance", "viewport": "1440x900", "user_agent": "Test `UA`" },
            "text_attachments": [{ "filename": "log.json", "content": "{\"a\": 1}" }],
        }),
    )
    .await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(
        res.json(),
        json!({
            "number": 7, "html_url": "https://github.com/acme/app/issues/7",
            "uploaded_images": 0, "overflow_comments": 0
        })
    );
    let sent = &bodies(&github, "/repos/acme/app/issues").await[0];
    assert_eq!(sent["title"], "Chart is empty");
    assert_eq!(sent["labels"], json!(["triage", "Bug"]));
    let body = sent["body"].as_str().unwrap();
    assert!(body.starts_with("Nothing shows up.\n\n### Context"));
    for part in [
        format!("**Caviar version**: `{}`", caviar_server::CRATE_VERSION),
        "**Screen**: `/finance`".into(),
        "**Viewport**: `1440x900`".into(),
        "**Browser**: `Test 'UA'`".into(),
        "<summary>log.json</summary>\n\n```json\n{\"a\": 1}\n```".into(),
    ] {
        assert!(body.contains(&part), "{part}\n---\n{body}");
    }
}

#[tokio::test]
async fn screenshots_go_to_a_new_orphan_branch() {
    let (app, auth, github) = app(json!({ "token": PAT, "repo": "acme/app" })).await;
    mock_issue_created(&github).await;
    let ok = |body: Value| ResponseTemplate::new(201).set_body_json(body);
    Mock::given(method("GET"))
        .and(path("/repos/acme/app/git/ref/heads/caviar-attachments"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({ "message": "Not Found" })))
        .expect(1)
        .mount(&github)
        .await;
    for (endpoint, body, sha) in [
        ("blobs", json!({ "encoding": "utf-8" }), "blob1"),
        (
            "trees",
            json!({ "tree": [{ "path": "README.md", "sha": "blob1" }] }),
            "tree1",
        ),
        (
            "commits",
            json!({ "tree": "tree1", "parents": [] }),
            "commit1",
        ),
        (
            "refs",
            json!({ "ref": "refs/heads/caviar-attachments", "sha": "commit1" }),
            "ignored",
        ),
    ] {
        Mock::given(method("POST"))
            .and(path(format!("/repos/acme/app/git/{endpoint}")))
            .and(body_partial_json(body))
            .respond_with(ok(json!({ "sha": sha })))
            .expect(1)
            .mount(&github)
            .await;
    }
    Mock::given(method("PUT"))
        .and(path_regex(
            r"^/repos/acme/app/contents/issues/\d{4}-\d{2}-\d{2}/[0-9a-f]{8}-my-shot\.png$",
        ))
        .and(body_partial_json(
            json!({ "content": "aGVsbG8=", "branch": "caviar-attachments" }),
        ))
        .respond_with(ok(json!({})))
        .expect(1)
        .mount(&github)
        .await;

    let res = report(
        &app,
        &auth,
        json!({
            "title": "Broken layout",
            "image_attachments": [{
                "filename": "my shot.png", "content_type": "image/png", "data_base64": "aGVs\nbG8="
            }],
        }),
    )
    .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.json());
    assert_eq!(res.json()["uploaded_images"], 1);
    let sent = &bodies(&github, "/repos/acme/app/issues").await[0];
    let body = sent["body"].as_str().unwrap();
    assert!(body.starts_with("*(No description provided)*"));
    assert!(
        body.contains("![my-shot.png](https://github.com/acme/app/blob/caviar-attachments/issues/"),
        "{body}"
    );
    assert!(body.contains("-my-shot.png?raw=true)"), "{body}");
    let commits = bodies(&github, "/repos/acme/app/git/commits").await;
    assert_eq!(commits[0]["parents"], json!([]));
}

#[tokio::test]
async fn large_text_overflows_into_comments() {
    let (app, auth, github) = app(json!({ "token": PAT, "repo": "acme/app" })).await;
    mock_issue_created(&github).await;
    let comments = "/repos/acme/app/issues/7/comments";
    Mock::given(method("POST"))
        .and(path(comments))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": 1 })))
        .up_to_n_times(1)
        .mount(&github)
        .await;
    let body = json!({
        "title": "Big log",
        "text_attachments": [
            { "filename": "big.txt", "content": "x".repeat(70_000) },
            { "filename": "small.txt", "content": "tiny" },
        ],
    });
    let res = report(&app, &auth, body.clone()).await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(res.json()["overflow_comments"], 1);
    assert!(res.json().get("warning").is_none());
    let issue = bodies(&github, "/repos/acme/app/issues").await;
    let text = issue[0]["body"].as_str().unwrap();
    assert!(text.contains("small.txt") && !text.contains("big.txt"));
    let comment = bodies(&github, comments).await;
    let text = comment[0]["body"].as_str().unwrap();
    assert!(text.contains("<summary>big.txt</summary>") && text.contains("... (truncated)"));
    assert!(text.len() < 65_536);

    // If a comment fails the issue still exists: report it, with a warning.
    github.reset().await;
    mock_issue_created(&github).await;
    Mock::given(method("POST"))
        .and(path(comments))
        .respond_with(ResponseTemplate::new(500))
        .mount(&github)
        .await;
    let res = report(&app, &auth, body).await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(res.json()["overflow_comments"], 0);
    assert!(res.json()["warning"].as_str().unwrap().contains("1 of"));
}

#[tokio::test]
async fn a_run_is_attached_without_its_secrets() {
    let (app, auth, github) = app(json!({ "token": PAT, "repo": "acme/app" })).await;
    let workflow = json!({
        "name": "Nightly sync", "status": "active",
        "definition": { "nodes": { "end": { "id": "end", "node_key": "end" } } }
    });
    let res = app
        .send(
            Method::POST,
            "/api/v1/workflows",
            Some(auth.clone()),
            Some(workflow),
        )
        .await;
    let workflow_id = res.json()["id"].as_str().unwrap().to_owned();
    let res = app
        .send(
            Method::POST,
            &format!("/api/v1/workflows/{workflow_id}/run"),
            Some(auth.clone()),
            Some(json!({ "input": { "password": "hunter2", "page": 3 } })),
        )
        .await;
    let job = res.json()["id"].as_str().unwrap().to_owned();
    app.state.engine.run_until_idle().await.unwrap();

    mock_issue_created(&github).await;
    let body = json!({ "title": "Sync failed", "attach_job_id": job });
    let res = report(&app, &auth, body).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.json());
    let sent = &bodies(&github, "/repos/acme/app/issues").await[0];
    let text = sent["body"].as_str().unwrap();
    assert!(text.contains("<summary>caviar-run-nightly-sync-"), "{text}");
    assert!(text.contains("\"password\": \"[REDACTED]\"") && text.contains("\"page\": 3"));
    assert!(!text.contains("hunter2"));

    let unknown = json!({ "title": "x", "attach_job_id": "00000000-0000-7000-8000-000000000000" });
    let res = report(&app, &auth, unknown).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn problems_are_explained_without_leaking_the_token() {
    let image = |content_type: &str, data: &str| {
        json!({ "title": "x", "image_attachments": [
            { "filename": "a.png", "content_type": content_type, "data_base64": data }
        ] })
    };
    // Not configured: nothing is sent.
    for settings in [json!({}), json!({ "token": PAT, "repo": "nope" })] {
        let (app, auth, github) = app(settings).await;
        let res = report(&app, &auth, json!({ "title": "x" })).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(res.json()["code"], "github_not_configured");
        assert!(github.received_requests().await.unwrap().is_empty());
    }

    let (app, auth, github) = app(json!({ "token": PAT, "repo": "acme/app" })).await;
    let text = json!({ "filename": "a", "content": "b" });
    for bad in [
        json!({ "title": "  " }),
        json!({ "title": "x".repeat(257) }),
        json!({ "title": "x", "text_attachments": vec![text; 6] }),
        json!({ "title": "x", "text_attachments": [
            { "filename": "a", "content": "b".repeat((512 << 10) + 1) }
        ] }),
        image("image/svg+xml", "aGVsbG8="),
        image("image/png", "not base64!"),
        image("image/png", ""),
    ] {
        let res = report(&app, &auth, bad).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(res.json()["code"], "invalid_report");
    }
    assert!(github.received_requests().await.unwrap().is_empty());

    for (status, expected, hint) in [
        (401, 422, "rejected the access token"),
        (403, 422, "Issues: Read and write"),
        (404, 422, "Issues: Read and write"),
        (422, 422, "did not accept"),
        (503, 502, "HTTP 503"),
    ] {
        github.reset().await;
        Mock::given(method("POST"))
            .and(path("/repos/acme/app/issues"))
            .respond_with(
                ResponseTemplate::new(status)
                    .set_body_json(json!({ "message": format!("denied for {PAT}") })),
            )
            .mount(&github)
            .await;
        let res = report(&app, &auth, json!({ "title": "x" })).await;
        assert_eq!(res.status.as_u16(), expected);
        let error = res.json()["error"].as_str().unwrap().to_owned();
        assert!(
            error.contains(hint) && error.contains("[REDACTED]"),
            "{error}"
        );
    }

    github.reset().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({ "message": "no" })))
        .mount(&github)
        .await;
    let res = report(&app, &auth, image("image/png", "aGVsbG8=")).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let error = res.json()["error"].as_str().unwrap().to_owned();
    assert!(error.contains("Contents: Read and write"), "{error}");
}
