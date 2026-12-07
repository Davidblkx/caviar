mod common;

use axum::http::{Method, StatusCode, header};
use common::TestApp;
use serde_json::json;
use wiremock::matchers::{body_json, header as header_eq, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn session_login_me_logout() {
    let app = TestApp::new().await;

    // No credentials.
    let res = app.get("/api/v1/auth/me", None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    assert_eq!(res.json()["code"], "unauthorized");

    // Wrong password.
    let res = app
        .send(
            Method::POST,
            "/api/v1/auth/login",
            None,
            Some(json!({ "password": "nope" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    assert_eq!(res.json()["code"], "invalid_credentials");
    assert!(res.header(header::SET_COOKIE).is_none());

    // Right password: cookie attributes.
    let res = app
        .send(
            Method::POST,
            "/api/v1/auth/login",
            None,
            Some(json!({ "password": common::PASSWORD })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let set_cookie = res.header(header::SET_COOKIE).unwrap().to_owned();
    assert!(set_cookie.starts_with("caviar_session="));
    for attr in ["HttpOnly", "SameSite=Lax", "Path=/", "Max-Age=2592000"] {
        assert!(set_cookie.contains(attr), "{set_cookie}");
    }
    assert!(
        !set_cookie.contains("Secure"),
        "secure_cookies is off in tests"
    );
    let cookie = (
        header::COOKIE,
        set_cookie.split(';').next().unwrap().to_owned(),
    );

    let res = app.get("/api/v1/auth/me", Some(cookie.clone())).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json(),
        json!({ "authenticated": true, "kind": "session", "scope": "full" })
    );

    // Logout clears the cookie and invalidates the session server-side.
    let res = app
        .send(
            Method::POST,
            "/api/v1/auth/logout",
            Some(cookie.clone()),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert!(
        res.header(header::SET_COOKIE)
            .unwrap()
            .contains("Max-Age=0")
    );
    let res = app.get("/api/v1/auth/me", Some(cookie)).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);

    // A made-up cookie is rejected.
    let res = app
        .get(
            "/api/v1/auth/me",
            Some((header::COOKIE, "caviar_session=forged".into())),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_is_rate_limited() {
    let app = TestApp::new().await;
    for _ in 0..10 {
        let res = app
            .send(
                Method::POST,
                "/api/v1/auth/login",
                None,
                Some(json!({ "password": "x" })),
            )
            .await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    }
    // Even the right password is refused while blocked.
    let res = app
        .send(
            Method::POST,
            "/api/v1/auth/login",
            None,
            Some(json!({ "password": common::PASSWORD })),
        )
        .await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(res.header(header::RETRY_AFTER).is_some());
}

#[tokio::test]
async fn read_only_token_scopes_and_revocation() {
    let app = TestApp::new().await;
    let session = app.login().await;
    let res = app
        .send(
            Method::POST,
            "/api/v1/tokens",
            Some(session.clone()),
            Some(json!({ "name": "Phone", "scope": "read_only", "expires_in_days": 30 })),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED);
    let created = res.json();
    let token = created["token"].as_str().unwrap().to_owned();
    assert!(token.starts_with("cvr_"));
    assert!(token.starts_with(created["token_prefix"].as_str().unwrap()));
    assert_eq!(created["scope"], "read_only");
    assert!(created["expires_at"].is_string());
    let bearer = (header::AUTHORIZATION, format!("Bearer {token}"));

    let res = app.get("/api/v1/auth/me", Some(bearer.clone())).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json(),
        json!({ "authenticated": true, "kind": "api_token", "scope": "read_only" })
    );

    // Session-only endpoints refuse Bearer tokens.
    let res = app.get("/api/v1/config", Some(bearer.clone())).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert_eq!(res.json()["code"], "session_required");
    let res = app
        .send(
            Method::POST,
            "/api/v1/tokens",
            Some(bearer.clone()),
            Some(json!({ "name": "escalate", "scope": "full" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    // Listing never exposes secrets or hashes.
    let res = app.get("/api/v1/tokens", Some(session.clone())).await;
    assert_eq!(res.status, StatusCode::OK);
    let listed = res.body.clone();
    let listed_text = String::from_utf8(listed).unwrap();
    assert!(!listed_text.contains(&token));
    assert!(!listed_text.contains("hash"));
    assert_eq!(res.json().as_array().unwrap().len(), 1);
    assert!(res.json()[0]["last_used_at"].is_string());

    // Revoke.
    let id = created["id"].as_str().unwrap();
    let res = app
        .send(
            Method::DELETE,
            &format!("/api/v1/tokens/{id}"),
            Some(session.clone()),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = app.get("/api/v1/auth/me", Some(bearer)).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);

    // Unknown / malformed ids.
    for id in ["0190f3c4-0000-7000-8000-000000000000", "not-a-uuid"] {
        let res = app
            .send(
                Method::DELETE,
                &format!("/api/v1/tokens/{id}"),
                Some(session.clone()),
                None,
            )
            .await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{id}");
    }
}

#[tokio::test]
async fn token_creation_validates_input() {
    let app = TestApp::new().await;
    let session = app.login().await;
    for body in [
        json!({ "name": "  ", "scope": "full" }),
        json!({ "name": "x", "scope": "full", "expires_in_days": 0 }),
    ] {
        let res = app
            .send(
                Method::POST,
                "/api/v1/tokens",
                Some(session.clone()),
                Some(body.clone()),
            )
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    // Unknown scope is a JSON error, not a plain-text rejection.
    let res = app
        .send(
            Method::POST,
            "/api/v1/tokens",
            Some(session),
            Some(json!({ "name": "x", "scope": "admin" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["code"], "invalid_request");
}

#[tokio::test]
async fn config_redacts_and_preserves_secrets() {
    let app = TestApp::new().await;
    let session = app.login().await;

    // Set a secret.
    let res = app
        .send(
            Method::PUT,
            "/api/v1/config",
            Some(session.clone()),
            Some(json!({ "values": { "nodes": { "openrouter": { "api_key": "sk-or-secret" } } } })),
        )
        .await;
    assert_eq!(
        res.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&res.body)
    );
    assert_eq!(
        res.json()["values"]["nodes"]["openrouter"]["api_key"],
        "**HIDDEN**"
    );

    // Read it back redacted, with the schema.
    let res = app.get("/api/v1/config", Some(session.clone())).await;
    assert_eq!(res.status, StatusCode::OK);
    let mut body = res.json();
    assert!(!String::from_utf8_lossy(&res.body).contains("sk-or-secret"));
    assert_eq!(
        body["values"]["nodes"]["openrouter"]["api_key"],
        "**HIDDEN**"
    );
    assert_eq!(body["values"]["nodes"]["telegram"]["bot_token"], "");
    let schema = body["schema"].as_array().unwrap();
    let key_field = schema
        .iter()
        .find(|f| f["path"] == "nodes.openrouter.api_key")
        .unwrap();
    assert_eq!(key_field["is_secret"], true);
    assert_eq!(key_field["value_type"], json!({ "kind": "string" }));

    // Send the whole redacted snapshot back with one change.
    body["values"]["general"]["default_currency"] = json!("USD");
    let res = app
        .send(
            Method::PUT,
            "/api/v1/config",
            Some(session.clone()),
            Some(json!({ "values": body["values"] })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["values"]["general"]["default_currency"], "USD");
    assert_eq!(
        app.state
            .config
            .get_string("nodes.openrouter.api_key")
            .await
            .as_deref(),
        Some("sk-or-secret")
    );

    // Invalid values are a 422 with per-field details.
    let res = app
        .send(
            Method::PUT,
            "/api/v1/config",
            Some(session),
            Some(json!({ "values": { "engine": { "max_concurrent_jobs": 99 } } })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = res.json();
    assert_eq!(body["code"], "invalid_config");
    assert_eq!(body["details"][0]["path"], "engine.max_concurrent_jobs");
}

async fn configure_sidecar(app: &TestApp, session: &(header::HeaderName, String), url: &str) {
    let res = app
        .send(
            Method::PUT,
            "/api/v1/config",
            Some(session.clone()),
            Some(json!({ "values": { "nodes": { "proton": {
                "sidecar_url": url, "sidecar_token": "sidecar-secret"
            } } } })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
}

fn bridge_status(authenticated: bool) -> serde_json::Value {
    json!({
        "configured": true, "mode": "sidecar", "reachable": true,
        "authenticated": authenticated,
        "account": if authenticated { json!("someone@example.com") } else { json!(null) },
        "imap_ready": authenticated, "error": null
    })
}

#[tokio::test]
async fn proton_proxy_forwards_token_and_payloads() {
    let sidecar = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/status"))
        .and(header_eq("x-sidecar-token", "sidecar-secret"))
        .respond_with(ResponseTemplate::new(200).set_body_json(bridge_status(false)))
        .expect(1)
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/auth"))
        .and(header_eq("x-sidecar-token", "sidecar-secret"))
        .and(body_json(
            json!({ "email": "someone@example.com", "password": "valid-pass" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(bridge_status(true)))
        .expect(1)
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/auth"))
        .and(body_json(
            json!({ "email": "someone@example.com", "password": "wrong" }),
        ))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({ "error": "bad password" })))
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/logout"))
        .and(header_eq("x-sidecar-token", "sidecar-secret"))
        .respond_with(ResponseTemplate::new(200).set_body_json(bridge_status(false)))
        .expect(1)
        .mount(&sidecar)
        .await;

    let app = TestApp::new().await;
    let session = app.login().await;
    configure_sidecar(&app, &session, &format!("{}/", sidecar.uri())).await;

    let res = app
        .get("/api/v1/integrations/proton/status", Some(session.clone()))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json(), bridge_status(false));

    let res = app
        .send(
            Method::POST,
            "/api/v1/integrations/proton/auth",
            Some(session.clone()),
            Some(json!({ "email": "someone@example.com", "password": "valid-pass" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["authenticated"], true);

    // Sidecar 401 must not look like an expired Caviar session.
    let res = app
        .send(
            Method::POST,
            "/api/v1/integrations/proton/auth",
            Some(session.clone()),
            Some(json!({ "email": "someone@example.com", "password": "wrong" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["code"], "proton_rejected");
    assert_eq!(res.json()["error"], "bad password");

    let res = app
        .send(
            Method::POST,
            "/api/v1/integrations/proton/logout",
            Some(session.clone()),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["authenticated"], false);

    // Bearer tokens cannot use the proxy, even with full scope.
    let bearer = app.api_token("full").await;
    let res = app
        .get("/api/v1/integrations/proton/status", Some(bearer))
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn proton_status_reports_unreachable_sidecar() {
    let app = TestApp::new().await;
    let session = app.login().await;
    // Port 1 on localhost refuses connections.
    configure_sidecar(&app, &session, "http://127.0.0.1:1").await;

    let res = app
        .get("/api/v1/integrations/proton/status", Some(session.clone()))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let body = res.json();
    assert_eq!(body["reachable"], false);
    assert_eq!(body["configured"], true);
    assert!(body["error"].as_str().unwrap().contains("unreachable"));

    let res = app
        .send(
            Method::POST,
            "/api/v1/integrations/proton/logout",
            Some(session),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::BAD_GATEWAY);
    assert_eq!(res.json()["code"], "proton_unavailable");
}
