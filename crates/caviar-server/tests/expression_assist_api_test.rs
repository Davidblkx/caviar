//! `/api/v1/expressions/assist` against mock Gemini and OpenRouter servers.

mod common;

use axum::http::{Method, StatusCode, header};
use caviar_server::build_router;
use common::{TestApp, TestResponse};
use serde_json::{Value, json};
use wiremock::matchers::{header as has_header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const MODELS: &str = "/api/v1/expressions/assist/models";
const ASSIST: &str = "/api/v1/expressions/assist";
const GEMINI_KEY: &str = "synthetic-gemini-key";
const OPENROUTER_KEY: &str = "synthetic-openrouter-key";
const GEMINI_PATH: &str = "/models/gemini-default:generateContent";
const OPENROUTER_PATH: &str = "/chat/completions";

type Auth = (header::HeaderName, String);

/// An app whose providers are one mock server. Blank keys leave a provider unconfigured.
async fn app(gemini_key: &str, openrouter_key: &str, models: &str) -> (TestApp, Auth, MockServer) {
    let llm = MockServer::start().await;
    let registry =
        caviar_nodes::build_default_registry(caviar_server::http_client().unwrap()).unwrap();
    let mut app = TestApp::with_registry(registry).await;
    app.state.gemini_api_base = llm.uri();
    app.router = build_router(app.state.clone(), None);
    let settings = json!({
        "nodes": {
            "gemini": { "api_key": gemini_key, "default_model": "gemini-default" },
            "openrouter": {
                "api_key": openrouter_key,
                "base_url": format!("{}/", llm.uri()),
                "default_model": "acme/default",
            },
        },
        "studio": { "assistant": { "models": models } },
    });
    app.state
        .config
        .update(serde_json::from_value(settings).unwrap())
        .await
        .unwrap();
    let auth = app.login().await;
    (app, auth, llm)
}

fn request(prompt: &str) -> Value {
    json!({
        "mode": "expression",
        "node_id": "shape",
        "node_key": "transform",
        "field_name": "fields",
        "messages": [{ "role": "user", "content": prompt }],
    })
}

async fn assist(app: &TestApp, auth: &Auth, body: Value) -> TestResponse {
    let res = app
        .send(Method::POST, ASSIST, Some(auth.clone()), Some(body))
        .await;
    let text = String::from_utf8_lossy(&res.body);
    assert!(!text.contains(GEMINI_KEY) && !text.contains(OPENROUTER_KEY));
    res
}

fn answer(expression: &str) -> String {
    json!({ "expression": expression, "explanation": "Synthetic." }).to_string()
}

fn gemini_reply(text: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "candidates": [{ "finishReason": "STOP", "content": { "parts": [
            { "thought": true, "text": "{ thinking" },
            { "text": text },
        ] } }]
    }))
}

fn openrouter_reply(text: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_json(json!({ "choices": [{ "message": { "content": text } }] }))
}

/// Mounts replies given in order, one request each.
async fn replies(llm: &MockServer, at: &str, templates: Vec<ResponseTemplate>) {
    for template in templates {
        Mock::given(method("POST"))
            .and(path(at))
            .respond_with(template)
            .up_to_n_times(1)
            .expect(1)
            .mount(llm)
            .await;
    }
}

async fn sent(llm: &MockServer) -> Vec<Value> {
    let requests = llm.received_requests().await.unwrap();
    requests.iter().map(|r| r.body_json().unwrap()).collect()
}

fn ids(res: &TestResponse) -> Vec<String> {
    let body = res.json();
    let models = body["models"].as_array().unwrap();
    models
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn models_depend_on_the_configured_providers() {
    let listed = "Gemini/gemini-custom\nnot a model\n\nOpenRouter/acme/big:free, gemini/gemini-custom\nopenai/gpt";

    let (none, auth, _llm) = app("", " ", listed).await;
    let res = none.get(MODELS, Some(auth)).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json(),
        json!({ "models": [], "default_model": null,
                "gemini_configured": false, "openrouter_configured": false })
    );

    let (both, auth, _llm) = app(GEMINI_KEY, OPENROUTER_KEY, listed).await;
    let res = both.get(MODELS, Some(auth)).await;
    assert_eq!(
        ids(&res),
        [
            "gemini/gemini-custom",
            "openrouter/acme/big:free",
            "gemini/gemini-default",
            "openrouter/acme/default",
        ]
    );
    assert_eq!(res.json()["default_model"], "gemini/gemini-default");
    assert_eq!(
        res.json()["models"][1],
        json!({ "id": "openrouter/acme/big:free", "provider": "openrouter", "model": "acme/big:free" })
    );

    let (openrouter, auth, _llm) = app("", OPENROUTER_KEY, listed).await;
    let res = openrouter.get(MODELS, Some(auth)).await;
    assert_eq!(
        ids(&res),
        ["openrouter/acme/big:free", "openrouter/acme/default"]
    );
    assert_eq!(res.json()["default_model"], "openrouter/acme/default");
    assert_eq!(res.json()["gemini_configured"], false);

    // Without a default model, the first listed one of the provider.
    let blank = json!({ "nodes": { "openrouter": { "default_model": "" } } });
    let config = &openrouter.state.config;
    config
        .update(serde_json::from_value(blank).unwrap())
        .await
        .unwrap();
    let auth = openrouter.login().await;
    let res = openrouter.get(MODELS, Some(auth)).await;
    assert_eq!(res.json()["default_model"], "openrouter/acme/big:free");
}

#[tokio::test]
async fn gemini_answers_a_conversation() {
    let (app, auth, llm) = app(GEMINI_KEY, OPENROUTER_KEY, "").await;
    Mock::given(method("POST"))
        .and(path(GEMINI_PATH))
        .and(has_header("x-goog-api-key", GEMINI_KEY))
        .respond_with(gemini_reply(&answer("lower($vendor)")))
        .expect(1)
        .mount(&llm)
        .await;
    let mut body = request("make it lowercase");
    body["current_value"] = json!("$vendor");
    body["messages"] = json!([
        { "role": "user", "content": "the vendor" },
        { "role": "assistant", "content": "$vendor" },
        { "role": "user", "content": "make it lowercase" },
    ]);
    let res = assist(&app, &auth, body).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json(),
        json!({ "expression": "lower($vendor)", "explanation": "Synthetic.",
                "model": "gemini/gemini-default", "valid": true, "repaired": false })
    );

    let sent = &sent(&llm).await[0];
    let roles: Vec<&str> = sent["contents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["user", "model", "user"]);
    let config = &sent["generationConfig"];
    assert_eq!(config["responseMimeType"], "application/json");
    assert_eq!(
        config["responseJsonSchema"]["required"],
        json!(["expression", "explanation"])
    );
    // The docs, the function catalog and the node's own description are in the prompt.
    let system = sent["systemInstruction"]["parts"][0]["text"]
        .as_str()
        .unwrap();
    for part in [
        "Templates & Expressions",
        "concat(a, b, ...)",
        "Mode `expression`",
        "of type `transform`: Outputs a map",
        "$vendor",
    ] {
        assert!(system.contains(part), "{part}");
    }
}

#[tokio::test]
async fn openrouter_answers_in_a_code_fence() {
    let (app, auth, llm) = app("", OPENROUTER_KEY, "").await;
    Mock::given(method("POST"))
        .and(path(OPENROUTER_PATH))
        .and(has_header(
            "authorization",
            format!("Bearer {OPENROUTER_KEY}"),
        ))
        .respond_with(openrouter_reply(&format!(
            "```json\n{}\n```",
            answer("[\"{{$a}}\"]")
        )))
        .expect(1)
        .mount(&llm)
        .await;
    // A model that is not listed works too.
    let mut body = request("a list");
    body["model"] = json!("OpenRouter/acme/other");
    body["mode"] = json!("json");
    body["expected_json_kind"] = json!("array");
    let res = assist(&app, &auth, body).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["model"], "openrouter/acme/other");
    assert_eq!(res.json()["valid"], true);

    let sent = &sent(&llm).await[0];
    assert_eq!(sent["model"], "acme/other");
    assert_eq!(sent["response_format"], json!({ "type": "json_object" }));
    assert_eq!(sent["messages"][0]["role"], "system");
    assert_eq!(
        sent["messages"][1],
        json!({ "role": "user", "content": "a list" })
    );
}

#[tokio::test]
async fn secrets_never_reach_the_model() {
    let (app, auth, llm) = app(GEMINI_KEY, OPENROUTER_KEY, "").await;
    let bearer = "Bearer abcdefghijklmnop-hidden1";
    let mut body = request(&format!("use {bearer}"));
    body["mode"] = json!("json");
    body["current_value"] = json!("{ \"X-Api-Key\": \"hidden2\", \"keep\": \"draft-kept\", ");
    body["field_description"] = json!("https://me:hidden3@x.test/");
    body["workflow"] = json!({ "nodes": [
        { "id": "call", "node_key": "request", "input": {
            "url": "https://x.test/?api_key=hidden4",
            "headers": { "Authorization": "Basic hidden5" },
            "body": "{\"password\":\"hidden6\"}",
            "method": "workflow-kept",
        } },
    ], "edges": [] });
    body["variables"] = json!([{ "title": "Previous node", "vars": [
        // The value alone does not look like a secret: its key says so.
        { "expr": "call.body.api_key", "value_type": "string", "description": "Live value: \"hidden7\"", "live": true },
        { "expr": "$token", "value_type": "string", "description": "live: \"hidden8\"", "live": true },
        { "expr": "$raw", "value_type": "string", "description": "Live value: \"{\\\"client_secret\\\":\\\"hidden9\\\",\\\"n…\"", "live": true },
        { "expr": "$auth", "value_type": "string", "description": format!("live: \"{bearer}\""), "live": true },
        { "expr": "$vendor", "value_type": "string", "description": "live: \"variable-kept\"", "live": true },
    ] }]);
    // Both the first request and the repair are checked.
    let providers = [
        ("gemini/gemini-default", GEMINI_PATH),
        ("openrouter/acme/default", OPENROUTER_PATH),
    ];
    for (model, at) in providers {
        llm.reset().await;
        let reply = |text: &str| match at {
            GEMINI_PATH => gemini_reply(text),
            _ => openrouter_reply(text),
        };
        replies(&llm, at, vec![reply(&answer("{")), reply(&answer("{}"))]).await;
        body["model"] = json!(model);
        let res = assist(&app, &auth, body.clone()).await;
        assert_eq!(res.json()["repaired"], true, "{}", res.json());

        let sent = sent(&llm).await;
        assert_eq!(sent.len(), 2);
        for payload in sent {
            let text = payload.to_string();
            assert!(!text.contains("hidden"), "{model}: {text}");
            assert!(text.contains("[REDACTED]"));
            for kept in ["workflow-kept", "variable-kept", "draft-kept"] {
                assert!(text.contains(kept), "{model}: {kept}");
            }
        }
    }
}

#[tokio::test]
async fn syntax_errors_are_repaired_once() {
    let (app, auth, llm) = app(GEMINI_KEY, "", "").await;

    // Fixed by the second reply, which was told what was wrong.
    replies(
        &llm,
        GEMINI_PATH,
        vec![
            gemini_reply(&answer("unknown_fn($x)")),
            gemini_reply(&answer("lower($x)")),
        ],
    )
    .await;
    let res = assist(&app, &auth, request("lowercase x")).await.json();
    assert_eq!(res["expression"], "lower($x)");
    assert_eq!(
        (&res["valid"], &res["repaired"]),
        (&json!(true), &json!(true))
    );
    assert!(res.get("validation_error").is_none());
    let requests = sent(&llm).await;
    let turns = requests[1]["contents"].as_array().unwrap();
    assert_eq!(turns.len(), 3);
    assert!(
        turns[1]["parts"][0]["text"]
            .as_str()
            .unwrap()
            .contains("unknown_fn($x)")
    );
    let repair = turns[2]["parts"][0]["text"].as_str().unwrap();
    assert!(
        repair.contains("failed Caviar's syntax validator"),
        "{repair}"
    );
    assert!(repair.contains("unknown_fn"), "{repair}");

    // Still wrong: returned as it is, without a third attempt.
    llm.reset().await;
    replies(
        &llm,
        GEMINI_PATH,
        vec![
            gemini_reply(&answer("{{ $x")),
            gemini_reply(&answer("still {{ $x")),
        ],
    )
    .await;
    let mut body = request("x");
    body["mode"] = json!("template");
    let res = assist(&app, &auth, body).await.json();
    assert_eq!(res["expression"], "still {{ $x");
    assert_eq!(
        (&res["valid"], &res["repaired"]),
        (&json!(false), &json!(false))
    );
    assert!(res["validation_error"].is_string());

    // A failed repair keeps the first reply.
    llm.reset().await;
    replies(
        &llm,
        GEMINI_PATH,
        vec![gemini_reply(&answer("$x >")), ResponseTemplate::new(503)],
    )
    .await;
    let res = assist(&app, &auth, request("x")).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["expression"], "$x >");
    assert_eq!(res.json()["valid"], false);
}

#[tokio::test]
async fn unusable_requests_are_rejected() {
    let (nothing, auth, _llm) = app("", "", "gemini/gemini-custom").await;
    let res = assist(&nothing, &auth, request("x")).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    let error = res.json()["error"].as_str().unwrap().to_owned();
    assert!(error.contains("API key in Settings"), "{error}");

    let (app, auth, llm) = app(GEMINI_KEY, "", "").await;
    let with = |field: &str, value: Value| {
        let mut body = request("x");
        body[field] = value;
        body
    };
    for (body, expected) in [
        (
            with("model", json!("openrouter/acme/x")),
            "OpenRouter API key is not configured",
        ),
        (with("model", json!("gpt-x")), "is not a model"),
        (with("messages", json!([])), "must end with an instruction"),
        (
            with("messages", json!([{ "role": "user", "content": " " }])),
            "must end with an instruction",
        ),
        (
            with("messages", json!([{ "role": "assistant", "content": "x" }])),
            "must end with an instruction",
        ),
    ] {
        let res = assist(&app, &auth, body).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST);
        let error = res.json()["error"].as_str().unwrap().to_owned();
        assert!(error.contains(expected), "{error}");
    }
    assert!(sent(&llm).await.is_empty());

    let reader = app.api_token("read_only").await;
    assert_eq!(
        app.get(MODELS, Some(reader.clone())).await.status,
        StatusCode::OK
    );
    let res = assist(&app, &reader, request("x")).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn provider_failures_are_explained() {
    let (app, auth, llm) = app(GEMINI_KEY, "", "").await;
    let error = |message: &str| json!({ "error": { "message": message } });
    for (template, status, expected) in [
        (
            ResponseTemplate::new(400).set_body_json(error("API key not valid")),
            StatusCode::UNPROCESSABLE_ENTITY,
            "API key not valid",
        ),
        (
            ResponseTemplate::new(429).set_body_json(error("Quota exceeded")),
            StatusCode::BAD_GATEWAY,
            "Quota exceeded",
        ),
        (
            ResponseTemplate::new(200)
                .set_body_json(json!({ "promptFeedback": { "blockReason": "SAFETY" } })),
            StatusCode::BAD_GATEWAY,
            "blocked the prompt",
        ),
        (
            gemini_reply("Sure! Use lower($x)."),
            StatusCode::BAD_GATEWAY,
            "expected format",
        ),
    ] {
        llm.reset().await;
        replies(&llm, GEMINI_PATH, vec![template]).await;
        let res = assist(&app, &auth, request("x")).await;
        assert_eq!(res.status, status);
        let error = res.json()["error"].as_str().unwrap().to_owned();
        assert!(
            error.contains("Gemini") && error.contains(expected),
            "{error}"
        );
    }
}
