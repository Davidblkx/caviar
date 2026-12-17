# Task 10: Read-Only `sql_query` Node, `finance_list_categories` Node & `get()` Expression Function

## Dependencies
None.

## Goal
Give workflows clean, safe ways to fetch dynamic lists (such as invoice categories, accounts, or custom filtered records) from Caviar's SQLite database and map picked keys back to IDs:
1. **`finance_list_categories`** node (`crates/caviar-nodes/src/finance.rs`): zero-SQL convenience node returning `{ categories, names, by_name, count }` on branches `ok` / `empty`.
2. **Read-only `sql_query`** node (`crates/caviar-nodes/src/sql.rs`): executes parameterized read-only `SELECT` / `WITH` queries against Caviar's SQLite database with defense-in-depth (`PRAGMA query_only = ON`, single-statement SQL guard, auth table blocklist, `max_rows` cap), returning `{ rows, values, columns, count, truncated }` on branches `ok` / `empty`.
3. **`get(collection, key)`** expression function (`crates/caviar-core/src/expr.rs`): looks up a dynamic key in a Map (or integer index in an Array), returning `null` if missing — making `{{get(cats.by_name, decision.choice)}}` effortless in templates!

---

## Part 1: `finance_list_categories` Node (`crates/caviar-nodes/src/finance.rs` & `lib.rs`)

Add `pub struct ListCategories;` in `crates/caviar-nodes/src/finance.rs`:
- `key`: `"finance_list_categories"`
- `name`: `"List categories"`
- `category`: `NodeCategory::Finance`
- `description`: `"Lists all finance categories, plus ready-to-use `names` and `by_name` lookup maps for classification nodes."`
- `inputs`: `vec![]` (no required inputs; optional `search: T::String` substring filter if non-empty, case-insensitive on `name`).
- `branches`:
  - `ok` ("Categories", "One or more categories returned"):
    - `categories` (`T::Array`): full `CategoryDto` objects (`[{ id, name, color, icon, created_at }]`)
    - `names` (`T::Array`): array of category name strings (`["Groceries", "Utilities", ...]`) — plugs directly into `gemini_decision` choice criteria
    - `by_name` (`T::Map`): `{ "<name>": "<category_id_uuid>" }` — resolves a chosen category name back to its UUID via `{{get(cats.by_name, decision.choice)}}`
    - `count` (`T::Int`): number of categories
  - `empty` ("None", "No categories found"): same output shape (`[]`, `[]`, `{}`, `0`).
- `run`:
  1. Call `ctx.domain.finance.list_categories().await` (using `try_domain!`).
  2. If optional `search` is non-empty, filter `c.name.to_lowercase().contains(&needle)`.
  3. Build `categories` (`Vec<RRValue>` via `to_rr`), `names` (`Vec<RRValue>`), and `by_name` (`BTreeMap<String, RRValue>` mapping `c.name -> c.id.to_string()`).
  4. Route to `"empty"` if empty, else `"ok"`.
- Register `registry.register(Arc::new(finance::ListCategories))?;` in `crates/caviar-nodes/src/lib.rs::register_domain_nodes`.

---

## Part 2: Read-Only `sql_query` Node (`crates/caviar-nodes/src/sql.rs` & `lib.rs`)

Create `crates/caviar-nodes/src/sql.rs` and expose `pub mod sql;` in `crates/caviar-nodes/src/lib.rs`, registering `Arc::new(sql::SqlQuery)` in `register_io_external_nodes` (or `register_flow_and_human_nodes` — `NodeCategory::IoExternal` matches `pdf_reader`, `csv_reader`, `backup`).

### Node Definition
- `key`: `"sql_query"`
- `name`: `"SQL query (read-only)"`
- `category`: `NodeCategory::IoExternal`
- `description`: `"Runs a read-only SELECT query against Caviar's SQLite database. Returns rows as objects plus `values` (first column) for direct use in decision nodes."`
- `inputs`:
  1. `NodeField::required("query", T::String, "Single read-only SELECT or WITH ... SELECT statement (use ? for positional params)")`
  2. `NodeField::optional("params", T::Array, "Positional values bound to ? placeholders in the query")`
  3. `NodeField::optional("max_rows", T::Int, "Maximum rows to return (default 500, max 5000)").with_default(500)`
- `branches`:
  - `ok` ("Rows", "Query returned one or more rows"):
    - `rows` (`T::Array`): array of maps `{ col_name: value }`
    - `values` (`T::Array`): first column value of each row (handy for `SELECT name FROM categories` → `{{sql.values}}`)
    - `columns` (`T::Array`): column names in result order
    - `count` (`T::Int`): number of returned rows
    - `truncated` (`T::Bool`): `true` if more rows existed beyond `max_rows`
  - `empty` ("Empty", "Query returned 0 rows"): same output shape with empty arrays, `count: 0`, `truncated: false`.

### Defense-in-Depth Read-Only Safety
1. **Static SQL Validator (`pub fn validate_readonly_sql(sql: &str) -> Result<String, String>`)**:
   - Strip leading/trailing whitespace and SQL comments (`-- ... \n` and `/* ... */`) while scanning outside single/double/backtick/bracket-quoted literals.
   - Allow at most one trailing `;`; reject any `;` followed by non-whitespace/non-comment tokens (prevents stacked statements!).
   - Require the first keyword token (case-insensitive) to be `SELECT` or `WITH`.
   - Reject any forbidden keyword token outside string literals:
     `INSERT`, `UPDATE`, `DELETE`, `REPLACE`, `DROP`, `ALTER`, `CREATE`, `ATTACH`, `DETACH`, `PRAGMA`, `VACUUM`, `REINDEX`, `BEGIN`, `COMMIT`, `ROLLBACK`, `SAVEPOINT`, `RELEASE`.
   - Reject any identifier token (case-insensitive, unquoted or quoted) referencing sensitive auth tables:
     `sessions`, `api_tokens`.
2. **SQLite Engine-Level Enforcement**:
   - Acquire a single connection: `let mut conn = ctx.services.db.acquire().await?`.
   - Execute `sqlx::query("PRAGMA query_only = ON").execute(&mut *conn).await?`.
   - Run the query inside a helper so that **no matter whether the query succeeds or fails**, we run `sqlx::query("PRAGMA query_only = OFF").execute(&mut *conn).await`.
   - If resetting `PRAGMA query_only = OFF` ever returns `Err`, call `conn.detach()` (or drop/close the connection) so a read-only connection can **never** leak back into the shared write pool!
3. **Parameter Binding & Row Decoding**:
   - Bind each element of `params` in order:
     - `RRValue::None` → `Option::<String>::None`
     - `RRValue::Bool(b)` → `if b { 1i64 } else { 0i64 }`
     - `RRValue::Int(n)` → `n`
     - `RRValue::Float(f)` → `f`
     - `RRValue::String(s)` → `s`
     - `RRValue::Array` / `RRValue::Map` → `serde_json::to_string(&v)`
   - Fetch rows via `query.fetch(&mut *conn)` (streaming with `futures::TryStreamExt` or `fetch_all` after checking; streaming up to `max_rows + 1` avoids loading huge tables into RAM!). Note: check if `futures` is already a dependency of `caviar-nodes`; if not, wrapping or using `sqlx::query(...).fetch_all` vs adding `futures-util` — check `crates/caviar-nodes/Cargo.toml` before adding any crate! Even simpler: wrap `SELECT * FROM ({cleaned_sql}) LIMIT ?` or stream with `futures_util::TryStreamExt` if already in workspace dependencies (keep dependencies honest per `AGENTS.md`!).
     - Note: wrapping as `SELECT * FROM ({cleaned_sql}) LIMIT {max_rows_plus_1}` works cleanly for any `SELECT` or `WITH ... SELECT`? Careful: `SELECT * FROM (WITH cte AS (...) SELECT ...)` is valid in SQLite 3.8.3+, and `LIMIT` in a subquery is also valid! Verify with a unit test covering `WITH cte AS (...) SELECT ... ORDER BY ... LIMIT ...`!
   - Decode each column using `row.try_get_raw(i)` + `ValueRef::type_info().name()`:
     - `"NULL"` (or `raw.is_null()`) → `RRValue::None`
     - `"INTEGER"` → `RRValue::Int(row.try_get::<i64, _>(i)?)`
     - `"REAL"` → `RRValue::Float(row.try_get::<f64, _>(i)?)`
     - `"TEXT"` → `RRValue::String(row.try_get::<String, _>(i)?)`
     - `"BLOB"` → base64 string (or `hex` — `base64` is already in workspace or use simple hex string if not in `caviar-nodes/Cargo.toml`).
   - Build `values`: for each returned row, take column 0's decoded `RRValue` (if `columns.len() >= 1`).

---

## Part 3: Built-in `get(collection, key)` Expression Function (`crates/caviar-core/src/expr.rs`)

Add `Func::Get` to `crates/caviar-core/src/expr.rs`:
- **Catalog entry** (so `GET /api/v1/expressions/functions` and Studio's CodeMirror editor expose it automatically):
  - `name`: `"get"`
  - `category`: `"collection"`
  - `signature`: `"get(collection, key)"`
  - `description`: `"Looks up a dynamic key in a map or 0-based index in an array; returns null if missing."`
  - `example`: `"get(cats.by_name, classify.choice)"`
- **Arity**: `2` (`collection`, `key`).
- **Behavior**:
  - `(RRValue::None, _)` → `Ok(RRValue::None)` (null-safe!).
  - `(RRValue::Map(m), RRValue::String(k))` → `Ok(m.get(k).cloned().unwrap_or(RRValue::None))`
  - `(RRValue::Map(_), RRValue::None)` → `Ok(RRValue::None)`
  - `(RRValue::Array(items), RRValue::Int(idx))` → `Ok(usize::try_from(idx).ok().and_then(|i| items.get(i)).cloned().unwrap_or(RRValue::None))`
  - `(RRValue::Array(_), RRValue::None)` → `Ok(RRValue::None)`
  - Any other type combination → descriptive `ExprError::Type(...)`.

---

## Part 4: Documentation

- Add `docs/nodes/finance_list_categories.md` and `docs/nodes/sql_query.md`.
- Register both in `docs/nodes/README.md`.
- Add `get(collection, key)` to `docs/templates-and-expressions.md` if the function table is listed there.

---

## Tests to Write

1. **Unit tests in `crates/caviar-core/src/expr.rs`**:
   - `get(map, "key")` returns value, missing key returns `null`, `get(null, "k")` returns `null`, `get(map, null)` returns `null`.
   - `get(array, 1)` returns element, out-of-bounds or negative index returns `null`.
   - Type error when indexing a string or passing int key to map.
   - Verify `catalog()` includes `"get"`.
2. **Unit & integration tests for `sql_query` (`crates/caviar-nodes/src/sql.rs` or `crates/caviar-nodes/tests/`)**:
   - Valid `SELECT name FROM categories ORDER BY name` → `ok` branch with `rows`, `values`, `columns`, `count`, `truncated: false`.
   - Parameterized `SELECT id, name FROM categories WHERE name = ?` with `params: ["Utilities"]` → matches 1 row; non-matching param → `empty` branch.
   - `WITH` CTE query works cleanly.
   - `max_rows` cap sets `truncated: true` and returns exactly `max_rows` rows.
   - Safety rejections:
     - `DELETE FROM categories`, `INSERT INTO ...`, `UPDATE ...`, `DROP TABLE ...`, `PRAGMA ...`, `ATTACH ...` → `Fail`.
     - Stacked statements `SELECT 1; DROP TABLE categories` → `Fail`.
     - Auth tables `SELECT * FROM sessions` and `SELECT * FROM api_tokens` (including quoted `"api_tokens"`) → `Fail`.
   - Verify after a failed `sql_query`, the pool can still perform normal writes (i.e. `PRAGMA query_only = OFF` was properly restored!).
3. **Tests for `finance_list_categories` (`crates/caviar-nodes/tests/domain_nodes.rs`)**:
   - Empty DB → `empty` branch.
   - With 2 categories → `ok` branch with `categories`, `names`, `by_name`, `count: 2`; optional `search` filters case-insensitively.

---

## Files to Touch
- `crates/caviar-nodes/src/finance.rs`
- `crates/caviar-nodes/src/sql.rs` (new)
- `crates/caviar-nodes/src/lib.rs`
- `crates/caviar-core/src/expr.rs`
- `crates/caviar-nodes/tests/domain_nodes.rs` (and/or new `crates/caviar-nodes/tests/sql_query.rs`)
- `docs/nodes/finance_list_categories.md` (new)
- `docs/nodes/sql_query.md` (new)
- `docs/nodes/README.md`
- `docs/templates-and-expressions.md`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
