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

    /// 0007 rebuilds `jobs` and `job_history`: existing rows keep every column, and the
    /// widened CHECK constraints accept the new status and trigger kind.
    #[tokio::test]
    async fn job_tables_rebuild_keeps_rows() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(SqliteConnectOptions::new().in_memory(true))
            .await
            .unwrap();
        MIGRATOR.run_to(6, &pool).await.unwrap();
        let t = "2026-01-01T00:00:00Z";
        for sql in [
            "INSERT INTO jobs (id, workflow_id, workflow_name, workflow_snapshot_json, trigger_kind,
                               correlation_id, ancestor_workflows_json, status, current_node_id,
                               results_json, debug_state_json, created_at, updated_at)
             VALUES ('j1', 'w1', 'Wf', '{}', 'event', 'c1', '[\"w0\"]', 'waiting_user', 'n1',
                     '{\"a\":1}', '{}', ?1, ?1)",
            "INSERT INTO job_history (id, workflow_id, workflow_name, trigger_kind, correlation_id,
                                      status, input_json, output_json, started_at, finished_at,
                                      workflow_snapshot_json, results_json)
             VALUES ('h1', 'w1', 'Wf', 'cron', 'c2', 'completed', '{}', '42', ?1, ?1, '{\"n\":1}',
                     '{\"b\":2}')",
        ] {
            sqlx::query(sql).bind(t).execute(&pool).await.unwrap();
        }

        MIGRATOR.run(&pool).await.unwrap();

        let job: (
            String,
            String,
            String,
            String,
            Option<String>,
            Option<String>,
        ) = sqlx::query_as(
            "SELECT status, ancestor_workflows_json, results_json, debug_state_json,
                        parent_job_id, child_batch_id FROM jobs WHERE id = 'j1'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            job,
            (
                "waiting_user".into(),
                "[\"w0\"]".into(),
                "{\"a\":1}".into(),
                "{}".into(),
                None,
                None
            )
        );
        let history: (String, String, String, Option<String>) = sqlx::query_as(
            "SELECT output_json, workflow_snapshot_json, results_json, parent_job_id
             FROM job_history WHERE id = 'h1'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            history,
            ("42".into(), "{\"n\":1}".into(), "{\"b\":2}".into(), None)
        );
        sqlx::query(
            "INSERT INTO jobs (id, workflow_id, workflow_name, workflow_snapshot_json, trigger_kind,
                               correlation_id, status, current_node_id, parent_job_id,
                               parent_batch_id, item_index, created_at, updated_at)
             VALUES ('j2', 'w2', 'Child', '{}', 'sub_job', 'c1', 'waiting_children', 'n', 'j1',
                     'b1', 0, ?1, ?1)",
        )
        .bind(t)
        .execute(&pool)
        .await
        .unwrap();
    }

    /// 0005 rebuilds `invoices`; rows that reference it (files, ledger links, packages)
    /// must survive, since dropping the old table with foreign keys on would cascade.
    #[tokio::test]
    async fn invoice_rebuild_keeps_referencing_rows() {
        let dir = tempfile::tempdir().unwrap();
        let options = SqliteConnectOptions::new()
            .filename(dir.path().join("caviar.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        MIGRATOR.run_to(4, &pool).await.unwrap();
        let t = "2026-01-01T00:00:00Z";
        for sql in [
            "INSERT INTO stored_files VALUES ('f1', 'a.pdf', 'a.pdf', 'application/pdf', 1, 'x', ?1)",
            "INSERT INTO accounts (id, name, created_at, updated_at) VALUES ('a1', 'Main', ?1, ?1)",
            "INSERT INTO invoices (id, provider, amount_cents, invoice_date, due_date, status,
                                   created_at, updated_at)
             VALUES ('i1', 'EDP', 100, '2026-01-01', '2026-01-31', 'paid', ?1, ?1),
                    ('i2', 'Gas', 200, '2026-01-01', '2026-01-31', 'unpaid', ?1, ?1)",
            "INSERT INTO invoice_files VALUES ('i1', 'f1')",
            "INSERT INTO ledger_rows (id, kind, amount_cents, date, account_id, created_at,
                                      updated_at)
             VALUES ('r1', 'expense', 100, '2026-01-02', 'a1', ?1, ?1)",
            "INSERT INTO invoice_ledger_links VALUES ('i1', 'r1', 100, ?1)",
            "INSERT INTO packages (id, description, provider, status, invoice_id, created_at,
                                   updated_at)
             VALUES ('p1', 'Box', 'CTT', 'ordered', 'i1', ?1, ?1)",
        ] {
            sqlx::query(sql).bind(t).execute(&pool).await.unwrap();
        }

        MIGRATOR.run(&pool).await.unwrap();

        let count = |sql: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, i64>(sql)
                    .fetch_one(&pool)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(count("SELECT COUNT(*) FROM invoice_files").await, 1);
        assert_eq!(count("SELECT COUNT(*) FROM invoice_ledger_links").await, 1);
        assert_eq!(
            count("SELECT COUNT(*) FROM packages WHERE invoice_id = 'i1'").await,
            1
        );
        let statuses: Vec<String> = sqlx::query_scalar("SELECT status FROM invoices ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(statuses, ["paid", "unpaid"], "existing statuses are kept");
        sqlx::query(
            "INSERT INTO invoices (id, provider, amount_cents, invoice_date, due_date, status,
                                   created_at, updated_at)
             VALUES ('i3', 'New', 1, '2026-01-01', '2026-01-01', 'undefined', ?1, ?1)",
        )
        .bind(t)
        .execute(&pool)
        .await
        .unwrap();
        // Foreign keys are enforced again, and still point at the rebuilt table.
        assert_eq!(count("PRAGMA foreign_keys").await, 1);
        assert_eq!(
            count("SELECT COUNT(*) FROM pragma_foreign_key_check").await,
            0
        );
        sqlx::query("DELETE FROM invoices WHERE id = 'i1'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(count("SELECT COUNT(*) FROM invoice_files").await, 0);
        assert_eq!(
            count("SELECT COUNT(*) FROM packages WHERE invoice_id IS NULL").await,
            1
        );
    }

    /// 0013 rebuilds `ledger_rows`; invoice links must survive.
    #[tokio::test]
    async fn ledger_rebuild_keeps_links_and_adds_transfers() {
        let dir = tempfile::tempdir().unwrap();
        let options = SqliteConnectOptions::new()
            .filename(dir.path().join("caviar.db"))
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        MIGRATOR.run_to(12, &pool).await.unwrap();
        let t = "2026-01-01T00:00:00Z";
        for sql in [
            "INSERT INTO accounts (id, name, created_at, updated_at) VALUES ('a1', 'Main', ?1, ?1)",
            "INSERT INTO invoices (id, provider, amount_cents, invoice_date, due_date, status,
                                   created_at, updated_at)
             VALUES ('i1', 'EDP', 100, '2026-01-01', '2026-01-31', 'paid', ?1, ?1)",
            "INSERT INTO ledger_rows (id, kind, amount_cents, date, description, merchant, notes,
                                      account_id, external_fingerprint, excluded_from_budget,
                                      created_at, updated_at)
             VALUES ('r1', 'expense', 100, '2026-01-02', 'DD', 'EDP', 'n', 'a1', 'fp', 1, ?1, ?1),
                    ('r2', 'income', 200, '2026-01-03', 'Pay', NULL, NULL, 'a1', NULL, 0, ?1, ?1)",
            "INSERT INTO invoice_ledger_links VALUES ('i1', 'r1', 100, ?1)",
        ] {
            sqlx::query(sql).bind(t).execute(&pool).await.unwrap();
        }
        let rows = || {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, String>(
                    "SELECT json_array(id, kind, amount_cents, currency, date, description,
                                       merchant, notes, account_id, external_fingerprint,
                                       excluded_from_budget, created_at, updated_at)
                     FROM ledger_rows ORDER BY id",
                )
                .fetch_all(&pool)
                .await
                .unwrap()
            }
        };
        let before = rows().await;
        assert_eq!(before.len(), 2);

        MIGRATOR.run(&pool).await.unwrap();

        assert_eq!(rows().await, before);
        let count = |sql: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, i64>(sql)
                    .fetch_one(&pool)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(count("SELECT COUNT(*) FROM invoice_ledger_links").await, 1);
        assert_eq!(count("PRAGMA foreign_keys").await, 1);
        assert_eq!(
            count("SELECT COUNT(*) FROM pragma_foreign_key_check").await,
            0
        );
        assert_eq!(
            count(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index'
                 AND tbl_name = 'ledger_rows' AND sql IS NOT NULL"
            )
            .await,
            3
        );
        let insert = |id: &'static str, kind: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query(
                    "INSERT INTO ledger_rows (id, kind, amount_cents, date, account_id,
                                              created_at, updated_at)
                     VALUES (?1, ?2, 1, '2026-01-04', 'a1', ?3, ?3)",
                )
                .bind(id)
                .bind(kind)
                .bind(t)
                .execute(&pool)
                .await
            }
        };
        insert("r3", "transfer_out").await.unwrap();
        insert("r4", "transfer_in").await.unwrap();
        assert!(insert("r5", "transfer").await.is_err());
        // The links still point at the rebuilt table.
        sqlx::query("DELETE FROM ledger_rows WHERE id = 'r1'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(count("SELECT COUNT(*) FROM invoice_ledger_links").await, 0);
    }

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
