//! Authentication, sessions and API token DTOs.

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Permission level of a Bearer API token. Scopes are cumulative:
/// `full` ⊃ `trigger` ⊃ `read_only`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TokenScope {
    /// `GET` access to data, catalogs and the live stream.
    ReadOnly,
    /// Read access plus running workflows and emitting events.
    Trigger,
    /// Every operational read/write endpoint (browser-session-only endpoints excluded).
    Full,
}

impl TokenScope {
    pub const ALL: [TokenScope; 3] = [Self::ReadOnly, Self::Trigger, Self::Full];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Trigger => "trigger",
            Self::Full => "full",
        }
    }

    /// Whether a token with this scope may call an endpoint requiring `required`.
    pub fn allows(self, required: TokenScope) -> bool {
        self >= required
    }
}

impl fmt::Display for TokenScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TokenScope {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|scope| scope.as_str() == s)
            .ok_or_else(|| format!("unknown token scope `{s}`"))
    }
}

/// `POST /api/v1/auth/login` body.
#[derive(Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct LoginRequest {
    pub password: String,
}

impl fmt::Debug for LoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginRequest")
            .field("password", &"<redacted>")
            .finish()
    }
}

/// How the current request is authenticated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    Session,
    ApiToken,
}

/// `GET /api/v1/auth/me` and `POST /api/v1/auth/login` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AuthMeResponse {
    pub authenticated: bool,
    pub kind: AuthKind,
    /// Effective scope. Browser sessions report `full` (they can also reach the
    /// session-only endpoints).
    pub scope: TokenScope,
}

/// API token metadata. The secret itself is never returned after creation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ApiTokenDto {
    pub id: Uuid,
    pub name: String,
    pub scope: TokenScope,
    /// Short visible prefix of the secret (e.g. `cvr_9fK2ab`) to identify it.
    pub token_prefix: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// `POST /api/v1/tokens` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateApiTokenRequest {
    pub name: String,
    pub scope: TokenScope,
    /// Lifetime in days; omitted means the token never expires.
    #[serde(default)]
    pub expires_in_days: Option<u32>,
}

/// `POST /api/v1/tokens` response: metadata plus the secret, shown exactly once.
#[derive(Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreatedApiTokenResponse {
    #[serde(flatten)]
    pub token_info: ApiTokenDto,
    pub token: String,
}

impl fmt::Debug for CreatedApiTokenResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreatedApiTokenResponse")
            .field("token_info", &self.token_info)
            .field("token", &"<redacted>")
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_are_cumulative() {
        use TokenScope::*;
        assert!(Full.allows(ReadOnly) && Full.allows(Trigger) && Full.allows(Full));
        assert!(Trigger.allows(ReadOnly) && Trigger.allows(Trigger) && !Trigger.allows(Full));
        assert!(ReadOnly.allows(ReadOnly) && !ReadOnly.allows(Trigger));
    }

    #[test]
    fn scope_string_roundtrip() {
        for scope in TokenScope::ALL {
            assert_eq!(scope.as_str().parse::<TokenScope>().unwrap(), scope);
            assert_eq!(
                serde_json::to_value(scope).unwrap(),
                serde_json::json!(scope.as_str())
            );
        }
        assert!("admin".parse::<TokenScope>().is_err());
    }

    #[test]
    fn secrets_are_redacted_in_debug() {
        let login = LoginRequest {
            password: "hunter2".into(),
        };
        assert!(!format!("{login:?}").contains("hunter2"));
    }
}
