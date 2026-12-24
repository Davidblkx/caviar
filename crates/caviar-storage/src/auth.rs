//! Browser sessions and scoped API tokens. Only SHA-256 hashes of secrets are stored.

use caviar_protocol::auth::TokenScope;
use chrono::{DateTime, Duration, Utc};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::time::{fmt_ts, parse_opt_ts, parse_ts, parse_uuid};
use crate::{SqlitePool, StorageError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRecord {
    pub id: Uuid,
    pub expires_at: DateTime<Utc>,
    pub last_used_at: DateTime<Utc>,
    pub user_agent: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// API token metadata (never includes the hash).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiTokenRecord {
    pub id: Uuid,
    pub name: String,
    pub scope: TokenScope,
    pub token_prefix: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct NewApiToken<'a> {
    pub name: &'a str,
    pub scope: TokenScope,
    pub token_prefix: &'a str,
    pub token_hash: &'a str,
    pub expires_at: Option<DateTime<Utc>>,
}

const SESSION_COLUMNS: &str = "id, expires_at, last_used_at, user_agent, created_at";
const TOKEN_COLUMNS: &str =
    "id, name, scope, token_prefix, expires_at, revoked_at, last_used_at, created_at";

#[derive(Debug, Clone)]
pub struct AuthRepo {
    pool: SqlitePool,
}

impl AuthRepo {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn create_session(
        &self,
        token_hash: &str,
        user_agent: Option<&str>,
        now: DateTime<Utc>,
        ttl: Duration,
    ) -> Result<SessionRecord, StorageError> {
        let record = SessionRecord {
            id: Uuid::now_v7(),
            expires_at: now + ttl,
            last_used_at: now,
            user_agent: user_agent.map(str::to_owned),
            created_at: now,
        };
        sqlx::query(
            "INSERT INTO sessions (id, token_hash, expires_at, last_used_at, user_agent, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(record.id.to_string())
        .bind(token_hash)
        .bind(fmt_ts(record.expires_at))
        .bind(fmt_ts(now))
        .bind(&record.user_agent)
        .bind(fmt_ts(now))
        .execute(&self.pool)
        .await?;
        Ok(record)
    }

    /// Returns the unexpired session with this token hash, sliding its expiry to `now + ttl`.
    pub async fn find_valid_session_by_hash(
        &self,
        token_hash: &str,
        now: DateTime<Utc>,
        ttl: Duration,
    ) -> Result<Option<SessionRecord>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE sessions SET last_used_at = ?, expires_at = ?
             WHERE token_hash = ? AND expires_at > ?
             RETURNING {SESSION_COLUMNS}"
        )))
        .bind(fmt_ts(now))
        .bind(fmt_ts(now + ttl))
        .bind(token_hash)
        .bind(fmt_ts(now))
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| session_from_row(&r)).transpose()
    }

    pub async fn delete_session_by_hash(&self, token_hash: &str) -> Result<bool, StorageError> {
        let res = sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
            .bind(token_hash)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn purge_expired_sessions(&self, now: DateTime<Utc>) -> Result<u64, StorageError> {
        let res = sqlx::query("DELETE FROM sessions WHERE expires_at <= ?")
            .bind(fmt_ts(now))
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    pub async fn create_api_token(
        &self,
        token: &NewApiToken<'_>,
        now: DateTime<Utc>,
    ) -> Result<ApiTokenRecord, StorageError> {
        let record = ApiTokenRecord {
            id: Uuid::now_v7(),
            name: token.name.to_owned(),
            scope: token.scope,
            token_prefix: token.token_prefix.to_owned(),
            expires_at: token.expires_at,
            revoked_at: None,
            last_used_at: None,
            created_at: now,
        };
        sqlx::query(
            "INSERT INTO api_tokens (id, name, scope, token_prefix, token_hash, expires_at, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(record.id.to_string())
        .bind(&record.name)
        .bind(record.scope.as_str())
        .bind(&record.token_prefix)
        .bind(token.token_hash)
        .bind(record.expires_at.map(fmt_ts))
        .bind(fmt_ts(now))
        .execute(&self.pool)
        .await?;
        Ok(record)
    }

    /// All tokens, newest first, including revoked and expired ones.
    pub async fn list_api_tokens(&self) -> Result<Vec<ApiTokenRecord>, StorageError> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {TOKEN_COLUMNS} FROM api_tokens ORDER BY created_at DESC, id DESC"
        )))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(token_from_row).collect()
    }

    /// Returns the token if it is neither revoked nor expired, recording `now` as last use.
    pub async fn find_valid_api_token_by_hash(
        &self,
        token_hash: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<ApiTokenRecord>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE api_tokens SET last_used_at = ?
             WHERE token_hash = ? AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > ?)
             RETURNING {TOKEN_COLUMNS}"
        )))
        .bind(fmt_ts(now))
        .bind(token_hash)
        .bind(fmt_ts(now))
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| token_from_row(&r)).transpose()
    }

    /// Revokes a token. Returns `false` if no token has this id; revoking twice keeps the
    /// original revocation time. Devices registered with it stop receiving pushes.
    pub async fn revoke_api_token(
        &self,
        id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<bool, StorageError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        let res =
            sqlx::query("UPDATE api_tokens SET revoked_at = COALESCE(revoked_at, ?) WHERE id = ?")
                .bind(fmt_ts(now))
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
        sqlx::query("DELETE FROM push_devices WHERE api_token_id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(res.rows_affected() > 0)
    }
}

fn session_from_row(row: &SqliteRow) -> Result<SessionRecord, StorageError> {
    Ok(SessionRecord {
        id: parse_uuid("sessions.id", row.try_get("id")?)?,
        expires_at: parse_ts("sessions.expires_at", row.try_get("expires_at")?)?,
        last_used_at: parse_ts("sessions.last_used_at", row.try_get("last_used_at")?)?,
        user_agent: row.try_get("user_agent")?,
        created_at: parse_ts("sessions.created_at", row.try_get("created_at")?)?,
    })
}

fn token_from_row(row: &SqliteRow) -> Result<ApiTokenRecord, StorageError> {
    let scope: &str = row.try_get("scope")?;
    Ok(ApiTokenRecord {
        id: parse_uuid("api_tokens.id", row.try_get("id")?)?,
        name: row.try_get("name")?,
        scope: scope
            .parse()
            .map_err(|e| StorageError::corrupt("api_tokens.scope", e))?,
        token_prefix: row.try_get("token_prefix")?,
        expires_at: parse_opt_ts("api_tokens.expires_at", row.try_get("expires_at")?)?,
        revoked_at: parse_opt_ts("api_tokens.revoked_at", row.try_get("revoked_at")?)?,
        last_used_at: parse_opt_ts("api_tokens.last_used_at", row.try_get("last_used_at")?)?,
        created_at: parse_ts("api_tokens.created_at", row.try_get("created_at")?)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect_in_memory;

    fn t0() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-03-01T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[tokio::test]
    async fn sessions_slide_and_expire() {
        let repo = AuthRepo::new(connect_in_memory().await.unwrap());
        let ttl = Duration::days(30);
        let created = repo
            .create_session("hash-a", Some("test-agent"), t0(), ttl)
            .await
            .unwrap();
        assert_eq!(created.expires_at, t0() + ttl);

        let later = t0() + Duration::days(10);
        let found = repo
            .find_valid_session_by_hash("hash-a", later, ttl)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.id, created.id);
        assert_eq!(found.last_used_at, later);
        assert_eq!(found.expires_at, later + ttl);
        assert_eq!(found.user_agent.as_deref(), Some("test-agent"));

        // Unknown hash, and a lookup after the (slid) expiry, both miss.
        assert!(
            repo.find_valid_session_by_hash("nope", later, ttl)
                .await
                .unwrap()
                .is_none()
        );
        let too_late = later + ttl + Duration::seconds(1);
        assert!(
            repo.find_valid_session_by_hash("hash-a", too_late, ttl)
                .await
                .unwrap()
                .is_none()
        );

        assert_eq!(repo.purge_expired_sessions(too_late).await.unwrap(), 1);
        assert!(!repo.delete_session_by_hash("hash-a").await.unwrap());
    }

    #[tokio::test]
    async fn delete_session() {
        let repo = AuthRepo::new(connect_in_memory().await.unwrap());
        let ttl = Duration::days(30);
        repo.create_session("h", None, t0(), ttl).await.unwrap();
        assert!(repo.delete_session_by_hash("h").await.unwrap());
        assert!(
            repo.find_valid_session_by_hash("h", t0(), ttl)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn api_tokens_validate_revoke_and_expire() {
        let repo = AuthRepo::new(connect_in_memory().await.unwrap());
        let ro = repo
            .create_api_token(
                &NewApiToken {
                    name: "phone",
                    scope: TokenScope::ReadOnly,
                    token_prefix: "cvr_abc",
                    token_hash: "h-ro",
                    expires_at: None,
                },
                t0(),
            )
            .await
            .unwrap();
        let expiring = repo
            .create_api_token(
                &NewApiToken {
                    name: "webhook",
                    scope: TokenScope::Trigger,
                    token_prefix: "cvr_def",
                    token_hash: "h-tr",
                    expires_at: Some(t0() + Duration::days(1)),
                },
                t0() + Duration::seconds(1),
            )
            .await
            .unwrap();

        let used_at = t0() + Duration::hours(1);
        let found = repo
            .find_valid_api_token_by_hash("h-ro", used_at)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.id, ro.id);
        assert_eq!(found.scope, TokenScope::ReadOnly);
        assert_eq!(found.last_used_at, Some(used_at));

        // Expired token.
        assert!(
            repo.find_valid_api_token_by_hash("h-tr", t0() + Duration::days(2))
                .await
                .unwrap()
                .is_none()
        );

        // Revoked token; revoking again keeps the first timestamp.
        assert!(repo.revoke_api_token(ro.id, used_at).await.unwrap());
        assert!(
            repo.revoke_api_token(ro.id, used_at + Duration::hours(1))
                .await
                .unwrap()
        );
        assert!(
            !repo
                .revoke_api_token(Uuid::now_v7(), used_at)
                .await
                .unwrap()
        );
        assert!(
            repo.find_valid_api_token_by_hash("h-ro", used_at)
                .await
                .unwrap()
                .is_none()
        );

        let listed = repo.list_api_tokens().await.unwrap();
        assert_eq!(
            listed.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![expiring.id, ro.id]
        );
        assert_eq!(listed[1].revoked_at, Some(used_at));
    }
}
