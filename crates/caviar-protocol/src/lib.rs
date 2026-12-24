//! Caviar protocol: JSON DTOs shared by the server, the web UI and future clients.

use serde::{Deserialize, Serialize};

pub mod auth;
pub mod config;
pub mod debug;
pub mod files;
pub mod finance;
pub mod github;
pub mod jobs;
pub mod notifications;
pub mod packages;
pub mod proton;
pub mod sse;
pub mod tickets;
pub mod types;
pub mod workflows;

/// Response body of `GET /healthz`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
}

/// Uniform error body returned by every `/api/v1/*` endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ApiErrorResponse {
    pub error: String,
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn health_response_roundtrip() {
        let health = HealthResponse {
            status: "ok".into(),
            version: "1.0.0".into(),
        };
        let value = serde_json::to_value(&health).unwrap();
        assert_eq!(value, json!({ "status": "ok", "version": "1.0.0" }));
        let back: HealthResponse = serde_json::from_value(value).unwrap();
        assert_eq!(back, health);
    }

    #[test]
    fn api_error_roundtrip_with_details() {
        let err = ApiErrorResponse {
            error: "Invalid workflow".into(),
            code: "validation_failed".into(),
            details: Some(json!({ "field": "nodes[0].id" })),
        };
        let value = serde_json::to_value(&err).unwrap();
        assert_eq!(
            value,
            json!({
                "error": "Invalid workflow",
                "code": "validation_failed",
                "details": { "field": "nodes[0].id" }
            })
        );
        let back: ApiErrorResponse = serde_json::from_value(value).unwrap();
        assert_eq!(back, err);
    }

    #[test]
    fn api_error_without_details_omits_field() {
        let err = ApiErrorResponse {
            error: "Not found".into(),
            code: "not_found".into(),
            details: None,
        };
        let text = serde_json::to_string(&err).unwrap();
        assert_eq!(text, r#"{"error":"Not found","code":"not_found"}"#);
        let back: ApiErrorResponse = serde_json::from_str(&text).unwrap();
        assert_eq!(back, err);
    }
}
