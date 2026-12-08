//! Authentication extractors plus the `/auth/*` and `/tokens` routes.

use caviar_protocol::ApiErrorResponse;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use axum::Json;
use axum::extract::{ConnectInfo, FromRequestParts, Path, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use caviar_core::auth::{
    LoginRateLimiter, PasswordVerifier, generate_api_token, generate_session_token, hash_token,
};
use caviar_protocol::auth::{
    ApiTokenDto, AuthKind, AuthMeResponse, CreateApiTokenRequest, CreatedApiTokenResponse,
    LoginRequest, TokenScope,
};
use caviar_storage::auth::{ApiTokenRecord, AuthRepo, NewApiToken};
use caviar_storage::time::now as utc_now;
use chrono::Duration;
use uuid::Uuid;

use crate::AppState;
use crate::error::{ApiError, ApiJson, parse_id};

pub const SESSION_COOKIE: &str = "caviar_session";
const SESSION_TTL_DAYS: i64 = 30;
const MAX_TOKEN_LIFETIME_DAYS: u32 = 3650;

fn session_ttl() -> Duration {
    Duration::days(SESSION_TTL_DAYS)
}

/// Authentication state shared by all requests.
pub struct AuthState {
    pub verifier: PasswordVerifier,
    pub limiter: LoginRateLimiter,
    pub repo: AuthRepo,
    pub secure_cookies: bool,
}

/// Who is making the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthPrincipal {
    Session { session_id: Uuid },
    ApiToken { token_id: Uuid, scope: TokenScope },
}

impl AuthPrincipal {
    /// Browser sessions have every scope.
    pub fn scope(&self) -> TokenScope {
        match self {
            Self::Session { .. } => TokenScope::Full,
            Self::ApiToken { scope, .. } => *scope,
        }
    }

    pub fn kind(&self) -> AuthKind {
        match self {
            Self::Session { .. } => AuthKind::Session,
            Self::ApiToken { .. } => AuthKind::ApiToken,
        }
    }
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim())
        .filter(|t| !t.is_empty())
}

fn session_cookie(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
        .map(|(_, value)| value.trim())
        .filter(|v| !v.is_empty())
}

/// Resolves the request's principal. A Bearer token takes precedence over a cookie.
async fn authenticate(parts: &Parts, state: &AppState) -> Result<AuthPrincipal, ApiError> {
    let now = utc_now();
    if let Some(token) = bearer_token(&parts.headers) {
        let record = state
            .auth
            .repo
            .find_valid_api_token_by_hash(&hash_token(token), now)
            .await?
            .ok_or_else(|| ApiError::unauthorized("Invalid, expired or revoked API token"))?;
        return Ok(AuthPrincipal::ApiToken {
            token_id: record.id,
            scope: record.scope,
        });
    }
    if let Some(cookie) = session_cookie(&parts.headers) {
        let session = state
            .auth
            .repo
            .find_valid_session_by_hash(&hash_token(cookie), now, session_ttl())
            .await?
            .ok_or_else(|| ApiError::unauthorized("Session expired, please log in again"))?;
        return Ok(AuthPrincipal::Session {
            session_id: session.id,
        });
    }
    Err(ApiError::unauthorized("Authentication required"))
}

async fn require_scope(
    parts: &Parts,
    state: &AppState,
    required: TokenScope,
) -> Result<AuthPrincipal, ApiError> {
    let principal = authenticate(parts, state).await?;
    if principal.scope().allows(required) {
        Ok(principal)
    } else {
        Err(ApiError::forbidden(
            "insufficient_scope",
            format!("This endpoint requires the `{required}` scope"),
        ))
    }
}

/// Accepts only a browser session cookie (Bearer tokens get `403`).
#[derive(Debug, Clone)]
pub struct RequireSession {
    pub session_id: Uuid,
}

impl FromRequestParts<AppState> for RequireSession {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        match authenticate(parts, state).await? {
            AuthPrincipal::Session { session_id } => Ok(Self { session_id }),
            AuthPrincipal::ApiToken { .. } => Err(ApiError::forbidden(
                "session_required",
                "This endpoint is only available to the web UI session",
            )),
        }
    }
}

macro_rules! scope_extractor {
    ($(#[$doc:meta])* $name:ident, $scope:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy)]
        pub struct $name(pub AuthPrincipal);

        impl FromRequestParts<AppState> for $name {
            type Rejection = ApiError;

            async fn from_request_parts(
                parts: &mut Parts,
                state: &AppState,
            ) -> Result<Self, ApiError> {
                require_scope(parts, state, $scope).await.map(Self)
            }
        }
    };
}

scope_extractor!(
    /// Session or any valid API token.
    RequireRead,
    TokenScope::ReadOnly
);
scope_extractor!(
    /// Session or an API token with `trigger` or `full` scope.
    RequireTrigger,
    TokenScope::Trigger
);
scope_extractor!(
    /// Session or an API token with `full` scope.
    RequireFull,
    TokenScope::Full
);

/// Client address used as the login rate-limit key.
struct ClientIp(String);

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip().to_string())
            .unwrap_or_else(|| "unknown".to_owned());
        Ok(Self(ip))
    }
}

pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(login))
        .routes(routes!(logout))
        .routes(routes!(me))
        .routes(routes!(list_tokens, create_token))
        .routes(routes!(revoke_token))
}

fn session_cookie_header(value: &str, max_age: i64, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    let cookie = format!(
        "{SESSION_COOKIE}={value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}{secure}"
    );
    HeaderValue::from_str(&cookie).expect("session cookie is ASCII")
}

#[utoipa::path(post, path = "/auth/login", request_body = LoginRequest, responses((status = 200, description = "Logged in; sets the session cookie", body = AuthMeResponse), (status = 401, body = ApiErrorResponse), (status = 429, body = ApiErrorResponse)), tag = "auth")]
async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    ApiJson(body): ApiJson<LoginRequest>,
) -> Result<Response, ApiError> {
    let auth = Arc::clone(&state.auth);
    if let Err(retry_after) = auth.limiter.check(&ip, Instant::now()) {
        tracing::warn!(%ip, "login rate limit hit");
        return Err(ApiError::too_many_requests(retry_after.as_secs()));
    }

    let verifier_state = Arc::clone(&auth);
    let ok = tokio::task::spawn_blocking(move || verifier_state.verifier.verify(&body.password))
        .await
        .map_err(ApiError::internal)?;
    if !ok {
        auth.limiter.record_failure(&ip, Instant::now());
        tracing::warn!(%ip, "failed login attempt");
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "Wrong password",
        ));
    }
    auth.limiter.reset(&ip);

    let now = utc_now();
    auth.repo.purge_expired_sessions(now).await?;
    let (raw, hash) = generate_session_token();
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|ua| ua.chars().take(256).collect::<String>());
    auth.repo
        .create_session(&hash, user_agent.as_deref(), now, session_ttl())
        .await?;
    tracing::info!(%ip, "login succeeded");

    let mut response = Json(AuthMeResponse {
        authenticated: true,
        kind: AuthKind::Session,
        scope: TokenScope::Full,
    })
    .into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie_header(&raw, session_ttl().num_seconds(), auth.secure_cookies),
    );
    Ok(response)
}

#[utoipa::path(post, path = "/auth/logout", responses((status = 204, description = "Session ended")), tag = "auth")]
async fn logout(
    State(state): State<AppState>,
    _session: RequireSession,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(cookie) = session_cookie(&headers) {
        state
            .auth
            .repo
            .delete_session_by_hash(&hash_token(cookie))
            .await?;
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie_header("", 0, state.auth.secure_cookies),
    );
    Ok(response)
}

#[utoipa::path(get, path = "/auth/me", responses((status = 200, body = AuthMeResponse), (status = 401, body = ApiErrorResponse)), tag = "auth")]
async fn me(RequireRead(principal): RequireRead) -> Json<AuthMeResponse> {
    Json(AuthMeResponse {
        authenticated: true,
        kind: principal.kind(),
        scope: principal.scope(),
    })
}

fn token_dto(record: ApiTokenRecord) -> ApiTokenDto {
    ApiTokenDto {
        id: record.id,
        name: record.name,
        scope: record.scope,
        token_prefix: record.token_prefix,
        expires_at: record.expires_at,
        revoked_at: record.revoked_at,
        last_used_at: record.last_used_at,
        created_at: record.created_at,
    }
}

#[utoipa::path(get, path = "/tokens", responses((status = 200, body = Vec<ApiTokenDto>)), tag = "auth")]
async fn list_tokens(
    State(state): State<AppState>,
    _session: RequireSession,
) -> Result<Json<Vec<ApiTokenDto>>, ApiError> {
    let tokens = state.auth.repo.list_api_tokens().await?;
    Ok(Json(tokens.into_iter().map(token_dto).collect()))
}

#[utoipa::path(post, path = "/tokens", request_body = CreateApiTokenRequest, responses((status = 201, description = "The secret is shown only here", body = CreatedApiTokenResponse)), tag = "auth")]
async fn create_token(
    State(state): State<AppState>,
    _session: RequireSession,
    ApiJson(body): ApiJson<CreateApiTokenRequest>,
) -> Result<(StatusCode, Json<CreatedApiTokenResponse>), ApiError> {
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(ApiError::unprocessable(
            "invalid_name",
            "Token name must be 1 to 100 characters",
        ));
    }
    if let Some(days) = body.expires_in_days
        && !(1..=MAX_TOKEN_LIFETIME_DAYS).contains(&days)
    {
        return Err(ApiError::unprocessable(
            "invalid_expiry",
            format!("expires_in_days must be between 1 and {MAX_TOKEN_LIFETIME_DAYS}"),
        ));
    }

    let now = utc_now();
    let (raw, prefix, hash) = generate_api_token();
    let record = state
        .auth
        .repo
        .create_api_token(
            &NewApiToken {
                name,
                scope: body.scope,
                token_prefix: &prefix,
                token_hash: &hash,
                expires_at: body
                    .expires_in_days
                    .map(|days| now + Duration::days(i64::from(days))),
            },
            now,
        )
        .await?;
    tracing::info!(token_id = %record.id, scope = %record.scope, "API token created");
    Ok((
        StatusCode::CREATED,
        Json(CreatedApiTokenResponse {
            token_info: token_dto(record),
            token: raw,
        }),
    ))
}

#[utoipa::path(delete, path = "/tokens/{id}", params(("id" = Uuid, Path)), responses((status = 204), (status = 404, body = ApiErrorResponse)), tag = "auth")]
async fn revoke_token(
    State(state): State<AppState>,
    _session: RequireSession,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&id)?;
    if state.auth.repo.revoke_api_token(id, utc_now()).await? {
        tracing::info!(token_id = %id, "API token revoked");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("API token not found"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bearer_and_cookie() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("bearer  cvr_x "),
        );
        headers.append(
            header::COOKIE,
            HeaderValue::from_static("a=1; caviar_session=abc; b=2"),
        );
        assert_eq!(bearer_token(&headers), Some("cvr_x"));
        assert_eq!(session_cookie(&headers), Some("abc"));

        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Basic Zm9v"),
        );
        headers.insert(header::COOKIE, HeaderValue::from_static("caviar_session="));
        assert_eq!(bearer_token(&headers), None);
        assert_eq!(session_cookie(&headers), None);
    }

    #[test]
    fn cookie_attributes() {
        let v = session_cookie_header("tok", 60, true);
        assert_eq!(
            v.to_str().unwrap(),
            "caviar_session=tok; HttpOnly; SameSite=Lax; Path=/; Max-Age=60; Secure"
        );
        let v = session_cookie_header("", 0, false);
        assert!(!v.to_str().unwrap().contains("Secure"));
    }
}
