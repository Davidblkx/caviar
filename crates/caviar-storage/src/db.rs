//! SQLite connection pool and schema migrations.

use std::path::Path;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

pub use sqlx::SqlitePool;

/// File name of the database inside `CAVIAR_DATA_FOLDER`.
pub const DB_FILE_NAME: &str = "caviar.db";

/// Small pool: SQLite allows a single writer, and the VPS has little RAM.
const MAX_CONNECTIONS: u32 = 8;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// A stored value could not be decoded (bad timestamp, UUID or enum string).
    #[error("corrupt stored value in {column}: {message}")]
    Corrupt {
        column: &'static str,
        message: String,
    },
}

impl StorageError {
    pub(crate) fn corrupt(column: &'static str, message: impl ToString) -> Self {
        Self::Corrupt {
            column,
            message: message.to_string(),
        }
    }
}

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Opens (creating if needed) the SQLite database at `db_path` in WAL mode with foreign keys
/// enforced, and applies pending migrations.
pub async fn connect_sqlite(db_path: &Path) -> Result<SqlitePool, StorageError> {
    if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let options = SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5))
        .synchronous(SqliteSynchronous::Normal);
    let pool = SqlitePoolOptions::new()
        .max_connections(MAX_CONNECTIONS)
        .connect_with(options)
        .await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

/// Starts a write transaction.
///
/// `BEGIN IMMEDIATE` takes SQLite's write lock up front, waiting up to the busy timeout.
/// A plain (deferred) transaction that reads and then writes fails at once with
/// `SQLITE_BUSY_SNAPSHOT` (code 517) when another connection wrote in between, which the
/// busy timeout cannot help with.
pub async fn begin_write(
    pool: &SqlitePool,
) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, sqlx::Error> {
    pool.begin_with("BEGIN IMMEDIATE").await
}

/// Fresh, isolated in-memory database with all migrations applied, for tests.
///
/// Uses a single connection that is never recycled: an in-memory database lives only as long
/// as its connection.
pub async fn connect_in_memory() -> Result<SqlitePool, StorageError> {
    let options = SqliteConnectOptions::new()
        .in_memory(true)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .min_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect_with(options)
        .await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two writers that each read, pause, then write: on a real (multi-connection) pool a
    /// deferred transaction fails with SQLITE_BUSY_SNAPSHOT; `begin_write` serializes them.
    #[tokio::test]
    async fn concurrent_read_then_write_transactions_succeed() {
        let dir = tempfile::tempdir().unwrap();
        let pool = connect_sqlite(&dir.path().join("caviar.db")).await.unwrap();
        sqlx::query("CREATE TABLE counter (n INTEGER NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO counter (n) VALUES (0)")
            .execute(&pool)
            .await
            .unwrap();

        let bump = |pool: SqlitePool| async move {
            let mut tx = begin_write(&pool).await?;
            let n: i64 = sqlx::query_scalar("SELECT n FROM counter")
                .fetch_one(&mut *tx)
                .await?;
            tokio::time::sleep(Duration::from_millis(20)).await;
            sqlx::query("UPDATE counter SET n = ?")
                .bind(n + 1)
                .execute(&mut *tx)
                .await?;
            tx.commit().await
        };
        let tasks: Vec<_> = (0..8).map(|_| tokio::spawn(bump(pool.clone()))).collect();
        for task in tasks {
            task.await.unwrap().expect("no SQLITE_BUSY_SNAPSHOT");
        }
        let n: i64 = sqlx::query_scalar("SELECT n FROM counter")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 8, "no lost update");
    }
}
