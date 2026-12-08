//! `dedup_keys`: "have I already processed this?" markers (e.g. email message ids).

use chrono::{DateTime, Utc};
use sqlx::Row;

use crate::time::{fmt_ts, parse_opt_ts, parse_ts};
use crate::{SqlitePool, StorageError};

#[derive(Debug, Clone, PartialEq)]
pub struct DedupRecord {
    pub scope: String,
    pub key: String,
    pub metadata_json: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct DedupRepo {
    pool: SqlitePool,
}

impl DedupRepo {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// Records `(scope, key)`. Returns `true` if it was new (or its previous marker had
    /// expired, in which case it is replaced) and `false` if it is already present.
    pub async fn check_and_insert(
        &self,
        scope: &str,
        key: &str,
        metadata_json: Option<&str>,
        expires_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<bool, StorageError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        sqlx::query(
            "DELETE FROM dedup_keys
             WHERE scope = ? AND key = ? AND expires_at IS NOT NULL AND expires_at <= ?",
        )
        .bind(scope)
        .bind(key)
        .bind(fmt_ts(now))
        .execute(&mut *tx)
        .await?;
        let res = sqlx::query(
            "INSERT OR IGNORE INTO dedup_keys (scope, key, metadata_json, created_at, expires_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(scope)
        .bind(key)
        .bind(metadata_json)
        .bind(fmt_ts(now))
        .bind(expires_at.map(fmt_ts))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(res.rows_affected() == 1)
    }

    /// Newest first, optionally limited to one scope.
    pub async fn list(
        &self,
        scope: Option<&str>,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<DedupRecord>, StorageError> {
        let rows = sqlx::query(
            "SELECT scope, key, metadata_json, created_at, expires_at FROM dedup_keys
             WHERE ?1 IS NULL OR scope = ?1
             ORDER BY created_at DESC, scope, key
             LIMIT ?2 OFFSET ?3",
        )
        .bind(scope)
        .bind(i64::from(limit.clamp(1, 500)))
        .bind(i64::from(offset))
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(DedupRecord {
                    scope: row.try_get("scope")?,
                    key: row.try_get("key")?,
                    metadata_json: row.try_get("metadata_json")?,
                    created_at: parse_ts("dedup_keys.created_at", row.try_get("created_at")?)?,
                    expires_at: parse_opt_ts("dedup_keys.expires_at", row.try_get("expires_at")?)?,
                })
            })
            .collect()
    }

    pub async fn delete(&self, scope: &str, key: &str) -> Result<bool, StorageError> {
        let res = sqlx::query("DELETE FROM dedup_keys WHERE scope = ? AND key = ?")
            .bind(scope)
            .bind(key)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{connect_in_memory, time::now};
    use chrono::Duration;

    #[tokio::test]
    async fn check_insert_expire_delete() {
        let repo = DedupRepo::new(connect_in_memory().await.unwrap());
        let t0 = now();
        assert!(
            repo.check_and_insert("email", "m1", Some("{}"), None, t0)
                .await
                .unwrap()
        );
        assert!(
            !repo
                .check_and_insert("email", "m1", None, None, t0)
                .await
                .unwrap()
        );
        assert!(
            repo.check_and_insert("other", "m1", None, None, t0)
                .await
                .unwrap()
        );

        let exp = t0 + Duration::hours(1);
        assert!(
            repo.check_and_insert("email", "m2", None, Some(exp), t0)
                .await
                .unwrap()
        );
        assert!(
            !repo
                .check_and_insert("email", "m2", None, Some(exp), t0)
                .await
                .unwrap()
        );
        // Once expired, the key is accepted again.
        let later = exp + Duration::seconds(1);
        assert!(
            repo.check_and_insert("email", "m2", None, None, later)
                .await
                .unwrap()
        );

        assert_eq!(repo.list(Some("email"), 50, 0).await.unwrap().len(), 2);
        assert_eq!(repo.list(None, 50, 0).await.unwrap().len(), 3);
        assert!(repo.delete("email", "m1").await.unwrap());
        assert!(!repo.delete("email", "m1").await.unwrap());
        assert!(
            repo.check_and_insert("email", "m1", None, None, later)
                .await
                .unwrap()
        );
    }
}
