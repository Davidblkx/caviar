//! SQLite repositories for browser sessions (`sessions`) and long-lived Bearer
//! API tokens (`api_tokens`).

use caviar_core::StoreError;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use crate::{SqliteStore, map_sqlx_err};

/// Persisted browser session row (`sessions` table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRecord {
    pub id: String,
    pub token_hash: String,
    pub expires_at_ms: i64,
    pub last_used_at_ms: i64,
    pub user_agent: Option<String>,
    pub created_at_ms: i64,
}

/// Persisted long-lived Bearer API token row (`api_tokens` table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiTokenRecord {
    pub id: String,
    pub name: String,
    pub token_prefix: String,
    pub token_hash: String,
    pub expires_at_ms: Option<i64>,
    pub revoked_at_ms: Option<i64>,
    pub last_used_at_ms: Option<i64>,
    pub created_at_ms: i64,
}

impl SqliteStore {
    /// Persists a newly issued browser session.
    pub async fn create_session(&self, session: &SessionRecord) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO sessions (id, token_hash, expires_at, last_used_at, user_agent, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(&session.id)
        .bind(&session.token_hash)
        .bind(session.expires_at_ms)
        .bind(session.last_used_at_ms)
        .bind(&session.user_agent)
        .bind(session.created_at_ms)
        .execute(self.pool())
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Looks up a non-expired browser session by SHA-256 token hash.
    pub async fn find_active_session_by_hash(
        &self,
        token_hash: &str,
        now_ms: i64,
    ) -> Result<Option<SessionRecord>, StoreError> {
        let row = sqlx::query(
            "SELECT id, token_hash, expires_at, last_used_at, user_agent, created_at
             FROM sessions
             WHERE token_hash = ?1 AND expires_at > ?2",
        )
        .bind(token_hash)
        .bind(now_ms)
        .fetch_optional(self.pool())
        .await
        .map_err(map_sqlx_err)?;

        row.map(parse_session_row).transpose()
    }

    /// Extends a session's sliding expiry and updates `last_used_at`.
    pub async fn touch_session(
        &self,
        session_id: &str,
        new_expires_at_ms: i64,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE sessions
             SET expires_at = ?1, last_used_at = ?2
             WHERE id = ?3",
        )
        .bind(new_expires_at_ms)
        .bind(now_ms)
        .bind(session_id)
        .execute(self.pool())
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Deletes a browser session by SHA-256 token hash (logout).
    pub async fn delete_session_by_hash(&self, token_hash: &str) -> Result<bool, StoreError> {
        let res = sqlx::query("DELETE FROM sessions WHERE token_hash = ?1")
            .bind(token_hash)
            .execute(self.pool())
            .await
            .map_err(map_sqlx_err)?;
        Ok(res.rows_affected() > 0)
    }

    /// Deletes expired sessions from SQLite.
    pub async fn prune_expired_sessions(&self, now_ms: i64) -> Result<u64, StoreError> {
        let res = sqlx::query("DELETE FROM sessions WHERE expires_at <= ?1")
            .bind(now_ms)
            .execute(self.pool())
            .await
            .map_err(map_sqlx_err)?;
        Ok(res.rows_affected())
    }

    /// Persists a newly generated API token record (hashed).
    pub async fn create_api_token(&self, token: &ApiTokenRecord) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO api_tokens (
                id, name, token_prefix, token_hash, expires_at, revoked_at, last_used_at, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(&token.id)
        .bind(&token.name)
        .bind(&token.token_prefix)
        .bind(&token.token_hash)
        .bind(token.expires_at_ms)
        .bind(token.revoked_at_ms)
        .bind(token.last_used_at_ms)
        .bind(token.created_at_ms)
        .execute(self.pool())
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Looks up a non-revoked, non-expired API token by SHA-256 hash.
    pub async fn find_active_api_token_by_hash(
        &self,
        token_hash: &str,
        now_ms: i64,
    ) -> Result<Option<ApiTokenRecord>, StoreError> {
        let row = sqlx::query(
            "SELECT id, name, token_prefix, token_hash, expires_at, revoked_at, last_used_at, created_at
             FROM api_tokens
             WHERE token_hash = ?1
               AND revoked_at IS NULL
               AND (expires_at IS NULL OR expires_at > ?2)",
        )
        .bind(token_hash)
        .bind(now_ms)
        .fetch_optional(self.pool())
        .await
        .map_err(map_sqlx_err)?;

        row.map(parse_api_token_row).transpose()
    }

    /// Updates `last_used_at` on an API token.
    pub async fn touch_api_token(&self, token_id: &str, now_ms: i64) -> Result<(), StoreError> {
        sqlx::query("UPDATE api_tokens SET last_used_at = ?1 WHERE id = ?2")
            .bind(now_ms)
            .bind(token_id)
            .execute(self.pool())
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Lists all API tokens ordered newest-first.
    pub async fn list_api_tokens(&self) -> Result<Vec<ApiTokenRecord>, StoreError> {
        let rows = sqlx::query(
            "SELECT id, name, token_prefix, token_hash, expires_at, revoked_at, last_used_at, created_at
             FROM api_tokens
             ORDER BY created_at DESC, id DESC",
        )
        .fetch_all(self.pool())
        .await
        .map_err(map_sqlx_err)?;

        rows.into_iter().map(parse_api_token_row).collect()
    }

    /// Marks an active API token as revoked. Returns `true` if a token was updated.
    pub async fn revoke_api_token(&self, token_id: &str, now_ms: i64) -> Result<bool, StoreError> {
        let res = sqlx::query(
            "UPDATE api_tokens
             SET revoked_at = ?1
             WHERE id = ?2 AND revoked_at IS NULL",
        )
        .bind(now_ms)
        .bind(token_id)
        .execute(self.pool())
        .await
        .map_err(map_sqlx_err)?;
        Ok(res.rows_affected() > 0)
    }
}

fn parse_session_row(row: SqliteRow) -> Result<SessionRecord, StoreError> {
    Ok(SessionRecord {
        id: row.try_get("id").map_err(map_sqlx_err)?,
        token_hash: row.try_get("token_hash").map_err(map_sqlx_err)?,
        expires_at_ms: row.try_get("expires_at").map_err(map_sqlx_err)?,
        last_used_at_ms: row.try_get("last_used_at").map_err(map_sqlx_err)?,
        user_agent: row.try_get("user_agent").map_err(map_sqlx_err)?,
        created_at_ms: row.try_get("created_at").map_err(map_sqlx_err)?,
    })
}

fn parse_api_token_row(row: SqliteRow) -> Result<ApiTokenRecord, StoreError> {
    Ok(ApiTokenRecord {
        id: row.try_get("id").map_err(map_sqlx_err)?,
        name: row.try_get("name").map_err(map_sqlx_err)?,
        token_prefix: row.try_get("token_prefix").map_err(map_sqlx_err)?,
        token_hash: row.try_get("token_hash").map_err(map_sqlx_err)?,
        expires_at_ms: row.try_get("expires_at").map_err(map_sqlx_err)?,
        revoked_at_ms: row.try_get("revoked_at").map_err(map_sqlx_err)?,
        last_used_at_ms: row.try_get("last_used_at").map_err(map_sqlx_err)?,
        created_at_ms: row.try_get("created_at").map_err(map_sqlx_err)?,
    })
}
