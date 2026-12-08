//! Uniform JSON errors and request extractors that produce them.

use axum::Json;
use axum::extract::{FromRequest, Request};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use caviar_protocol::ApiErrorResponse;
use serde::de::DeserializeOwned;
use uuid::Uuid;

/// An error rendered as `{ "error", "code", "details"? }` with an HTTP status.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    pub details: Option<serde_json::Value>,
    pub retry_after_secs: Option<u64>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            details: None,
            retry_after_secs: None,
        }
    }

    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthorized", message)
    }

    pub fn forbidden(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, code, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", message)
    }

    pub fn unprocessable(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, code, message)
    }

    pub fn too_many_requests(retry_after_secs: u64) -> Self {
        Self {
            retry_after_secs: Some(retry_after_secs.max(1)),
            ..Self::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "Too many attempts, try again later",
            )
        }
    }

    /// Logs the cause and returns a generic 500 (internal details never reach the client).
    pub fn internal(err: impl std::fmt::Display) -> Self {
        tracing::error!("internal error: {err}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal server error",
        )
    }
}

impl From<caviar_storage::StorageError> for ApiError {
    fn from(err: caviar_storage::StorageError) -> Self {
        Self::internal(err)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ApiErrorResponse {
            error: self.message,
            code: self.code.to_owned(),
            details: self.details,
        };
        let mut response = (self.status, Json(body)).into_response();
        if let Some(secs) = self.retry_after_secs {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(secs));
        }
        response
    }
}

impl From<caviar_core::domain::DomainError> for ApiError {
    fn from(e: caviar_core::domain::DomainError) -> Self {
        use caviar_core::domain::DomainError;
        match e {
            DomainError::NotFound(what) => ApiError::not_found(format!("{what} not found")),
            DomainError::Invalid(msg) => ApiError::unprocessable("invalid_input", msg),
            DomainError::Conflict(msg) => ApiError::new(StatusCode::CONFLICT, "conflict", msg),
            DomainError::Storage(e) => ApiError::internal(e),
            DomainError::Engine(e) => ApiError::internal(e),
        }
    }
}

/// `Json<T>` whose rejections are JSON [`ApiError`]s instead of plain text.
pub struct ApiJson<T>(pub T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(ApiError::new(
                rejection.status(),
                "invalid_request",
                rejection.body_text(),
            )),
        }
    }
}

/// `Query<T>` whose rejections are JSON [`ApiError`]s.
pub struct ApiQuery<T>(pub T);

impl<S, T> axum::extract::FromRequestParts<S> for ApiQuery<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        match axum::extract::Query::<T>::from_request_parts(parts, state).await {
            Ok(axum::extract::Query(value)) => Ok(Self(value)),
            Err(rejection) => Err(ApiError::new(
                rejection.status(),
                "invalid_query",
                rejection.body_text(),
            )),
        }
    }
}

/// Parses a UUID path segment; anything else is a 404 (no such resource).
pub fn parse_id(raw: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(raw).map_err(|_| ApiError::not_found("Resource not found"))
}

impl From<caviar_core::event_bus::EngineError> for ApiError {
    fn from(e: caviar_core::event_bus::EngineError) -> Self {
        use caviar_core::event_bus::EngineError;
        match e {
            EngineError::JobNotFound(_) => ApiError::not_found("Job not found"),
            EngineError::WorkflowNotFound(_) => ApiError::not_found("Workflow not found"),
            EngineError::InvalidState(msg) => {
                ApiError::new(StatusCode::CONFLICT, "invalid_state", msg)
            }
            EngineError::InvalidWorkflow(issues) => {
                ApiError::unprocessable("validation_failed", "The workflow is not valid")
                    .with_details(serde_json::json!({ "issues": issues }))
            }
            other => ApiError::internal(other),
        }
    }
}
