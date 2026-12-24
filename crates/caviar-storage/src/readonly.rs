//! Ad-hoc read-only queries written by the user (the `sql_query` node).
//!
//! Three independent guards keep them read-only: the text is checked before running
//! ([`validate_readonly_sql`]), it only ever runs wrapped in an outer `SELECT`, and the
//! connection has `PRAGMA query_only` on meanwhile.

use std::time::{Duration, Instant};

use serde_json::{Number, Value};
use sqlx::pool::PoolConnection;
use sqlx::sqlite::{SqliteArguments, SqliteRow};
use sqlx::{
    AssertSqlSafe, Column, Either, Executor, Row, SqlSafeStr, Sqlite, Statement, TypeInfo, ValueRef,
};

use crate::SqlitePool;

/// Longest a query may run: it keeps one of the few pooled connections busy.
pub const MAX_DURATION: Duration = Duration::from_secs(30);

/// How many SQLite instructions run between two checks of the time limit.
const PROGRESS_STEPS: i32 = 10_000;

/// Keywords that write, or change the connection or its transaction.
const FORBIDDEN: [&str; 17] = [
    "insert",
    "update",
    "delete",
    "replace",
    "drop",
    "alter",
    "create",
    "attach",
    "detach",
    "pragma",
    "vacuum",
    "reindex",
    "begin",
    "commit",
    "rollback",
    "savepoint",
    "release",
];

/// Credentials (push endpoints are secret URLs), which workflows have no business reading, and the table-valued function
/// that exposes raw database pages.
const HIDDEN_TABLES: [&str; 6] = [
    "sessions",
    "api_tokens",
    "push_devices",
    "sqlite_dbpage",
    "sqlite_dbdata",
    "sqlite_dbptr",
];

#[derive(Debug, thiserror::Error)]
pub enum ReadonlyQueryError {
    /// The query was not run.
    #[error("{0}")]
    Rejected(String),
    #[error("the query took longer than {} s", .0.as_secs())]
    TimedOut(Duration),
    #[error(transparent)]
    Sql(#[from] sqlx::Error),
}

impl ReadonlyQueryError {
    /// Whether the same query may work later (e.g. no connection was free).
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::Sql(sqlx::Error::PoolTimedOut | sqlx::Error::Io(_))
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct QueryResult {
    pub columns: Vec<String>,
    /// One value per column. BLOBs are hexadecimal strings.
    pub rows: Vec<Vec<Value>>,
    /// Whether there were more rows than asked for.
    pub truncated: bool,
}

enum Token {
    /// A keyword, name or number; `call` when `(` follows.
    Word { text: String, call: bool },
    /// `'…'`, `"…"`, `` `…` `` or `[…]`, without the quotes.
    Quoted(String),
}

/// Checks that `sql` is one `SELECT` (or `WITH … SELECT`) that reads no credentials.
/// Returns it without comments and the final `;`.
pub fn validate_readonly_sql(sql: &str) -> Result<String, String> {
    let (cleaned, tokens) = scan(sql)?;
    match tokens.first() {
        Some(Token::Word { text, .. })
            if ["select", "with"].contains(&text.to_lowercase().as_str()) => {}
        _ => return Err("only SELECT (or WITH … SELECT) queries are allowed".into()),
    }
    for token in &tokens {
        // SQLite also accepts a string literal as a table name (`FROM 'sessions'`), so the
        // kind of quotes makes no difference.
        let (Token::Word { text, .. } | Token::Quoted(text)) = token;
        let text = text.to_lowercase();
        if HIDDEN_TABLES.contains(&text.as_str()) || text.starts_with("pragma_") {
            return Err(format!("`{text}` cannot be queried"));
        }
        // `replace(…)` is also a harmless string function.
        if let Token::Word { call, .. } = token
            && FORBIDDEN.contains(&text.as_str())
            && !(text == "replace" && *call)
        {
            return Err(format!(
                "`{}` is not allowed in a read-only query",
                text.to_uppercase()
            ));
        }
    }
    Ok(cleaned)
}

/// Splits `sql` into the tokens worth checking and a copy without comments and final `;`.
fn scan(sql: &str) -> Result<(String, Vec<Token>), String> {
    if sql.contains('\0') {
        return Err("the query contains a NUL character".into());
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$' || !c.is_ascii();
    let mut out = String::with_capacity(sql.len());
    let mut tokens = Vec::new();
    let mut ended = false;
    let mut paren_depth: i64 = 0;
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            out.push(c);
            continue;
        }
        if c == '-' && chars.peek() == Some(&'-') {
            chars.by_ref().find(|c| *c == '\n');
            out.push(' ');
            continue;
        }
        if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut previous = ' ';
            for c in chars.by_ref() {
                if previous == '*' && c == '/' {
                    break;
                }
                previous = c;
            }
            out.push(' ');
            continue;
        }
        if ended {
            return Err("only one statement is allowed".into());
        }
        match c {
            ';' => ended = true,
            '\0' => return Err("the query contains a NUL character".into()),
            '\'' | '"' | '`' | '[' => {
                let close = if c == '[' { ']' } else { c };
                out.push(c);
                let mut text = String::new();
                loop {
                    let Some(c) = chars.next() else {
                        return Err(format!("unterminated {close} quote"));
                    };
                    out.push(c);
                    if c != close {
                        text.push(c);
                    } else if close != ']' && chars.peek() == Some(&close) {
                        // A doubled quote stands for itself.
                        chars.next();
                        out.push(close);
                        text.push(close);
                    } else {
                        break;
                    }
                }
                tokens.push(Token::Quoted(text));
            }
            c if is_word(c) => {
                let mut text = String::from(c);
                while let Some(c) = chars.next_if(|c| is_word(*c)) {
                    text.push(c);
                }
                out.push_str(&text);
                let call = chars.clone().find(|c| !c.is_whitespace()) == Some('(');
                tokens.push(Token::Word { text, call });
            }
            '(' => {
                paren_depth += 1;
                out.push(c);
            }
            ')' => {
                paren_depth -= 1;
                if paren_depth < 0 {
                    return Err("unmatched `)` in query".into());
                }
                out.push(c);
            }
            c => out.push(c),
        }
    }
    if paren_depth != 0 {
        return Err("unclosed `(` in query".into());
    }
    Ok((out.trim().to_owned(), tokens))
}

/// Runs a query accepted by [`validate_readonly_sql`], with `params` bound to its `?`
/// placeholders, and returns at most `max_rows` rows.
pub async fn run_readonly_query(
    pool: &SqlitePool,
    sql: &str,
    params: &[Value],
    max_rows: usize,
) -> Result<QueryResult, ReadonlyQueryError> {
    run_with_limit(pool, sql, params, max_rows, MAX_DURATION).await
}

async fn run_with_limit(
    pool: &SqlitePool,
    sql: &str,
    params: &[Value],
    max_rows: usize,
    max_duration: Duration,
) -> Result<QueryResult, ReadonlyQueryError> {
    let sql = validate_readonly_sql(sql).map_err(ReadonlyQueryError::Rejected)?;
    // One more row than asked for tells whether there are more.
    let wrapped = format!(
        "SELECT * FROM (\n{sql}\n) LIMIT {}",
        max_rows.saturating_add(1)
    );

    let mut guard = ReadonlyConnection::new(pool.acquire().await?);
    let deadline = Instant::now() + max_duration;
    guard.enable(deadline).await?;
    let result = fetch(&mut guard.conn, &wrapped, params, max_rows).await;
    let interrupted =
        matches!(result, Err(ReadonlyQueryError::Sql(_))) && Instant::now() >= deadline;
    guard.disable().await;
    if interrupted {
        return Err(ReadonlyQueryError::TimedOut(max_duration));
    }
    result
}

/// A pooled connection that refuses writes. Unless [`disable`](Self::disable) succeeds
/// (an error, or the caller was cancelled), it is closed instead of going back to the pool,
/// where it would make other writers fail.
struct ReadonlyConnection {
    conn: PoolConnection<Sqlite>,
    restored: bool,
}

impl ReadonlyConnection {
    fn new(conn: PoolConnection<Sqlite>) -> Self {
        Self {
            conn,
            restored: true,
        }
    }

    async fn enable(&mut self, deadline: Instant) -> Result<(), sqlx::Error> {
        self.restored = false;
        sqlx::query("PRAGMA query_only = ON")
            .execute(&mut *self.conn)
            .await?;
        self.conn
            .lock_handle()
            .await?
            .set_progress_handler(PROGRESS_STEPS, move || Instant::now() < deadline);
        Ok(())
    }

    async fn disable(&mut self) {
        match self.conn.lock_handle().await {
            Ok(mut handle) => handle.remove_progress_handler(),
            Err(_) => return,
        }
        self.restored = sqlx::query("PRAGMA query_only = OFF")
            .execute(&mut *self.conn)
            .await
            .is_ok();
    }
}

impl Drop for ReadonlyConnection {
    fn drop(&mut self) {
        if !self.restored {
            self.conn.close_on_drop();
        }
    }
}

async fn fetch(
    conn: &mut PoolConnection<Sqlite>,
    sql: &str,
    params: &[Value],
    max_rows: usize,
) -> Result<QueryResult, ReadonlyQueryError> {
    let statement = (&mut **conn)
        .prepare(AssertSqlSafe(sql.to_owned()).into_sql_str())
        .await?;
    // SQLite would silently read missing values as NULL.
    if let Some(Either::Right(expected)) = statement.parameters()
        && expected != params.len()
    {
        return Err(ReadonlyQueryError::Rejected(format!(
            "the query has {expected} placeholder(s) but got {} value(s)",
            params.len()
        )));
    }
    let columns: Vec<String> = statement
        .columns()
        .iter()
        .map(|c| c.name().to_owned())
        .collect();
    let mut query = statement.query();
    for param in params {
        query = bind(query, param);
    }
    let mut rows = query.fetch_all(&mut **conn).await?;
    let truncated = rows.len() > max_rows;
    rows.truncate(max_rows);
    let rows = rows
        .iter()
        .map(|row| (0..row.len()).map(|i| decode(row, i)).collect())
        .collect::<Result<_, sqlx::Error>>()?;
    Ok(QueryResult {
        columns,
        rows,
        truncated,
    })
}

type Query<'q> = sqlx::query::Query<'q, Sqlite, SqliteArguments>;

fn bind<'q>(query: Query<'q>, value: &Value) -> Query<'q> {
    match value {
        Value::Null => query.bind(None::<String>),
        Value::Bool(b) => query.bind(i64::from(*b)),
        Value::Number(n) => match n.as_i64() {
            Some(i) => query.bind(i),
            None => query.bind(n.as_f64()),
        },
        Value::String(s) => query.bind(s.clone()),
        Value::Array(_) | Value::Object(_) => query.bind(value.to_string()),
    }
}

fn decode(row: &SqliteRow, index: usize) -> Result<Value, sqlx::Error> {
    let raw = row.try_get_raw(index)?;
    if raw.is_null() {
        return Ok(Value::Null);
    }
    // The type of this value: SQLite columns may mix types.
    let kind = raw.type_info().name().to_owned();
    Ok(match kind.as_str() {
        "INTEGER" => row.try_get::<i64, _>(index)?.into(),
        // JSON has no infinity.
        "REAL" => Number::from_f64(row.try_get(index)?).map_or(Value::Null, Value::Number),
        "BLOB" => {
            let bytes: Vec<u8> = row.try_get(index)?;
            Value::String(bytes.iter().map(|b| format!("{b:02x}")).collect())
        }
        _ => Value::String(row.try_get(index)?),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{connect_in_memory, connect_sqlite};

    #[test]
    fn accepts_single_reads() {
        for (sql, cleaned) in [
            (" SELECT 1 ; ", "SELECT 1"),
            ("select 1 -- note; DROP TABLE x", "select 1"),
            (
                "/* first */ WITH a AS (SELECT 1) SELECT * FROM a",
                "WITH a AS (SELECT 1) SELECT * FROM a",
            ),
            (
                "SELECT 'it''s; DELETE -- me'",
                "SELECT 'it''s; DELETE -- me'",
            ),
            (
                "SELECT \"update\", [drop] FROM t",
                "SELECT \"update\", [drop] FROM t",
            ),
            (
                "SELECT replace (name, 'a', 'b'), updated_at FROM t",
                "SELECT replace (name, 'a', 'b'), updated_at FROM t",
            ),
            ("SELECT 'açúcar' AS é", "SELECT 'açúcar' AS é"),
            ("SELECT 1; /* end */ -- bye", "SELECT 1"),
        ] {
            assert_eq!(validate_readonly_sql(sql).as_deref(), Ok(cleaned), "{sql}");
        }
    }

    #[test]
    fn rejects_everything_else() {
        for sql in [
            "",
            "-- SELECT 1",
            "DELETE FROM categories",
            "INSERT INTO categories VALUES (1)",
            "UPDATE categories SET name = 'x'",
            "DROP TABLE categories",
            "PRAGMA query_only = OFF",
            "ATTACH 'x.db' AS x",
            "VALUES (1)",
            "EXPLAIN SELECT 1",
            "SELECT 1; DROP TABLE categories",
            "SELECT 1; SELECT 2",
            "SELECT 1;;",
            "WITH a AS (SELECT 1) DELETE FROM categories",
            "WITH a AS (SELECT 1) REPLACE INTO categories SELECT * FROM a",
            "SELECT 'open",
            "SELECT 1 \0",
            "SELECT * FROM sessions",
            "SELECT * FROM main.Api_Tokens",
            "SELECT * FROM \"api_tokens\"",
            "SELECT * FROM [sessions]",
            "SELECT * FROM `sessions`",
            "SELECT * FROM 'sessions'",
            "SELECT * FROM/**/sessions",
            "SELECT * FROM pragma_database_list",
            "SELECT * FROM PRAGMA_TABLE_INFO('invoices')",
            "SELECT * FROM push_devices",
            "SELECT * FROM sqlite_dbdata",
            "SELECT * FROM sqlite_dbptr",
            "SELECT * FROM \"sessions\0\"",
            "SELECT 'a\0b'",
            "SELECT 1) UNION ALL SELECT 2 FROM (SELECT 3",
            "SELECT (1 + 2",
        ] {
            assert!(validate_readonly_sql(sql).is_err(), "{sql}");
        }
    }

    #[tokio::test]
    async fn decodes_values_and_caps_rows() {
        let pool = connect_in_memory().await.unwrap();
        let params = [
            json!(7),
            json!(1.5),
            json!("x"),
            json!(true),
            json!(null),
            json!([1]),
        ];
        let one = run_readonly_query(
            &pool,
            "SELECT ? AS i, ? AS f, ? AS s, ? AS b, ? AS n, ? AS j, x'0aFF' AS blob",
            &params,
            10,
        )
        .await
        .unwrap();
        assert_eq!(one.columns, ["i", "f", "s", "b", "n", "j", "blob"]);
        assert_eq!(
            one.rows,
            [[
                json!(7),
                json!(1.5),
                json!("x"),
                json!(1),
                json!(null),
                json!("[1]"),
                json!("0aff")
            ]]
        );
        assert!(!one.truncated);

        // Order and inner limits survive the wrapping.
        let numbers = "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 9)
                       SELECT x FROM n ORDER BY x DESC LIMIT 5 -- five";
        let all = run_readonly_query(&pool, numbers, &[], 5).await.unwrap();
        assert_eq!(
            all.rows,
            [[9], [8], [7], [6], [5]].map(|r| r.map(Value::from))
        );
        assert!(!all.truncated);
        let some = run_readonly_query(&pool, numbers, &[], 2).await.unwrap();
        assert_eq!((some.rows.len(), some.truncated), (2, true));

        let none = run_readonly_query(&pool, "SELECT id FROM categories", &[], 2)
            .await
            .unwrap();
        assert_eq!((none.columns.len(), none.rows.len()), (1, 0));
        for params in [&[][..], &[json!(1), json!(2)]] {
            let err = run_readonly_query(&pool, "SELECT ?", params, 1).await;
            assert!(
                matches!(err, Err(ReadonlyQueryError::Rejected(_))),
                "{err:?}"
            );
        }
    }

    #[tokio::test]
    async fn the_pool_stays_writable() {
        let dir = tempfile::tempdir().unwrap();
        let pool = connect_sqlite(&dir.path().join("caviar.db")).await.unwrap();
        let endless = "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n)
                       SELECT count(*) FROM n";
        let write = async || {
            // Every pooled connection can write again.
            let mut conns = Vec::new();
            for _ in 0..pool.options().get_max_connections() {
                let mut conn = pool.acquire().await.unwrap();
                sqlx::query("DELETE FROM categories")
                    .execute(&mut *conn)
                    .await
                    .unwrap();
                conns.push(conn);
            }
        };

        assert!(
            run_readonly_query(&pool, "SELECT * FROM nope", &[], 1)
                .await
                .is_err()
        );
        write().await;
        let limit = Duration::from_millis(100);
        let err = run_with_limit(&pool, endless, &[], 1, limit).await;
        assert!(
            matches!(err, Err(ReadonlyQueryError::TimedOut(_))),
            "{err:?}"
        );
        write().await;
        // Cancelled while running.
        let cancelled = tokio::time::timeout(
            limit,
            run_with_limit(&pool, endless, &[], 1, Duration::from_millis(400)),
        )
        .await;
        assert!(cancelled.is_err());
        write().await;
    }

    #[tokio::test]
    async fn the_connection_itself_refuses_writes() {
        let pool = connect_in_memory().await.unwrap();
        let mut guard = ReadonlyConnection::new(pool.acquire().await.unwrap());
        let deadline = Instant::now() + MAX_DURATION;
        guard.enable(deadline).await.unwrap();
        let write = sqlx::query("DELETE FROM categories");
        let err = write.execute(&mut *guard.conn).await.unwrap_err();
        assert!(err.to_string().contains("readonly"), "{err}");
        guard.disable().await;
        assert!(guard.restored);
    }
}
