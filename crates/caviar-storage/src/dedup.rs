//! `dedup_keys`: "have I already processed this?" markers (e.g. email message ids).

use chrono::{DateTime, Utc};
use sqlx::Row;

use crate::time::{fmt_ts, parse_opt_ts, parse_ts};
use crate::{SqlitePool, StorageError};

/// Scope prefix of `proton_mail_reader`'s built-in deduplication; the workflow id follows.
pub const PROTON_READER_DEDUP_PREFIX: &str = "proton_reader:";

/// The active (non-expired) keys of one scope.
#[derive(Debug, Clone, PartialEq)]
pub struct DedupScopeSummary {
    pub scope: String,
    pub count: i64,
    pub last_created_at: DateTime<Utc>,
}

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

    /// Records several `(key, metadata_json)` at once, all or none: after an error every key
    /// is still unseen. `out[i]` is `true` if `entries[i]` was new. Expired markers count as
    /// present, so call [`Self::prune_expired_in_scope`] first.
    pub async fn insert_new(
        &self,
        scope: &str,
        entries: &[(String, String)],
        expires_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<Vec<bool>, StorageError> {
        let mut tx = crate::begin_write(&self.pool).await?;
        let mut out = Vec::with_capacity(entries.len());
        for (key, metadata_json) in entries {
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
            out.push(res.rows_affected() == 1);
        }
        tx.commit().await?;
        Ok(out)
    }

    /// Drops the expired keys of one scope and returns how many there were.
    pub async fn prune_expired_in_scope(
        &self,
        scope: &str,
        now: DateTime<Utc>,
    ) -> Result<u64, StorageError> {
        let res = sqlx::query(
            "DELETE FROM dedup_keys
             WHERE scope = ? AND expires_at IS NOT NULL AND expires_at <= ?",
        )
        .bind(scope)
        .bind(fmt_ts(now))
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected())
    }

    /// Forgets every key of one scope and returns how many there were.
    pub async fn delete_scope(&self, scope: &str) -> Result<u64, StorageError> {
        let res = sqlx::query("DELETE FROM dedup_keys WHERE scope = ?")
            .bind(scope)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    /// Scopes with active keys, latest first, optionally only those starting with `prefix`.
    pub async fn list_scopes(
        &self,
        prefix: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Vec<DedupScopeSummary>, StorageError> {
        let pattern = prefix.map(|p| {
            let escaped = p
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            format!("{escaped}%")
        });
        let rows = sqlx::query(
            "SELECT scope, COUNT(*) AS cnt, MAX(created_at) AS last_created_at FROM dedup_keys
             WHERE (expires_at IS NULL OR expires_at > ?1)
               AND (?2 IS NULL OR scope LIKE ?2 ESCAPE '\\')
             GROUP BY scope
             ORDER BY last_created_at DESC, scope",
        )
        .bind(fmt_ts(now))
        .bind(pattern)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(DedupScopeSummary {
                    scope: row.try_get("scope")?,
                    count: row.try_get("cnt")?,
                    last_created_at: parse_ts(
                        "dedup_keys.created_at",
                        row.try_get("last_created_at")?,
                    )?,
                })
            })
            .collect()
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

    #[tokio::test]
    async fn scopes_are_listed_pruned_and_cleared() {
        let repo = DedupRepo::new(connect_in_memory().await.unwrap());
        let t0 = now();
        let later = t0 + Duration::hours(2);
        let soon = Some(t0 + Duration::hours(1));
        let entry = |k: &str| (k.to_owned(), "{}".to_owned());
        let new = repo
            .insert_new(
                "proton_reader:a",
                &[entry("m1"), entry("m2"), entry("m1")],
                None,
                t0,
            )
            .await
            .unwrap();
        assert_eq!(new, [true, true, false]);
        for (scope, key, expires_at, at) in [
            ("proton_reader:a", "old", soon, t0),
            ("proton_reader:b", "m1", None, later),
            ("proton_reader:gone", "m1", soon, t0),
            ("protonXreader:c", "m1", None, t0),
            ("email", "m1", None, t0),
        ] {
            repo.check_and_insert(scope, key, None, expires_at, at)
                .await
                .unwrap();
        }

        let summary = |scope: &str, count, last_created_at| DedupScopeSummary {
            scope: scope.into(),
            count,
            last_created_at,
        };
        // `_` is literal, expired keys do not count, and the latest scope comes first.
        assert_eq!(
            repo.list_scopes(Some(PROTON_READER_DEDUP_PREFIX), later)
                .await
                .unwrap(),
            [
                summary("proton_reader:b", 1, later),
                summary("proton_reader:a", 2, t0),
            ]
        );
        assert_eq!(repo.list_scopes(None, later).await.unwrap().len(), 4);
        assert!(repo.list_scopes(Some("%"), later).await.unwrap().is_empty());

        assert_eq!(
            repo.prune_expired_in_scope("proton_reader:a", later)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            repo.list(Some("proton_reader:gone"), 50, 0)
                .await
                .unwrap()
                .len(),
            1,
            "other scopes are left alone"
        );
        assert_eq!(repo.delete_scope("proton_reader:a").await.unwrap(), 2);
        assert_eq!(repo.delete_scope("proton_reader:a").await.unwrap(), 0);
        assert_eq!(repo.list(Some("email"), 50, 0).await.unwrap().len(), 1);
    }
}
