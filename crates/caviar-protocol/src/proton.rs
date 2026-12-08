//! Proton Mail Bridge sidecar proxy DTOs (`/api/v1/integrations/proton/*`).

use std::fmt;

use serde::{Deserialize, Serialize};

/// Bridge connection and authentication status, as reported by the sidecar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ProtonBridgeStatus {
    pub configured: bool,
    pub mode: String,
    /// Whether Caviar could reach the sidecar at all.
    pub reachable: bool,
    pub authenticated: bool,
    pub account: Option<String>,
    pub imap_ready: bool,
    pub error: Option<String>,
}

/// Credentials forwarded once to the sidecar; never stored or logged by Caviar.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ProtonAuthRequest {
    pub email: String,
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_request_debug_hides_secrets() {
        let req = ProtonAuthRequest {
            email: "someone@example.com".into(),
            password: "pw-secret".into(),
            totp: Some("123456".into()),
            mailbox_password: Some("mbx-secret".into()),
        };
        let dbg = format!("{req:?}");
        for secret in ["pw-secret", "123456", "mbx-secret"] {
            assert!(!dbg.contains(secret), "{dbg}");
        }
        assert!(dbg.contains("someone@example.com"));
    }
}
