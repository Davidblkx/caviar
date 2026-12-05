//! Single-user Argon2id in-memory password authentication, sliding browser
//! sessions (`HttpOnly` cookie), and long-lived Bearer API tokens.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::Json;
use axum::extract::FromRequestParts;
use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use caviar_core::StoreError;
use caviar_core::engine::now_epoch_ms;
use caviar_protocol::{ApiErrorResponse, ApiTokenSummary, AuthKind};
use caviar_storage::{ApiTokenRecord, SessionRecord, SqliteStore};
use rand::RngCore;
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

use crate::AppState;

/// Cookie name storing the opaque browser session token.
pub const SESSION_COOKIE_NAME: &str = "caviar_session";

/// Sliding session TTL (30 days in milliseconds).
pub const SESSION_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// Max-Age attribute in seconds matching [`SESSION_TTL_MS`].
const SESSION_MAX_AGE_SECS: i64 = 30 * 24 * 60 * 60;

/// Sliding window for failed login rate limiting.
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);

/// Maximum failed login attempts allowed inside [`RATE_LIMIT_WINDOW`].
const MAX_FAILED_LOGINS_PER_WINDOW: usize = 10;

/// Errors produced when initializing [`AuthService`].
#[derive(Debug, Error)]
pub enum AuthInitError {
    #[error("failed to hash CAVIAR_PASSWORD with Argon2id: {0}")]
    HashPassword(String),
}

/// Errors produced during login verification.
#[derive(Debug, Error)]
pub enum LoginVerifyError {
    #[error("CAVIAR_PASSWORD is not configured on the server")]
    PasswordNotConfigured,

    #[error("too many failed login attempts; try again shortly")]
    RateLimited,

    #[error("password verification failed internally: {0}")]
    Internal(String),
}

/// Manages single-user in-memory Argon2id hash, session cookies, and Bearer API tokens.
pub struct AuthService {
    password_hash: Option<String>,
    cookie_secure: bool,
    failed_attempts: Mutex<VecDeque<Instant>>,
}

impl AuthService {
    /// Initializes [`AuthService`], hashing `CAVIAR_PASSWORD` once in memory with Argon2id.
    pub fn new(password: Option<&str>, cookie_secure: bool) -> Result<Self, AuthInitError> {
        let password_hash = match password.filter(|p| !p.is_empty()) {
            Some(plaintext) => {
                let mut salt_bytes = [0u8; 16];
                rand::rng().fill_bytes(&mut salt_bytes);
                let salt = SaltString::encode_b64(&salt_bytes)
                    .map_err(|err| AuthInitError::HashPassword(err.to_string()))?;
                let hash = Argon2::default()
                    .hash_password(plaintext.as_bytes(), &salt)
                    .map_err(|err| AuthInitError::HashPassword(err.to_string()))?
                    .to_string();
                Some(hash)
            }
            None => {
                tracing::warn!(
                    "CAVIAR_PASSWORD is not set; interactive password login is disabled"
                );
                None
            }
        };

        Ok(Self {
            password_hash,
            cookie_secure,
            failed_attempts: Mutex::new(VecDeque::new()),
        })
    }

    /// Verifies a candidate password against the in-memory Argon2id hash with rate limiting.
    pub async fn verify_password(&self, candidate: &str) -> Result<bool, LoginVerifyError> {
        let Some(stored_hash) = self.password_hash.clone() else {
            return Err(LoginVerifyError::PasswordNotConfigured);
        };

        self.check_rate_limit()?;

        let candidate_owned = candidate.to_string();
        let valid = tokio::task::spawn_blocking(move || -> Result<bool, String> {
            let parsed = PasswordHash::new(&stored_hash).map_err(|e| e.to_string())?;
            Ok(Argon2::default()
                .verify_password(candidate_owned.as_bytes(), &parsed)
                .is_ok())
        })
        .await
        .map_err(|e| LoginVerifyError::Internal(e.to_string()))?
        .map_err(LoginVerifyError::Internal)?;

        if !valid {
            self.record_failed_attempt();
        }

        Ok(valid)
    }

    fn check_rate_limit(&self) -> Result<(), LoginVerifyError> {
        let mut guard = self
            .failed_attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let cutoff = Instant::now() - RATE_LIMIT_WINDOW;
        while guard.front().is_some_and(|&ts| ts < cutoff) {
            guard.pop_front();
        }
        if guard.len() >= MAX_FAILED_LOGINS_PER_WINDOW {
            return Err(LoginVerifyError::RateLimited);
        }
        Ok(())
    }

    fn record_failed_attempt(&self) {
        let mut guard = self
            .failed_attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.push_back(Instant::now());
    }

    /// Issues and persists a new browser session, returning the raw opaque cookie token.
    pub async fn issue_session(
        &self,
        store: &SqliteStore,
        user_agent: Option<String>,
    ) -> Result<String, StoreError> {
        let raw_token = generate_random_secret();
        let now = now_epoch_ms();
        let record = SessionRecord {
            id: Uuid::now_v7().to_string(),
            token_hash: hash_token(&raw_token),
            expires_at_ms: now.saturating_add(SESSION_TTL_MS),
            last_used_at_ms: now,
            user_agent,
            created_at_ms: now,
        };
        store.create_session(&record).await?;
        let _ = store.prune_expired_sessions(now).await;
        Ok(raw_token)
    }

    /// Creates and persists a new long-lived Bearer API token, returning `(record, plaintext)`.
    pub async fn create_api_token(
        &self,
        store: &SqliteStore,
        name: String,
        expires_in_days: Option<u32>,
    ) -> Result<(ApiTokenRecord, String), StoreError> {
        let raw_token = format!("cvr_{}", generate_random_secret());
        let prefix: String = raw_token.chars().take(12).collect();
        let now = now_epoch_ms();
        let expires_at_ms =
            expires_in_days.map(|days| now.saturating_add(i64::from(days) * 24 * 60 * 60 * 1000));

        let record = ApiTokenRecord {
            id: Uuid::now_v7().to_string(),
            name,
            token_prefix: prefix,
            token_hash: hash_token(&raw_token),
            expires_at_ms,
            revoked_at_ms: None,
            last_used_at_ms: None,
            created_at_ms: now,
        };

        store.create_api_token(&record).await?;
        Ok((record, raw_token))
    }

    /// Formats a `Set-Cookie` header value for a newly issued browser session.
    #[must_use]
    pub fn build_session_cookie(&self, raw_token: &str) -> String {
        let secure = if self.cookie_secure { "; Secure" } else { "" };
        format!(
            "{SESSION_COOKIE_NAME}={raw_token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={SESSION_MAX_AGE_SECS}{secure}"
        )
    }

    /// Formats a `Set-Cookie` header value that clears the browser session cookie.
    #[must_use]
    pub fn build_clear_cookie(&self) -> String {
        let secure = if self.cookie_secure { "; Secure" } else { "" };
        format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0{secure}")
    }
}

/// Generates 32 cryptographically random bytes encoded as URL-safe base64 (no padding).
#[must_use]
pub fn generate_random_secret() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Returns the lowercase hex SHA-256 hash of a raw session or API token.
#[must_use]
pub fn hash_token(raw: &str) -> String {
    let digest = Sha256::digest(raw.as_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Extracts the `caviar_session` cookie value from HTTP headers, if present.
#[must_use]
pub fn extract_session_cookie(headers: &HeaderMap) -> Option<String> {
    for header_val in headers.get_all(COOKIE) {
        let Ok(cookie_str) = header_val.to_str() else {
            continue;
        };
        for pair in cookie_str.split(';') {
            let trimmed = pair.trim();
            if let Some(value) = trimmed.strip_prefix(&format!("{SESSION_COOKIE_NAME}="))
                && !value.is_empty()
            {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// Extracts a `Bearer <token>` credential from the `Authorization` header, if present.
#[must_use]
pub fn extract_bearer_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(AUTHORIZATION)?.to_str().ok()?.trim();
    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))?
        .trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

/// Converts a storage [`ApiTokenRecord`] into a public [`ApiTokenSummary`] DTO.
#[must_use]
pub fn to_token_summary(record: ApiTokenRecord) -> ApiTokenSummary {
    ApiTokenSummary {
        id: record.id,
        name: record.name,
        token_prefix: record.token_prefix,
        expires_at_ms: record.expires_at_ms,
        revoked_at_ms: record.revoked_at_ms,
        last_used_at_ms: record.last_used_at_ms,
        created_at_ms: record.created_at_ms,
    }
}

/// Rejection type returned by authentication extractors.
pub struct AuthRejection {
    status: StatusCode,
    message: &'static str,
}

impl IntoResponse for AuthRejection {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ApiErrorResponse {
                error: self.message.to_string(),
            }),
        )
            .into_response()
    }
}

/// Axum extractor accepting either a valid `Authorization: Bearer` token or a valid
/// `caviar_session` cookie.
#[derive(Debug, Clone, Copy)]
pub struct AuthenticatedCaller {
    pub kind: AuthKind,
}

impl FromRequestParts<AppState> for AuthenticatedCaller {
    type Rejection = AuthRejection;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let now = now_epoch_ms();

        if let Some(bearer) = extract_bearer_token(&parts.headers) {
            let token_hash = hash_token(&bearer);
            match state
                .store
                .find_active_api_token_by_hash(&token_hash, now)
                .await
            {
                Ok(Some(record)) => {
                    let _ = state.store.touch_api_token(&record.id, now).await;
                    return Ok(Self {
                        kind: AuthKind::ApiToken,
                    });
                }
                Ok(None) => {
                    return Err(AuthRejection {
                        status: StatusCode::UNAUTHORIZED,
                        message: "invalid or expired API token",
                    });
                }
                Err(err) => {
                    tracing::error!(%err, "failed to validate API token");
                    return Err(AuthRejection {
                        status: StatusCode::INTERNAL_SERVER_ERROR,
                        message: "authentication check failed",
                    });
                }
            }
        }

        if let Some(session_token) = extract_session_cookie(&parts.headers) {
            let token_hash = hash_token(&session_token);
            match state
                .store
                .find_active_session_by_hash(&token_hash, now)
                .await
            {
                Ok(Some(session)) => {
                    let new_expiry = now.saturating_add(SESSION_TTL_MS);
                    let _ = state
                        .store
                        .touch_session(&session.id, new_expiry, now)
                        .await;
                    return Ok(Self {
                        kind: AuthKind::Session,
                    });
                }
                Ok(None) => {
                    return Err(AuthRejection {
                        status: StatusCode::UNAUTHORIZED,
                        message: "session expired or invalid",
                    });
                }
                Err(err) => {
                    tracing::error!(%err, "failed to validate session cookie");
                    return Err(AuthRejection {
                        status: StatusCode::INTERNAL_SERVER_ERROR,
                        message: "authentication check failed",
                    });
                }
            }
        }

        Err(AuthRejection {
            status: StatusCode::UNAUTHORIZED,
            message: "authentication required",
        })
    }
}

/// Axum extractor requiring an interactive browser session cookie (rejects Bearer tokens).
#[derive(Debug, Clone, Copy)]
pub struct SessionOnlyCaller;

impl FromRequestParts<AppState> for SessionOnlyCaller {
    type Rejection = AuthRejection;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let caller = AuthenticatedCaller::from_request_parts(parts, state).await?;
        if caller.kind != AuthKind::Session {
            return Err(AuthRejection {
                status: StatusCode::FORBIDDEN,
                message: "interactive browser session required for this action",
            });
        }
        Ok(Self)
    }
}
