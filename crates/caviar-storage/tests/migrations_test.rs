use caviar_storage::{SqlitePool, connect_in_memory, connect_sqlite};
use sqlx::migrate::Migrator;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tempfile::TempDir;

const TS: &str = "2026-01-01T00:00:00.000000Z";

async fn exec(pool: &SqlitePool, sql: &str) -> Result<(), sqlx::Error> {
    // Test-only fixed SQL built with format!; production code binds parameters instead.
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await
        .map(|_| ())
}

async fn expect_check_violation(pool: &SqlitePool, sql: &str) {
    let err = exec(pool, sql).await.expect_err(sql);
    let msg = err.to_string();
    assert!(
        msg.contains("CHECK constraint failed"),
        "expected CHECK violation for `{sql}`, got: {msg}"
    );
}

async fn seed_account(pool: &SqlitePool, id: &str) {
    exec(
        pool,
        &format!(
            "INSERT INTO accounts (id, name, created_at, updated_at) VALUES ('{id}', '{id}', '{TS}', '{TS}')"
        ),
    )
    .await
    .unwrap();
}

async fn insert_ledger(
    pool: &SqlitePool,
    id: &str,
    account: &str,
    fingerprint: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO ledger_rows (id, kind, amount_cents, date, account_id, external_fingerprint, created_at, updated_at)
         VALUES (?, 'expense', 100, '2026-01-01', ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(account)
    .bind(fingerprint)
    .bind(TS)
    .bind(TS)
    .execute(pool)
    .await
    .map(|_| ())
}

#[tokio::test]
async fn file_database_uses_wal_and_foreign_keys() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("nested/caviar.db");
    let pool = connect_sqlite(&path).await.unwrap();
    assert!(path.exists());

    let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(mode.to_lowercase(), "wal");
    let fk: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(fk, 1);
    let timeout: i64 = sqlx::query_scalar("PRAGMA busy_timeout")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(timeout, 5000);
    pool.close().await;

    // Reopening an already-migrated database is a no-op.
    let pool = connect_sqlite(&path).await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn all_tables_exist() {
    let pool = connect_in_memory().await.unwrap();
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_sqlx_%' ORDER BY name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let expected = [
        "accounts",
        "api_tokens",
        "budget_categories",
        "budgets",
        "categories",
        "credit_cards",
        "custom_types",
        "dedup_keys",
        "event_tickets",
        "invoice_files",
        "invoice_ledger_links",
        "invoices",
        "job_history",
        "jobs",
        "ledger_rows",
        "notifications",
        "packages",
        "provider_category_mappings",
        "push_devices",
        "sessions",
        "stored_files",
        "ticket_events",
        "type_folders",
        "users",
        "workflow_folders",
        "workflows",
    ];
    assert_eq!(tables, expected);
}

#[tokio::test]
async fn check_constraints_reject_invalid_values() {
    let pool = connect_in_memory().await.unwrap();
    seed_account(&pool, "acc").await;

    let event = |id: &str, category: &str, status: &str| {
        format!(
            "INSERT INTO ticket_events (id, title, category, status, event_date, created_at, updated_at)
             VALUES ('{id}', 'Gig', '{category}', '{status}', '2099-01-01', '{TS}', '{TS}')"
        )
    };
    expect_check_violation(&pool, &event("e", "picnic", "upcoming")).await;
    expect_check_violation(&pool, &event("e", "concert", "maybe")).await;
    exec(&pool, &event("e", "concert", "upcoming"))
        .await
        .unwrap();
    expect_check_violation(
        &pool,
        &format!("INSERT INTO event_tickets (id, event_id, kind, created_at, updated_at) VALUES ('t', 'e', 'paper', '{TS}', '{TS}')"),
    )
    .await;

    expect_check_violation(
        &pool,
        &format!("INSERT INTO api_tokens (id, name, scope, token_prefix, token_hash, created_at) VALUES ('t', 'n', 'admin', 'p', 'h', '{TS}')"),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!("INSERT INTO workflows (id, name, status, definition_json, created_at, updated_at) VALUES ('w', 'n', 'paused', '{{}}', '{TS}', '{TS}')"),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!("INSERT INTO jobs (id, workflow_id, workflow_name, workflow_snapshot_json, trigger_kind, correlation_id, status, current_node_id, created_at, updated_at)
                  VALUES ('j', 'w', 'n', '{{}}', 'manual', 'c', 'completed', 'a', '{TS}', '{TS}')"),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!("INSERT INTO jobs (id, workflow_id, workflow_name, workflow_snapshot_json, trigger_kind, correlation_id, status, current_node_id, created_at, updated_at)
                  VALUES ('j', 'w', 'n', '{{}}', 'webhook', 'c', 'ready', 'a', '{TS}', '{TS}')"),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!("INSERT INTO job_history (id, workflow_id, workflow_name, trigger_kind, correlation_id, status, input_json, started_at, finished_at)
                  VALUES ('h', 'w', 'n', 'manual', 'c', 'running', '{{}}', '{TS}', '{TS}')"),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!("INSERT INTO budgets (id, name, amount_cents, frequency, created_at, updated_at) VALUES ('b', 'n', -1, 'monthly', '{TS}', '{TS}')"),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!("INSERT INTO budgets (id, name, amount_cents, frequency, created_at, updated_at) VALUES ('b', 'n', 1, 'hourly', '{TS}', '{TS}')"),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!("INSERT INTO invoices (id, provider, amount_cents, invoice_date, due_date, status, created_at, updated_at)
                  VALUES ('i', 'p', -5, '2026-01-01', '2026-01-31', 'unpaid', '{TS}', '{TS}')"),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!("INSERT INTO invoices (id, provider, amount_cents, invoice_date, due_date, status, created_at, updated_at)
                  VALUES ('i', 'p', 5, '2026-01-01', '2026-01-31', 'refunded', '{TS}', '{TS}')"),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!("INSERT INTO ledger_rows (id, kind, amount_cents, date, account_id, created_at, updated_at)
                  VALUES ('l', 'transfer', 1, '2026-01-01', 'acc', '{TS}', '{TS}')"),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!("INSERT INTO ledger_rows (id, kind, amount_cents, date, account_id, created_at, updated_at)
                  VALUES ('l', 'expense', -1, '2026-01-01', 'acc', '{TS}', '{TS}')"),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!(
            "INSERT INTO packages (id, description, provider, status, created_at, updated_at)
                  VALUES ('p', 'd', 'x', 'lost', '{TS}', '{TS}')"
        ),
    )
    .await;
    expect_check_violation(
        &pool,
        &format!("INSERT INTO stored_files (id, rel_path, original_filename, mime_type, size_bytes, sha256, created_at)
                  VALUES ('f', 'a', 'a', 'text/plain', -1, 'x', '{TS}')"),
    )
    .await;

    // Allocations must be strictly positive.
    exec(&pool, &format!("INSERT INTO invoices (id, provider, amount_cents, invoice_date, due_date, status, created_at, updated_at)
                          VALUES ('inv', 'p', 5, '2026-01-01', '2026-01-31', 'unpaid', '{TS}', '{TS}')")).await.unwrap();
    insert_ledger(&pool, "row", "acc", None).await.unwrap();
    expect_check_violation(
        &pool,
        &format!("INSERT INTO invoice_ledger_links (invoice_id, ledger_row_id, allocated_cents, created_at) VALUES ('inv', 'row', 0, '{TS}')"),
    )
    .await;

    // Foreign keys are enforced.
    let err = insert_ledger(&pool, "orphan", "missing-account", None)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("FOREIGN KEY"), "{err}");
}

#[tokio::test]
async fn type_folders_migration_keeps_types_and_references() {
    let dir = TempDir::new().unwrap();
    let options = SqliteConnectOptions::new()
        .filename(dir.path().join("old.db"))
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let all = sqlx::migrate!("./migrations");
    let before =
        Migrator::with_migrations(all.iter().filter(|m| m.version < 10).cloned().collect());
    before.run(&pool).await.unwrap();
    exec(
        &pool,
        &format!(
            "INSERT INTO custom_types (id, name, kind, fields_json, enum_values_json, created_at, updated_at)
             VALUES ('t', 'Status', 'enum', '[]', '[1]', '{TS}', '{TS}')"
        ),
    )
    .await
    .unwrap();
    exec(
        &pool,
        &format!(
            "INSERT INTO workflows (id, name, status, definition_json, input_type_id, created_at, updated_at)
             VALUES ('w', 'n', 'inactive', '{{}}', 't', '{TS}', '{TS}')"
        ),
    )
    .await
    .unwrap();

    all.run(&pool).await.unwrap();
    let row: (String, String, String, Option<String>) =
        sqlx::query_as("SELECT name, kind, enum_values_json, folder_id FROM custom_types")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(row, ("Status".into(), "enum".into(), "[1]".into(), None));
    let input_type = async || -> Option<String> {
        sqlx::query_scalar("SELECT input_type_id FROM workflows")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert_eq!(input_type().await.as_deref(), Some("t"));

    // Foreign keys are enforced again, against the rebuilt table.
    let broken: Vec<(String,)> = sqlx::query_as("SELECT \"table\" FROM pragma_foreign_key_check")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(broken.is_empty(), "{broken:?}");
    let err = exec(&pool, "UPDATE custom_types SET folder_id = 'nope'")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("FOREIGN KEY"), "{err}");
    exec(&pool, "DELETE FROM custom_types").await.unwrap();
    assert_eq!(input_type().await, None);
}

#[tokio::test]
async fn deleting_a_workflow_deletes_its_local_types() {
    let pool = connect_in_memory().await.unwrap();
    for sql in [
        format!(
            "INSERT INTO workflows (id, name, status, definition_json, created_at, updated_at)
             VALUES ('w', 'n', 'inactive', '{{}}', '{TS}', '{TS}')"
        ),
        format!(
            "INSERT INTO custom_types (id, name, fields_json, workflow_id, created_at, updated_at)
             VALUES ('local', 'T', '[]', 'w', '{TS}', '{TS}'),
                    ('global', 'T', '[]', NULL, '{TS}', '{TS}')"
        ),
        // The two tables now refer to each other.
        "UPDATE workflows SET input_type_id = 'local'".into(),
        "DELETE FROM workflows WHERE id = 'w'".into(),
    ] {
        exec(&pool, &sql).await.unwrap();
    }
    let left: Vec<String> = sqlx::query_scalar("SELECT id FROM custom_types")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(left, ["global"]);
}

#[tokio::test]
async fn ledger_fingerprint_is_unique_per_account() {
    let pool = connect_in_memory().await.unwrap();
    seed_account(&pool, "a1").await;
    seed_account(&pool, "a2").await;

    insert_ledger(&pool, "r1", "a1", Some("fp-1"))
        .await
        .unwrap();
    let err = insert_ledger(&pool, "r2", "a1", Some("fp-1"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("UNIQUE"), "{err}");

    // Same fingerprint on another account is fine.
    insert_ledger(&pool, "r3", "a2", Some("fp-1"))
        .await
        .unwrap();
    // Any number of rows without a fingerprint.
    insert_ledger(&pool, "r4", "a1", None).await.unwrap();
    insert_ledger(&pool, "r5", "a1", None).await.unwrap();
}

#[tokio::test]
async fn deleting_category_cascades_to_mappings() {
    let pool = connect_in_memory().await.unwrap();
    exec(
        &pool,
        &format!(
            "INSERT INTO categories (id, name, created_at) VALUES ('cat', 'Groceries', '{TS}')"
        ),
    )
    .await
    .unwrap();
    exec(
        &pool,
        &format!("INSERT INTO provider_category_mappings (id, provider_pattern, match_mode, category_id, created_at, updated_at)
                  VALUES ('m', 'pingo doce', 'contains', 'cat', '{TS}', '{TS}')"),
    )
    .await
    .unwrap();

    exec(&pool, "DELETE FROM categories WHERE id = 'cat'")
        .await
        .unwrap();
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM provider_category_mappings")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(remaining, 0);
}
