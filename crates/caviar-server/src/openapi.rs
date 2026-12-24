//! OpenAPI 3.1 document of `/api/v1/*`, built from the same annotated handlers as the
//! router (so a route cannot exist undocumented).

use std::sync::LazyLock;

use axum::http::header;
use axum::response::{IntoResponse, Response};
use caviar_protocol::jobs::UploadedFileDto;
use caviar_protocol::sse::SseEvent;
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::auth::{RequireRead, SESSION_COOKIE};
use crate::{
    AppState, auth, catalog_api, config_api, debug_api, expression_assist, files_api, finance_api,
    github_api, jobs_api, notifications_api, packages_api, proton_api, sse_api, tickets_api,
    types_api, workflows_api,
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Caviar API",
        description = "Self-hosted assistant and durable workflow runner. Every endpoint \
                       accepts the browser session cookie or a Bearer API token whose scope \
                       (read_only ⊂ trigger ⊂ full) covers it; token management, settings \
                       and Proton sign-in need the session."
    ),
    modifiers(&SecuritySchemes),
    security(("session" = []), ("bearer" = [])),
    components(schemas(SseEvent, UploadedFileDto)),
    tags(
        (name = "auth"), (name = "config"), (name = "proton"), (name = "github"), (name = "files"),
        (name = "catalog"), (name = "stream"), (name = "workflows"), (name = "jobs"),
        (name = "debug"), (name = "types"), (name = "finance"), (name = "packages"), (name = "tickets"),
        (name = "notifications"),
        (name = "meta"),
    )
)]
struct ApiDoc;

struct SecuritySchemes;

impl Modify for SecuritySchemes {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new(SESSION_COOKIE))),
        );
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
    }
}

/// Every `/api/v1` route, relative to `/api/v1`.
pub fn v1_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .merge(auth::routes())
        .merge(config_api::routes())
        .merge(proton_api::routes())
        .merge(github_api::routes())
        .merge(files_api::routes())
        .merge(catalog_api::routes())
        .merge(expression_assist::routes())
        .merge(sse_api::routes())
        .merge(workflows_api::routes())
        .merge(jobs_api::routes())
        .merge(debug_api::routes())
        .merge(finance_api::routes())
        .merge(packages_api::routes())
        .merge(tickets_api::routes())
        .merge(types_api::routes())
        .merge(notifications_api::routes())
        .routes(routes!(openapi_json))
}

/// The OpenAPI document, with paths under `/api/v1`.
pub fn api_doc() -> utoipa::openapi::OpenApi {
    let (_, mut doc) = OpenApiRouter::with_openapi(ApiDoc::openapi())
        .nest("/api/v1", v1_routes())
        .split_for_parts();
    // Axum's catch-all `{*path}` is a plain `{path}` parameter in OpenAPI.
    doc.paths.paths = std::mem::take(&mut doc.paths.paths)
        .into_iter()
        .map(|(path, item)| (path.replace("{*", "{"), item))
        .collect();
    doc
}

static DOC_JSON: LazyLock<String> = LazyLock::new(|| {
    api_doc()
        .to_pretty_json()
        .expect("the OpenAPI document serializes")
});

/// This API's OpenAPI 3.1 document.
#[utoipa::path(get, path = "/openapi.json", tag = "meta",
    responses((status = 200, description = "OpenAPI 3.1 document", body = std::collections::BTreeMap<String, serde_json::Value>)))]
async fn openapi_json(_: RequireRead) -> Response {
    (
        [(header::CONTENT_TYPE, "application/json")],
        DOC_JSON.as_str(),
    )
        .into_response()
}
