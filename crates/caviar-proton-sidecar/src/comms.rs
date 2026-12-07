use std::fmt;

use serde::{Deserialize, Serialize};

/// Response returned by `GET /api/v1/healthz`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
}

/// Standard JSON error payload returned by `/api/v1/*` endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiErrorResponse {
    pub error: String,
}

/// Connection & authentication status for Proton Mail Bridge integration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonBridgeStatus {
    pub configured: bool,
    pub mode: String,
    pub reachable: bool,
    pub authenticated: bool,
    pub account: Option<String>,
    pub imap_ready: bool,
    pub error: Option<String>,
}

/// Ephemeral credentials submitted to authenticate Proton Mail Bridge in memory.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonAuthRequest {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub totp: Option<String>,
    #[serde(default)]
    pub mailbox_password: Option<String>,
}

impl fmt::Debug for ProtonAuthRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProtonAuthRequest")
            .field("email", &self.email)
            .field("password", &"<redacted>")
            .field("totp", &self.totp.as_ref().map(|_| "<redacted>"))
            .field(
                "mailbox_password",
                &self.mailbox_password.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Search parameters sent from Caviar to the Proton Mail Bridge HTTP sidecar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonSearchRequest {
    pub folder: String,
    pub lookback_hours: u64,
    #[serde(default)]
    pub sender_filter: String,
    #[serde(default)]
    pub subject_contains: String,
    #[serde(default)]
    pub require_pdf: bool,
}

/// Lightweight attachment descriptor returned by `POST /messages/search`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonAttachmentMeta {
    pub index: usize,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: usize,
}

/// Parsed email metadata & text body returned by `POST /messages/search` (no binary blobs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonMessageSummary {
    pub uid: u32,
    pub message_id: String,
    pub from: String,
    pub subject: String,
    pub date: Option<String>,
    pub body_text: String,
    pub attachments: Vec<ProtonAttachmentMeta>,
}

/// Response returned by `POST /messages/search` on the Proton Mail Bridge sidecar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtonSearchResponse {
    pub uid_validity: Option<u32>,
    pub messages: Vec<ProtonMessageSummary>,
}
