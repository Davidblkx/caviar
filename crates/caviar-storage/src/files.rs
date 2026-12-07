//! `stored_files` rows: metadata of persistent files under `<data>/files/`.

use chrono::{DateTime, Utc};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::time::{fmt_ts, parse_ts, parse_uuid};
use crate::{SqlitePool, StorageError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    pub id: Uuid,
    /// Path relative to the files root, `/`-separated (e.g. `2026/03/<uuid>_bill.pdf`).
    pub rel_path: String,
    pub original_filename: String,
    pub mime_type: String,
    pub size_bytes: u64,
    /// Lowercase hex SHA-256 of the content.
    pub sha256: String,
    pub created_at: DateTime<Utc>,
}

const COLUMNS: &str = "id, rel_path, original_filename, mime_type, size_bytes, sha256, created_at";

#[derive(Debug, Clone)]
pub struct FilesRepo {
    pool: SqlitePool,
}

impl FilesRepo {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn insert(&self, file: &StoredFile) -> Result<(), StorageError> {
        let size = i64::try_from(file.size_bytes)
            .map_err(|_| StorageError::corrupt("stored_files.size_bytes", "too large"))?;
        sqlx::query(
            "INSERT INTO stored_files (id, rel_path, original_filename, mime_type, size_bytes, sha256, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(file.id.to_string())
        .bind(&file.rel_path)
        .bind(&file.original_filename)
        .bind(&file.mime_type)
        .bind(size)
        .bind(&file.sha256)
        .bind(fmt_ts(file.created_at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<StoredFile>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM stored_files WHERE id = ?"
        )))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| from_row(&r)).transpose()
    }

    /// Deletes the row and returns it, or `None` if it did not exist.
    pub async fn delete(&self, id: Uuid) -> Result<Option<StoredFile>, StorageError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM stored_files WHERE id = ? RETURNING {COLUMNS}"
        )))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| from_row(&r)).transpose()
    }
}

fn from_row(row: &SqliteRow) -> Result<StoredFile, StorageError> {
    let size: i64 = row.try_get("size_bytes")?;
    Ok(StoredFile {
        id: parse_uuid("stored_files.id", row.try_get("id")?)?,
        rel_path: row.try_get("rel_path")?,
        original_filename: row.try_get("original_filename")?,
        mime_type: row.try_get("mime_type")?,
        size_bytes: u64::try_from(size)
            .map_err(|_| StorageError::corrupt("stored_files.size_bytes", size))?,
        sha256: row.try_get("sha256")?,
        created_at: parse_ts("stored_files.created_at", row.try_get("created_at")?)?,
    })
}
