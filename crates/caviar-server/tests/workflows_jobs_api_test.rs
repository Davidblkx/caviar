mod common;

use axum::http::{Method, StatusCode, header};
use common::{TestApp, multipart};
use serde_json::{Value, json};

type Auth = (header::HeaderName, String);

async fn app() -> (TestApp, Auth) {
    let registry =
        caviar_nodes::build_default_registry(caviar_server::http_client().unwrap()).unwrap();
    let app = TestApp::with_registry(registry).await;
    let auth = app.login().await;
    (app, auth)
}

async fn call(
    app: &TestApp,
    auth: &Auth,
    method: Method,
    uri: &str,
    body: Option<Value>,
    expected: StatusCode,
) -> Value {
    let res = app
        .send(method.clone(), uri, Some(auth.clone()), body)
        .await;
    assert_eq!(
        res.status,
        expected,
        "{method} {uri}: {}",
        String::from_utf8_lossy(&res.body)
    );
    if res.body.is_empty() {
        Value::Null
    } else {
        res.json()
    }
}

async fn idle(app: &TestApp) {
    app.state.engine.run_until_idle().await.unwrap();
}

fn node(key: &str, input: Value, branches: Value) -> Value {
    json!({ "id": key, "node_key": key, "input": input, "branches": branches })
}

async fn create_active(app: &TestApp, auth: &Auth, name: &str, nodes: Vec<Value>) -> String {
    let nodes: serde_json::Map<String, Value> = nodes
        .into_iter()
        .map(|n| (n["id"].as_str().unwrap().to_owned(), n))
        .collect();
    let wf = call(
        app,
        auth,
        Method::POST,
        "/api/v1/workflows",
        Some(json!({ "name": name, "status": "active", "definition": { "nodes": nodes } })),
        StatusCode::CREATED,
    )
    .await;
    wf["id"].as_str().unwrap().to_owned()
}

// 1
#[tokio::test]
async fn drafts_validation_and_activation() {
    let (app, auth) = app().await;
    let broken = json!({ "nodes": {
        "a": { "id": "a", "node_key": "transform", "input": { "fields": {} }, "branches": { "ok": "missing" } },
        "b": { "id": "b", "node_key": "no_such_node" }
    } });
    let draft = call(
        &app,
        &auth,
        Method::POST,
        "/api/v1/workflows",
        Some(json!({ "name": "Draft", "status": "inactive", "definition": broken })),
        StatusCode::CREATED,
    )
    .await;
    let id = draft["id"].as_str().unwrap();
    assert_eq!(draft["status"], "inactive");
    assert!(!draft["validation_errors"].as_array().unwrap().is_empty());

    let res = app
        .send(
            Method::PUT,
            &format!("/api/v1/workflows/{id}"),
            Some(auth.clone()),
            Some(json!({ "name": "Draft", "status": "active", "definition": broken })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = res.json();
    assert_eq!(body["code"], "validation_failed");
    let issues = body["details"]["issues"].as_array().unwrap();
    assert!(issues.iter().any(|i| i["node_id"] == "b"), "{issues:?}");
    assert!(issues.iter().any(|i| i["node_id"] == "a"), "{issues:?}");

    let check = call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/workflows/{id}/validate"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(check["valid"], false);

    let fixed = json!({ "nodes": {
        "a": { "id": "a", "node_key": "transform", "input": { "fields": { "x": 1 } }, "branches": { "ok": "b" } },
        "b": { "id": "b", "node_key": "end" }
    } });
    let active = call(
        &app,
        &auth,
        Method::PUT,
        &format!("/api/v1/workflows/{id}"),
        Some(json!({ "name": "Draft", "status": "active", "definition": fixed, "cron": "0 8 * * 1" })),
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        (active["status"].as_str(), active["cron"].as_str()),
        (Some("active"), Some("0 8 * * 1"))
    );
    assert_eq!(active["validation_errors"], json!([]));
    assert_eq!(
        active["definition"]["nodes"]["a"]["input"],
        json!({ "fields": { "x": 1 } })
    );
    assert_eq!(active["created_at"], draft["created_at"]);
    let check = call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/workflows/{id}/validate"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(check, json!({ "valid": true, "issues": [] }));

    // Unsaved drafts validate without being stored.
    let draft_check = call(
        &app,
        &auth,
        Method::POST,
        "/api/v1/workflows/validate",
        Some(json!({ "name": "", "definition": broken })),
        StatusCode::OK,
    )
    .await;
    assert_eq!(draft_check["valid"], false);
    assert!(
        draft_check["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["node_id"] == "b")
    );
    let draft_check = call(
        &app,
        &auth,
        Method::POST,
        "/api/v1/workflows/validate",
        Some(json!({ "name": "x", "status": "active", "definition": fixed })),
        StatusCode::OK,
    )
    .await;
    assert_eq!(draft_check, json!({ "valid": true, "issues": [] }));

    let list = call(
        &app,
        &auth,
        Method::GET,
        "/api/v1/workflows",
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(list[0]["node_count"], 2);
    let fetched = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/workflows/{id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(fetched, active);

    // An inactive workflow cannot run; a bad cron is an issue.
    call(
        &app,
        &auth,
        Method::POST,
        "/api/v1/workflows",
        Some(
            json!({ "name": "Bad cron", "status": "active", "cron": "nope", "definition": fixed }),
        ),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    call(
        &app,
        &auth,
        Method::POST,
        "/api/v1/workflows",
        Some(json!({ "name": " " })),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;

    call(
        &app,
        &auth,
        Method::DELETE,
        &format!("/api/v1/workflows/{id}"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/workflows/{id}"),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
}

// 2
#[tokio::test]
async fn multipart_run_feeds_csv_reader() {
    let (app, auth) = app().await;
    let id = create_active(
        &app,
        &auth,
        "Import CSV",
        vec![
            node(
                "csv_reader",
                json!({ "file": "{{$input.files.0.rel_path}}", "delimiter": ";" }),
                json!({ "ok": "end" }),
            ),
            node(
                "end",
                json!({ "output": { "rows": "{{csv_reader.rows}}", "note": "{{$input.note}}" } }),
                json!({}),
            ),
        ],
    )
    .await;
    let csv = "\u{feff}Data;Descricao;Valor\n2026-01-02;\"Mercado; Lisboa\";12,50\n";
    let (content_type, body) = multipart(&[
        ("input", None, br#"{ "note": "january" }"#),
        ("files", Some("Extrato Jan.csv"), csv.as_bytes()),
    ]);
    let res = app
        .send_raw(
            Method::POST,
            &format!("/api/v1/workflows/{id}/run"),
            Some(auth.clone()),
            &content_type,
            body,
        )
        .await;
    assert_eq!(
        res.status,
        StatusCode::ACCEPTED,
        "{}",
        String::from_utf8_lossy(&res.body)
    );
    let job = res.json();
    assert_eq!(job["status"], "ready");
    let job_id = job["id"].as_str().unwrap();

    let detail = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/jobs/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        detail["input"]["files"],
        json!([{ "filename": "Extrato Jan.csv", "rel_path": "uploads/Extrato_Jan.csv", "size_bytes": csv.len() }])
    );

    idle(&app).await;
    let done = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/history/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(done["entry"]["status"], "completed");
    // History keeps the graph that ran and each node's result for the trace view.
    assert_eq!(
        done["workflow_snapshot"]["nodes"]["csv_reader"]["node_key"],
        "csv_reader"
    );
    assert_eq!(done["results"]["csv_reader"]["branch"], "ok");
    assert_eq!(
        done["results"]["csv_reader"]["value"]["rows"][0]["Valor"],
        "12,50"
    );
    assert_eq!(
        done["output"],
        json!({ "rows": [{ "Data": "2026-01-02", "Descricao": "Mercado; Lisboa", "Valor": "12,50" }], "note": "january" })
    );
    call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/jobs/{job_id}"),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;

    // JSON runs, scopes and bad uploads.
    let reader = app.api_token("read_only").await;
    let trigger = app.api_token("trigger").await;
    let res = app
        .send(
            Method::POST,
            &format!("/api/v1/workflows/{id}/run"),
            Some(reader),
            Some(json!({})),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app
        .send(
            Method::POST,
            &format!("/api/v1/workflows/{id}/run"),
            Some(trigger.clone()),
            Some(json!({ "input": { "note": "x" } })),
        )
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED);
    let (content_type, body) = multipart(&[("files", Some("../../etc/passwd"), b"x")]);
    let res = app
        .send_raw(
            Method::POST,
            &format!("/api/v1/workflows/{id}/run"),
            Some(trigger),
            &content_type,
            body,
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let jobs = call(
        &app,
        &auth,
        Method::GET,
        "/api/v1/jobs",
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        jobs["jobs"].as_array().unwrap().len(),
        1,
        "the rejected upload created no job"
    );
    let ws_root = app.data.path().join("workspace");
    let dirs = std::fs::read_dir(&ws_root).map(|d| d.count()).unwrap_or(0);
    assert_eq!(dirs, 0, "no workspace left behind");
}

// 3
#[tokio::test]
async fn file_upload_resume_with_multipart() {
    let (app, auth) = app().await;
    let id = create_active(
        &app,
        &auth,
        "Upload invoice",
        vec![
            node("file_upload", json!({ "title": "Upload the invoice", "message": "PDF please", "accepted_extensions": [".pdf"] }), json!({ "uploaded": "end" })),
            node("end", json!({}), json!({})),
        ],
    )
    .await;
    let job = call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/workflows/{id}/run"),
        Some(json!({})),
        StatusCode::ACCEPTED,
    )
    .await;
    let job_id = job["id"].as_str().unwrap();
    idle(&app).await;

    let jobs = call(
        &app,
        &auth,
        Method::GET,
        "/api/v1/jobs?status=waiting_user",
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(jobs["waiting_user_count"], 1);
    assert_eq!(jobs["jobs"][0]["waiting_title"], "Upload the invoice");
    let detail = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/jobs/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(detail["waiting_prompt"]["kind"], "file_upload");

    // A trigger token may run but not answer prompts.
    let trigger = app.api_token("trigger").await;
    let pdf = b"%PDF-1.4 synthetic";
    let (content_type, body) = multipart(&[("files", Some("invoice.pdf"), pdf)]);
    let res = app
        .send_raw(
            Method::POST,
            &format!("/api/v1/jobs/{job_id}/resume"),
            Some(trigger),
            &content_type,
            body.clone(),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    let res = app
        .send_raw(
            Method::POST,
            &format!("/api/v1/jobs/{job_id}/resume"),
            Some(auth.clone()),
            &content_type,
            body.clone(),
        )
        .await;
    assert_eq!(
        res.status,
        StatusCode::ACCEPTED,
        "{}",
        String::from_utf8_lossy(&res.body)
    );
    assert_eq!(res.json()["status"], "ready");
    let again = app
        .send_raw(
            Method::POST,
            &format!("/api/v1/jobs/{job_id}/resume"),
            Some(auth.clone()),
            &content_type,
            body,
        )
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT, "no longer waiting");

    idle(&app).await;
    let done = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/history/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(done["entry"]["status"], "completed");
    assert_eq!(
        done["output"],
        json!({ "files": [{ "filename": "invoice.pdf", "rel_path": "uploads/invoice.pdf", "size_bytes": pdf.len() }] })
    );
    let history = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/history?workflow_id={id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(history.as_array().unwrap().len(), 1);

    // Cancelling a waiting job archives it as cancelled.
    let job = call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/workflows/{id}/run"),
        None,
        StatusCode::ACCEPTED,
    )
    .await;
    let waiting = job["id"].as_str().unwrap();
    idle(&app).await;
    call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/jobs/{waiting}/cancel"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let cancelled = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/history/{waiting}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(cancelled["entry"]["status"], "cancelled");
    call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/jobs/{waiting}/cancel"),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
}

// 4
#[tokio::test]
async fn failed_jobs_workspace_retry_and_dismiss() {
    let (app, auth) = app().await;
    let failing = |expr: &str| {
        vec![
            node(
                "transform",
                json!({ "eval_expressions": true, "fields": { "cents": expr } }),
                json!({ "ok": "end" }),
            ),
            node("end", json!({}), json!({})),
        ]
    };
    let id = create_active(
        &app,
        &auth,
        "Parse amount",
        failing("to_cents($input.amount)"),
    )
    .await;
    let id = id.as_str();
    let run = |input: &'static str| {
        let (content_type, body) = multipart(&[
            ("input", None, input.as_bytes()),
            ("files", Some("notes.txt"), b"synthetic notes"),
        ]);
        let app = &app;
        let auth = auth.clone();
        async move {
            let res = app
                .send_raw(
                    Method::POST,
                    &format!("/api/v1/workflows/{id}/run"),
                    Some(auth),
                    &content_type,
                    body,
                )
                .await;
            assert_eq!(res.status, StatusCode::ACCEPTED);
            res.json()["id"].as_str().unwrap().to_owned()
        }
    };
    let job_id = run(r#"{ "amount": "abc" }"#).await;
    idle(&app).await;

    let failed = call(
        &app,
        &auth,
        Method::GET,
        "/api/v1/jobs?status=failed",
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(failed["jobs"][0]["id"], job_id.as_str());
    assert!(
        failed["jobs"][0]["last_error"]
            .as_str()
            .unwrap()
            .contains("cents")
    );

    let files = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/jobs/{job_id}/workspace"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(files[0]["rel_path"], "uploads/notes.txt");
    let res = app
        .get(
            &format!("/api/v1/jobs/{job_id}/workspace/uploads/notes.txt"),
            Some(auth.clone()),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body, b"synthetic notes");
    assert_eq!(res.header(header::X_CONTENT_TYPE_OPTIONS), Some("nosniff"));
    let res = app
        .get(
            &format!("/api/v1/jobs/{job_id}/workspace/..%2F..%2Fconfig.json"),
            Some(auth.clone()),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = app
        .get(
            &format!("/api/v1/jobs/{job_id}/workspace/missing.txt"),
            Some(auth.clone()),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // Step retry re-runs the same snapshot: it fails again.
    let retried = call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/jobs/{job_id}/retry"),
        Some(json!({ "mode": "step" })),
        StatusCode::ACCEPTED,
    )
    .await;
    assert_eq!(retried["status"], "ready");
    idle(&app).await;
    let job = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/jobs/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(job["job"]["status"], "failed");

    // Fix the workflow, then restart on the latest version.
    let nodes: serde_json::Map<String, Value> = failing("to_cents(\"0\")")
        .into_iter()
        .map(|n| (n["id"].as_str().unwrap().to_owned(), n))
        .collect();
    call(
        &app,
        &auth,
        Method::PUT,
        &format!("/api/v1/workflows/{id}"),
        Some(
            json!({ "name": "Parse amount", "status": "active", "definition": { "nodes": nodes } }),
        ),
        StatusCode::OK,
    )
    .await;
    call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/jobs/{job_id}/retry"),
        Some(json!({ "mode": "latest" })),
        StatusCode::ACCEPTED,
    )
    .await;
    idle(&app).await;
    let done = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/history/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(done["entry"]["status"], "completed");
    assert_eq!(
        done["output"],
        json!({ "cents": 0 }),
        "end without output passes the previous output on"
    );

    // Only failed jobs can be retried or dismissed.
    call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/jobs/{job_id}/retry"),
        Some(json!({ "mode": "step" })),
        StatusCode::NOT_FOUND,
    )
    .await;

    call(&app, &auth, Method::PUT, &format!("/api/v1/workflows/{id}"),
         Some(json!({ "name": "Parse amount", "status": "active", "definition": { "nodes": failing("to_cents($input.amount)")
             .into_iter().map(|n| (n["id"].as_str().unwrap().to_owned(), n)).collect::<serde_json::Map<_, _>>() } })),
         StatusCode::OK).await;
    let second = run(r#"{ "amount": "nope" }"#).await;
    idle(&app).await;
    call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/jobs/{second}/dismiss"),
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let dismissed = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/history/{second}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(dismissed["entry"]["status"], "failed");
    assert!(
        dismissed["entry"]["last_error"]
            .as_str()
            .unwrap()
            .contains("cents")
    );
    call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/jobs/{second}/workspace"),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    assert!(
        !app.data.path().join("workspace").join(&second).exists(),
        "workspace deleted"
    );
}

#[tokio::test]
async fn events_and_dedup_routes() {
    let (app, auth) = app().await;
    let listener = create_active(
        &app,
        &auth,
        "Listener",
        vec![node("start", json!({}), json!({}))],
    )
    .await;
    let res = call(&app, &auth, Method::PUT, &format!("/api/v1/workflows/{listener}"),
        Some(json!({ "name": "Listener", "status": "active", "subscribed_events": ["custom.ping"],
                     "definition": { "nodes": { "start": { "id": "start", "node_key": "start" } } } })), StatusCode::OK).await;
    assert_eq!(res["subscribed_events"], json!(["custom.ping"]));

    let trigger = app.api_token("trigger").await;
    let res = app
        .send(
            Method::POST,
            "/api/v1/events/emit",
            Some(trigger.clone()),
            Some(json!({ "name": "custom.ping", "data": { "n": 1 } })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let spawned = res.json()["spawned_job_ids"].as_array().unwrap().clone();
    assert_eq!(spawned.len(), 1);
    let res = app
        .send(
            Method::POST,
            "/api/v1/events/emit",
            Some(trigger),
            Some(json!({ "name": "finance.invoice.paid" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    idle(&app).await;
    let done = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/history/{}", spawned[0].as_str().unwrap()),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        (
            done["entry"]["trigger_kind"].as_str(),
            done["output"].clone()
        ),
        (Some("event"), json!({ "n": 1 }))
    );

    let dedup = caviar_storage::dedup::DedupRepo::new(app.state.db.clone());
    let now = caviar_storage::time::now();
    dedup
        .check_and_insert(
            "mail",
            "<m1@example.test>",
            Some(r#"{"job":"x"}"#),
            None,
            now,
        )
        .await
        .unwrap();
    dedup
        .check_and_insert("bank", "TX-1", None, None, now)
        .await
        .unwrap();
    let keys = call(
        &app,
        &auth,
        Method::GET,
        "/api/v1/dedup?scope=mail",
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(keys.as_array().unwrap().len(), 1);
    assert_eq!(keys[0]["metadata"], json!({ "job": "x" }));
    call(
        &app,
        &auth,
        Method::DELETE,
        "/api/v1/dedup/mail/%3Cm1@example.test%3E",
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    call(
        &app,
        &auth,
        Method::DELETE,
        "/api/v1/dedup/mail/%3Cm1@example.test%3E",
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    let keys = call(
        &app,
        &auth,
        Method::GET,
        "/api/v1/dedup",
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(keys.as_array().unwrap().len(), 1);

    // Scopes: listed by prefix (active keys only), cleared at once, and dropped with their workflow.
    let reader = format!("proton_reader:{listener}");
    let expired = Some(now - chrono::Duration::hours(1));
    for (scope, key, expires_at) in [
        (reader.as_str(), "m1", None),
        (reader.as_str(), "m2", None),
        (reader.as_str(), "m3", expired),
        ("proton_reader:other", "m1", None),
    ] {
        dedup
            .check_and_insert(scope, key, None, expires_at, now)
            .await
            .unwrap();
    }
    let scopes = async |query: &str| {
        let path = format!("/api/v1/dedup/scopes{query}");
        call(&app, &auth, Method::GET, &path, None, StatusCode::OK).await
    };
    let listed = scopes("?prefix=proton_reader:").await;
    assert_eq!(listed.as_array().unwrap().len(), 2);
    let mine = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["scope"] == reader.as_str())
        .unwrap();
    assert_eq!(mine["count"], 2);
    assert!(mine["last_created_at"].is_string());
    assert_eq!(scopes("").await.as_array().unwrap().len(), 3);

    let other = "/api/v1/dedup/proton_reader:other";
    let read_only = app.api_token("read_only").await;
    let res = app.send(Method::DELETE, other, Some(read_only), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    for deleted in [1, 0] {
        let res = call(&app, &auth, Method::DELETE, other, None, StatusCode::OK).await;
        assert_eq!(res, json!({ "deleted": deleted }));
    }

    let path = format!("/api/v1/workflows/{listener}");
    call(
        &app,
        &auth,
        Method::DELETE,
        &path,
        None,
        StatusCode::NO_CONTENT,
    )
    .await;
    let left = scopes("").await;
    assert_eq!(left.as_array().unwrap().len(), 1);
    assert_eq!(left[0]["scope"], "bank");
}

// 5
#[tokio::test]
async fn runs_export_without_secrets() {
    let (app, auth) = app().await;
    let nodes = |expr: &str| {
        let input = json!({ "eval_expressions": true, "fields": { "cents": expr, "api_key": "$input.api_key" } });
        let mut shape = node("get_token", input, json!({ "ok": "end" }));
        shape["node_key"] = json!("transform");
        vec![shape, node("end", json!({}), json!({}))]
    };
    let export = async |id: &str| {
        let res = app
            .get(&format!("/api/v1/jobs/{id}/export"), Some(auth.clone()))
            .await;
        assert_eq!(res.status, StatusCode::OK);
        assert_eq!(
            res.header(header::CONTENT_TYPE),
            Some("application/json; charset=utf-8")
        );
        let filename = format!(
            "attachment; filename=\"caviar-run-fatura-n-1-{}.json\"",
            &id[id.len() - 8..]
        );
        assert_eq!(
            res.header(header::CONTENT_DISPOSITION),
            Some(filename.as_str())
        );
        res.json()
    };
    let input = json!({ "input": { "amount": "1.50", "api_key": "s3cret", "note": "hi" } });

    // Different names (they are unique) with the same slug.
    for (name, expr, live) in [
        ("Fatura nº 1!", "to_cents($input.amount)", false),
        ("Fatura nº 1?", "to_cents($input.note)", true),
    ] {
        let wf = create_active(&app, &auth, name, nodes(expr)).await;
        let job = call(
            &app,
            &auth,
            Method::POST,
            &format!("/api/v1/workflows/{wf}/run"),
            Some(input.clone()),
            StatusCode::ACCEPTED,
        )
        .await;
        let id = job["id"].as_str().unwrap();
        idle(&app).await;

        let body = export(id).await;
        assert_eq!(body["export_version"], 1);
        assert_eq!(body["caviar_version"], caviar_server::CRATE_VERSION);
        assert_eq!(body["job"]["id"], id);
        assert_eq!(body["job"]["live"], live);
        assert_eq!(body["job"]["is_debug"], false);
        assert_eq!(
            body["job"]["status"],
            if live { "failed" } else { "completed" }
        );
        assert_eq!(body["job"]["finished_at"].is_null(), live);
        assert_eq!(
            body["input"],
            json!({ "amount": "1.50", "api_key": "[REDACTED]", "note": "hi" })
        );
        // The node's id looks like a secret, but its definition stays readable.
        let step = &body["workflow_snapshot"]["nodes"]["get_token"];
        assert_eq!(step["node_key"], "transform");
        assert_eq!(step["input"]["fields"]["cents"], expr);
        assert_eq!(step["input"]["fields"]["api_key"], "[REDACTED]");
        assert_eq!(body["trace"][0]["node_id"], "get_token");
        assert!(body["redacted_keys_count"].as_u64().unwrap() >= 2);
        if live {
            assert!(body.get("output").is_none());
            assert!(
                body["job"]["last_error"]
                    .as_str()
                    .unwrap()
                    .contains("cents")
            );
        } else {
            assert_eq!(body["results"]["get_token"]["branch"], "ok");
            assert_eq!(body["output"]["cents"], 150);
        }
        assert!(!body.to_string().contains("s3cret"));
    }

    let unknown = "/api/v1/jobs/00000000-0000-7000-8000-000000000000/export";
    call(
        &app,
        &auth,
        Method::GET,
        unknown,
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    assert_eq!(
        app.get(unknown, None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn openapi_document_covers_the_api() {
    let (app, auth) = app().await;
    let res = app.get("/api/v1/openapi.json", None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    let doc = call(
        &app,
        &auth,
        Method::GET,
        "/api/v1/openapi.json",
        None,
        StatusCode::OK,
    )
    .await;
    assert!(doc["openapi"].as_str().unwrap().starts_with("3.1"));
    let paths = doc["paths"].as_object().unwrap();
    for expected in [
        "/api/v1/auth/login",
        "/api/v1/workflows",
        "/api/v1/workflows/{id}/run",
        "/api/v1/events/emit",
        "/api/v1/jobs",
        "/api/v1/jobs/{id}/export",
        "/api/v1/jobs/{id}/resume",
        "/api/v1/jobs/{id}/workspace/{path}",
        "/api/v1/history/{id}",
        "/api/v1/dedup/{scope}/{key}",
        "/api/v1/finance/invoices",
        "/api/v1/finance/summary",
        "/api/v1/packages/{id}/status",
        "/api/v1/config",
        "/api/v1/integrations/proton/status",
        "/api/v1/nodes/catalog",
        "/api/v1/stream",
        "/api/v1/openapi.json",
    ] {
        assert!(paths.contains_key(expected), "missing {expected}");
    }
    assert!(paths.keys().all(|p| p.starts_with("/api/v1/")));
    let schemas = doc["components"]["schemas"].as_object().unwrap();
    for name in [
        "WorkflowDto",
        "JobDetailDto",
        "InvoiceDto",
        "PackageDto",
        "SseEvent",
        "ApiErrorResponse",
    ] {
        assert!(schemas.contains_key(name), "missing schema {name}");
    }
    // The committed copy for the web client must match the server.
    let committed: Value = serde_json::from_str(include_str!("../../../web/openapi.json")).unwrap();
    assert_eq!(
        committed, doc,
        "web/openapi.json is stale: run `cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json`"
    );
}

/// With the live worker running, a fast job may finish before the handler answers:
/// run and resume must still return 202 with the job as queued.
#[tokio::test]
async fn run_and_resume_answer_under_the_live_worker() {
    let (app, auth) = app().await;
    let handle = app.state.engine.start().await.unwrap();
    let quick = create_active(
        &app,
        &auth,
        "Quick",
        vec![
            node(
                "transform",
                json!({ "fields": { "x": 1 } }),
                json!({ "ok": "end" }),
            ),
            node("end", json!({}), json!({})),
        ],
    )
    .await;
    let approve = create_active(
        &app,
        &auth,
        "Approve",
        vec![
            node(
                "await_validation",
                json!({ "title": "OK?", "message": "Approve?" }),
                json!({ "approved": "end", "rejected": "end" }),
            ),
            node("end", json!({}), json!({})),
        ],
    )
    .await;

    for _ in 0..25 {
        let job = call(
            &app,
            &auth,
            Method::POST,
            &format!("/api/v1/workflows/{quick}/run"),
            None,
            StatusCode::ACCEPTED,
        )
        .await;
        assert_eq!(job["status"], "ready");
    }
    for _ in 0..10 {
        let job = call(
            &app,
            &auth,
            Method::POST,
            &format!("/api/v1/workflows/{approve}/run"),
            None,
            StatusCode::ACCEPTED,
        )
        .await;
        let id = job["id"].as_str().unwrap().to_owned();
        let mut waiting = false;
        for _ in 0..200 {
            let res = app
                .get(&format!("/api/v1/jobs/{id}"), Some(auth.clone()))
                .await;
            if res.status == StatusCode::OK && res.json()["job"]["status"] == "waiting_user" {
                waiting = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert!(waiting);
        let resumed = call(
            &app,
            &auth,
            Method::POST,
            &format!("/api/v1/jobs/{id}/resume"),
            Some(json!({ "approved": true })),
            StatusCode::ACCEPTED,
        )
        .await;
        assert_eq!(
            (resumed["id"].as_str(), resumed["status"].as_str()),
            (Some(id.as_str()), Some("ready"))
        );
    }
    tokio::time::timeout(std::time::Duration::from_secs(5), handle.shutdown())
        .await
        .expect("graceful shutdown");
}

#[tokio::test]
async fn for_each_children_are_listed() {
    let (app, auth) = app().await;
    let child = create_active(
        &app,
        &auth,
        "Child",
        vec![node(
            "transform",
            json!({ "fields": { "v": "{{$input.item}}" } }),
            json!({}),
        )],
    )
    .await;
    let parent = create_active(
        &app,
        &auth,
        "Parent",
        vec![node(
            "for_each",
            json!({ "items": ["a", "b"], "workflow_id": child }),
            json!({}),
        )],
    )
    .await;
    let job = call(
        &app,
        &auth,
        Method::POST,
        &format!("/api/v1/workflows/{parent}/run"),
        Some(json!({})),
        StatusCode::ACCEPTED,
    )
    .await;
    let job_id = job["id"].as_str().unwrap().to_owned();
    // The parent spawns its children and waits.
    app.state.engine.tick_at(chrono::Utc::now()).await.unwrap();
    let live = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/jobs/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(live["job"]["status"], "waiting_children");
    let children = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/jobs/{job_id}/children"),
        None,
        StatusCode::OK,
    )
    .await;
    let children = children.as_array().unwrap();
    assert_eq!(children.len(), 2);
    assert!(
        children
            .iter()
            .all(|c| c["live"] == true && c["status"] == "ready")
    );
    let first = children[0]["id"].as_str().unwrap().to_owned();
    let first_detail = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/jobs/{first}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(first_detail["job"]["parent_job_id"], job_id.as_str());
    assert_eq!(first_detail["job"]["item_index"], 0);
    assert_eq!(first_detail["job"]["trigger_kind"], "sub_job");

    idle(&app).await;
    let children = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/jobs/{job_id}/children"),
        None,
        StatusCode::OK,
    )
    .await;
    let rows: Vec<(i64, &str, bool)> = children
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["item_index"].as_i64().unwrap(),
                c["status"].as_str().unwrap(),
                c["live"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(rows, [(0, "completed", false), (1, "completed", false)]);
    let history = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/history/{job_id}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        history["output"]["results"],
        json!([{ "v": "a" }, { "v": "b" }])
    );
    let entry = call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/history/{first}"),
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(entry["entry"]["parent_job_id"], job_id.as_str());
    call(
        &app,
        &auth,
        Method::GET,
        &format!("/api/v1/jobs/{}/children", uuid::Uuid::nil()),
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
}

#[tokio::test]
async fn workflow_folders_and_unique_names() {
    let (app, auth) = app().await;
    let send = |method: Method, uri: String, body: Value, expected: u16| {
        let (app, auth) = (&app, &auth);
        async move {
            let expected = StatusCode::from_u16(expected).unwrap();
            let body = (!body.is_null()).then_some(body);
            call(app, auth, method, &format!("/api/v1{uri}"), body, expected).await
        }
    };
    let folder = |name: &'static str, parent: Value| {
        let body = json!({ "name": name, "parent_id": parent });
        let created = send(Method::POST, "/workflow-folders".into(), body, 201);
        async move { created.await["id"].clone() }
    };
    let path = |base: &str, id: &Value| format!("/{base}/{}", id.as_str().unwrap());

    let finance = folder(" Finance ", Value::Null).await;
    let invoices = folder("Invoices", finance.clone()).await;
    let archive = folder("Archive", invoices.clone()).await;
    // Names are unique among siblings only.
    folder("Invoices", Value::Null).await;
    let duplicate = json!({ "name": "INVOICES", "parent_id": finance });
    let err = send(Method::POST, "/workflow-folders".into(), duplicate, 409).await;
    assert_eq!(err["code"], "duplicate_folder_name");
    let unknown = "00000000-0000-0000-0000-000000000000";
    for bad in [
        json!({ "name": "  " }),
        json!({ "name": "x", "parent_id": unknown }),
    ] {
        send(Method::POST, "/workflow-folders".into(), bad, 422).await;
    }

    // Rename and move, but never into itself.
    let uri = path("workflow-folders", &finance);
    for inside in [&finance, &invoices, &archive] {
        let body = json!({ "name": "Finance", "parent_id": inside });
        send(Method::PUT, uri.clone(), body, 422).await;
    }
    let renamed = send(Method::PUT, uri, json!({ "name": "Money" }), 200).await;
    assert_eq!(renamed["name"], "Money");
    let missing = format!("/workflow-folders/{unknown}");
    send(Method::PUT, missing.clone(), json!({ "name": "x" }), 404).await;
    send(Method::DELETE, missing, Value::Null, 404).await;

    // A workflow in a folder: kept by PUT, moved by PATCH.
    let body = json!({ "name": "Import", "folder_id": invoices });
    let wf = send(Method::POST, "/workflows".into(), body.clone(), 201).await;
    assert_eq!(wf["folder_id"], invoices);
    let wf_uri = path("workflows", &wf["id"]);
    let saved = send(Method::PUT, wf_uri.clone(), body, 200).await;
    assert_eq!(saved["folder_id"], invoices);
    let move_uri = format!("{wf_uri}/folder");
    let to_root = json!({ "folder_id": null });
    let moved = send(Method::PATCH, move_uri.clone(), to_root, 200).await;
    assert!(moved.get("folder_id").is_none());
    let bad = json!({ "folder_id": unknown });
    send(Method::PATCH, move_uri.clone(), bad.clone(), 422).await;
    let nowhere = format!("/workflows/{unknown}/folder");
    send(Method::PATCH, nowhere, json!({ "folder_id": null }), 404).await;
    let into = json!({ "folder_id": invoices });
    send(Method::PATCH, move_uri, into, 200).await;
    let body = json!({ "name": "Other", "folder_id": unknown });
    send(Method::POST, "/workflows".into(), body, 422).await;

    // Workflow names are unique everywhere, ignoring case (not only in ASCII).
    let err = send(
        Method::POST,
        "/workflows".into(),
        json!({ "name": " IMPORT " }),
        409,
    )
    .await;
    assert_eq!(err["code"], "duplicate_workflow_name");
    send(
        Method::POST,
        "/workflows".into(),
        json!({ "name": "Água" }),
        201,
    )
    .await;
    send(
        Method::POST,
        "/workflows".into(),
        json!({ "name": "ÁGUA" }),
        409,
    )
    .await;
    send(Method::PUT, wf_uri.clone(), json!({ "name": "água" }), 409).await;

    // Deleting a folder moves what it holds to its parent.
    let uri = path("workflow-folders", &invoices);
    send(Method::DELETE, uri, Value::Null, 204).await;
    let wf = send(Method::GET, wf_uri, Value::Null, 200).await;
    assert_eq!(wf["folder_id"], finance);
    let folders = send(Method::GET, "/workflow-folders".into(), Value::Null, 200).await;
    let folders = folders.as_array().unwrap();
    let archived = folders.iter().find(|f| f["id"] == archive).unwrap();
    assert_eq!((folders.len(), &archived["parent_id"]), (3, &finance));
}

#[tokio::test]
async fn duplicating_copies_local_types() {
    let (app, auth) = app().await;
    let send = async |method: Method, uri: &str, body: Value, expected: u16| {
        let expected = StatusCode::from_u16(expected).unwrap();
        let body = (!body.is_null()).then_some(body);
        call(
            &app,
            &auth,
            method,
            &format!("/api/v1{uri}"),
            body,
            expected,
        )
        .await
    };
    let create = async |body: Value| send(Method::POST, "/types", body, 201).await["id"].clone();
    let wf = send(Method::POST, "/workflows", json!({ "name": "Mail" }), 201).await;
    let wf_id = wf["id"].as_str().unwrap();
    let text = json!([{ "name": "x", "field_type": { "kind": "string" } }]);
    let local = |name: &str, fields: &Value| {
        create(json!({ "name": name, "workflow_id": wf_id, "fields": fields }))
    };
    let folder = send(
        Method::POST,
        "/type-folders",
        json!({ "name": "email" }),
        201,
    )
    .await;
    let shared = create(json!({ "name": "Shared", "folder_id": folder["id"], "fields": text }));
    let shared = shared.await;
    let input = local("Input", &text).await;
    let nested = local("Nested", &text).await;
    let fields = json!([
        { "name": "n", "field_type": { "kind": "array", "items": { "kind": "struct", "type_id": nested } } },
        { "name": "s", "field_type": { "kind": "struct", "type_id": shared } },
    ]);
    let output = local("Output", &fields).await;
    let status = create(
        json!({ "name": "Status", "kind": "enum", "workflow_id": wf_id,
        "enum_values": [{ "value": "open" }] }),
    );
    let status = status.await;

    let mut llm = node(
        "gemini",
        json!({ "prompt": "x", "output_type_id": output }),
        json!({}),
    );
    llm["output_type_id"] = output.clone();
    let question = json!({ "type": "choice", "instructions": "?", "enum_type_id": status });
    let questions = json!({ "input": "x", "questions": { "q": question } });
    let mut copy_shared = node("transform", json!({ "fields": {} }), json!({}));
    copy_shared["output_type_id"] = shared.clone();
    let saved = json!({ "name": "Mail", "input_type_id": input, "definition": { "nodes": {
        "gemini": llm,
        "gemini_decision": node("gemini_decision", questions, json!({})),
        "transform": copy_shared,
    } } });
    let wf_uri = format!("/workflows/{wf_id}");
    send(Method::PUT, &wf_uri, saved, 200).await;

    let duplicate_uri = format!("{wf_uri}/duplicate");
    let copy = send(Method::POST, &duplicate_uri, json!({}), 201).await;
    assert_eq!(copy["name"], "Copy of Mail");
    assert_eq!(copy["status"], "inactive");
    let second = send(Method::POST, &duplicate_uri, json!({ "name": " " }), 201).await;
    assert_eq!(second["name"], "Copy of Mail (2)");
    let named = send(
        Method::POST,
        &duplicate_uri,
        json!({ "name": " Post " }),
        201,
    )
    .await;
    assert_eq!(named["name"], "Post");
    let err = send(Method::POST, &duplicate_uri, json!({ "name": "MAIL" }), 409).await;
    assert_eq!(err["code"], "duplicate_workflow_name");
    let missing = "/workflows/00000000-0000-0000-0000-000000000000/duplicate";
    send(Method::POST, missing, json!({}), 404).await;

    // Every local type has its own copy, and everything in the copy refers to those.
    let copy_id = copy["id"].as_str().unwrap();
    let types_uri = format!("/types?workflow_id={copy_id}&local_only=true");
    let copied = send(Method::GET, &types_uri, Value::Null, 200).await;
    let by_name = |name: &str| {
        let types = copied.as_array().unwrap();
        types.iter().find(|t| t["name"] == name).unwrap().clone()
    };
    assert_eq!(copied.as_array().unwrap().len(), 4);
    for (name, original) in [
        ("Input", &input),
        ("Nested", &nested),
        ("Output", &output),
        ("Status", &status),
    ] {
        assert_ne!(&by_name(name)["id"], original);
        assert_eq!(by_name(name)["workflow_id"], copy["id"]);
    }
    let new_output = by_name("Output");
    let fields = &new_output["fields"];
    assert_eq!(
        fields[0]["field_type"]["items"]["type_id"],
        by_name("Nested")["id"]
    );
    assert_eq!(fields[1]["field_type"]["type_id"], shared);
    assert_eq!(copy["input_type_id"], by_name("Input")["id"]);
    let nodes = &copy["definition"]["nodes"];
    assert_eq!(nodes["gemini"]["output_type_id"], new_output["id"]);
    assert_eq!(nodes["gemini"]["input"]["output_type_id"], new_output["id"]);
    assert_eq!(
        nodes["gemini_decision"]["input"]["questions"]["q"]["enum_type_id"],
        by_name("Status")["id"]
    );
    assert_eq!(nodes["transform"]["output_type_id"], shared);
    let copy_uri = format!("/workflows/{copy_id}");
    assert_eq!(send(Method::GET, &copy_uri, Value::Null, 200).await, copy);

    // Another workflow's local type is refused; summaries name the input type.
    let other = send(Method::POST, "/workflows", json!({ "name": "Other" }), 201).await;
    let other_uri = format!("/workflows/{}", other["id"].as_str().unwrap());
    let stolen = json!({ "name": "Other", "input_type_id": input });
    send(Method::PUT, &other_uri, stolen, 422).await;
    let typed = json!({ "name": "Other", "input_type_id": shared });
    send(Method::PUT, &other_uri, typed, 200).await;
    let list = send(Method::GET, "/workflows", Value::Null, 200).await;
    let type_of = |name: &str| {
        let list = list.as_array().unwrap();
        list.iter().find(|w| w["name"] == name).unwrap()["input_type_name"].clone()
    };
    assert_eq!(type_of("Other"), "email/Shared");
    assert_eq!(type_of("Copy of Mail"), "Input");

    // Deleting the original only takes its own types along.
    send(Method::DELETE, &wf_uri, Value::Null, 204).await;
    let gone = format!("/types/{}", input.as_str().unwrap());
    send(Method::GET, &gone, Value::Null, 404).await;
    assert_eq!(
        send(Method::GET, &types_uri, Value::Null, 200).await,
        copied
    );
    assert_eq!(send(Method::GET, &copy_uri, Value::Null, 200).await, copy);
}
