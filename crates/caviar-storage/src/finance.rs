//! Personal finance tables. Every function takes a connection so the domain service can
//! group writes and the events they emit in one transaction.

use caviar_protocol::finance::*;
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use crate::StorageError;
use crate::time::{fmt_date, fmt_ts, parse_date, parse_opt_ts, parse_ts, parse_uuid};

type Conn = SqliteConnection;
type Res<T> = Result<T, StorageError>;

const MAX_PAGE: u32 = 1000;
const DEFAULT_PAGE: u32 = 100;

fn page(limit: Option<u32>) -> i64 {
    i64::from(limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE))
}

fn id(row: &SqliteRow, col: &'static str) -> Res<Uuid> {
    parse_uuid(col, row.try_get(col)?)
}

fn opt_id(row: &SqliteRow, col: &'static str) -> Res<Option<Uuid>> {
    let raw: Option<String> = row.try_get(col)?;
    raw.map(|r| parse_uuid(col, &r)).transpose()
}

fn ts(row: &SqliteRow, col: &'static str) -> Res<DateTime<Utc>> {
    parse_ts(col, row.try_get(col)?)
}

fn date(row: &SqliteRow, col: &'static str) -> Res<NaiveDate> {
    parse_date(col, row.try_get(col)?)
}

fn id_list(row: &SqliteRow, col: &'static str) -> Res<Vec<Uuid>> {
    let raw: Option<String> = row.try_get(col)?;
    let ids: Vec<String> = match raw {
        Some(json) => serde_json::from_str(&json).map_err(|e| StorageError::corrupt(col, e))?,
        None => Vec::new(),
    };
    let mut ids = ids
        .iter()
        .map(|s| parse_uuid(col, s))
        .collect::<Res<Vec<_>>>()?;
    ids.sort();
    Ok(ids)
}

fn opt_str(id: Option<Uuid>) -> Option<String> {
    id.map(|i| i.to_string())
}

fn parse_enum<T: std::str::FromStr<Err = String>>(row: &SqliteRow, col: &'static str) -> Res<T> {
    let raw: &str = row.try_get(col)?;
    raw.parse().map_err(|e| StorageError::corrupt(col, e))
}

// ======================================================================= users

fn user(row: &SqliteRow) -> Res<FinanceUserDto> {
    Ok(FinanceUserDto {
        id: id(row, "id")?,
        name: row.try_get("name")?,
        created_at: ts(row, "created_at")?,
        updated_at: ts(row, "updated_at")?,
    })
}

pub async fn list_users(conn: &mut Conn) -> Res<Vec<FinanceUserDto>> {
    let rows = sqlx::query("SELECT * FROM users ORDER BY name COLLATE NOCASE")
        .fetch_all(&mut *conn)
        .await?;
    rows.iter().map(user).collect()
}

pub async fn get_user(conn: &mut Conn, id: Uuid) -> Res<Option<FinanceUserDto>> {
    let row = sqlx::query("SELECT * FROM users WHERE id = ?")
        .bind(id.to_string())
        .fetch_optional(&mut *conn)
        .await?;
    row.as_ref().map(user).transpose()
}

pub async fn insert_user(
    conn: &mut Conn,
    input: &FinanceUserInput,
    now: DateTime<Utc>,
) -> Res<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, name, created_at, updated_at) VALUES (?, ?, ?, ?)")
        .bind(id.to_string())
        .bind(&input.name)
        .bind(fmt_ts(now))
        .bind(fmt_ts(now))
        .execute(&mut *conn)
        .await?;
    Ok(id)
}

pub async fn update_user(
    conn: &mut Conn,
    id: Uuid,
    input: &FinanceUserInput,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query("UPDATE users SET name = ?, updated_at = ? WHERE id = ?")
        .bind(&input.name)
        .bind(fmt_ts(now))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete_user(conn: &mut Conn, id: Uuid) -> Res<bool> {
    delete_by_id(conn, "users", id).await
}

async fn delete_by_id(conn: &mut Conn, table: &'static str, id: Uuid) -> Res<bool> {
    let res = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM {table} WHERE id = ?"
    )))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

// ======================================================================= categories

fn category(row: &SqliteRow) -> Res<CategoryDto> {
    Ok(CategoryDto {
        id: id(row, "id")?,
        name: row.try_get("name")?,
        color: row.try_get("color")?,
        icon: row.try_get("icon")?,
        created_at: ts(row, "created_at")?,
    })
}

pub async fn list_categories(conn: &mut Conn) -> Res<Vec<CategoryDto>> {
    let rows = sqlx::query("SELECT * FROM categories ORDER BY name COLLATE NOCASE")
        .fetch_all(&mut *conn)
        .await?;
    rows.iter().map(category).collect()
}

pub async fn get_category(conn: &mut Conn, id: Uuid) -> Res<Option<CategoryDto>> {
    let row = sqlx::query("SELECT * FROM categories WHERE id = ?")
        .bind(id.to_string())
        .fetch_optional(&mut *conn)
        .await?;
    row.as_ref().map(category).transpose()
}

pub async fn insert_category(
    conn: &mut Conn,
    input: &CategoryInput,
    now: DateTime<Utc>,
) -> Res<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO categories (id, name, color, icon, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(&input.name)
    .bind(&input.color)
    .bind(&input.icon)
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

pub async fn update_category(conn: &mut Conn, id: Uuid, input: &CategoryInput) -> Res<bool> {
    let res = sqlx::query("UPDATE categories SET name = ?, color = ?, icon = ? WHERE id = ?")
        .bind(&input.name)
        .bind(&input.color)
        .bind(&input.icon)
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete_category(conn: &mut Conn, id: Uuid) -> Res<bool> {
    delete_by_id(conn, "categories", id).await
}

// ======================================================================= provider mappings

const MAPPING_SELECT: &str = "SELECT m.*, c.name AS category_name
    FROM provider_category_mappings m LEFT JOIN categories c ON c.id = m.category_id";

fn mapping(row: &SqliteRow) -> Res<ProviderMappingDto> {
    Ok(ProviderMappingDto {
        id: id(row, "id")?,
        provider_pattern: row.try_get("provider_pattern")?,
        match_mode: parse_enum(row, "match_mode")?,
        category_id: id(row, "category_id")?,
        category_name: row.try_get("category_name")?,
        created_at: ts(row, "created_at")?,
        updated_at: ts(row, "updated_at")?,
    })
}

pub async fn list_mappings(conn: &mut Conn) -> Res<Vec<ProviderMappingDto>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{MAPPING_SELECT} ORDER BY m.provider_pattern"
    )))
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(mapping).collect()
}

pub async fn get_mapping(conn: &mut Conn, id: Uuid) -> Res<Option<ProviderMappingDto>> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{MAPPING_SELECT} WHERE m.id = ?"
    )))
    .bind(id.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    row.as_ref().map(mapping).transpose()
}

/// `input.provider_pattern` must already be normalized.
pub async fn insert_mapping(
    conn: &mut Conn,
    input: &ProviderMappingInput,
    now: DateTime<Utc>,
) -> Res<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO provider_category_mappings
             (id, provider_pattern, match_mode, category_id, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(&input.provider_pattern)
    .bind(input.match_mode.as_str())
    .bind(input.category_id.to_string())
    .bind(fmt_ts(now))
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

pub async fn update_mapping(
    conn: &mut Conn,
    id: Uuid,
    input: &ProviderMappingInput,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE provider_category_mappings
         SET provider_pattern = ?, match_mode = ?, category_id = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&input.provider_pattern)
    .bind(input.match_mode.as_str())
    .bind(input.category_id.to_string())
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete_mapping(conn: &mut Conn, id: Uuid) -> Res<bool> {
    delete_by_id(conn, "provider_category_mappings", id).await
}

/// Category for already-normalized text: an exact mapping wins, otherwise the longest
/// `contains` pattern found in the text.
pub async fn lookup_category(conn: &mut Conn, normalized: &str) -> Res<Option<Uuid>> {
    Ok(lookup_mapping(conn, normalized)
        .await?
        .map(|m| m.category_id))
}

/// The mapping for a normalized provider: an exact pattern wins, then the longest
/// `contains` pattern.
pub async fn lookup_mapping(conn: &mut Conn, normalized: &str) -> Res<Option<ProviderMappingDto>> {
    if normalized.is_empty() {
        return Ok(None);
    }
    let exact = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{MAPPING_SELECT} WHERE m.match_mode = 'exact' AND m.provider_pattern = ?"
    )))
    .bind(normalized)
    .fetch_optional(&mut *conn)
    .await?;
    let row = match exact {
        Some(row) => Some(row),
        None => {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "{MAPPING_SELECT}
                 WHERE m.match_mode = 'contains' AND m.provider_pattern != ''
                   AND instr(?, m.provider_pattern) > 0
                 ORDER BY length(m.provider_pattern) DESC, m.provider_pattern
                 LIMIT 1"
            )))
            .bind(normalized)
            .fetch_optional(&mut *conn)
            .await?
        }
    };
    row.as_ref().map(mapping).transpose()
}

/// An invoice or ledger row whose category provider rules may set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryCandidate {
    pub id: Uuid,
    /// Texts to match, most specific first.
    pub texts: Vec<String>,
    pub category_id: Option<Uuid>,
}

/// Invoices as candidates for provider rules, matched by provider.
pub async fn list_invoice_category_candidates(
    conn: &mut Conn,
    only_empty: bool,
) -> Res<Vec<CategoryCandidate>> {
    let rows = sqlx::query(
        "SELECT id, provider, category_id FROM invoices WHERE ? = 0 OR category_id IS NULL",
    )
    .bind(only_empty)
    .fetch_all(&mut *conn)
    .await?;
    rows.iter()
        .map(|r| {
            Ok(CategoryCandidate {
                id: id(r, "id")?,
                texts: vec![r.try_get("provider")?],
                category_id: opt_id(r, "category_id")?,
            })
        })
        .collect()
}

/// Ledger rows as candidates for provider rules, matched by merchant, then description.
pub async fn list_ledger_category_candidates(
    conn: &mut Conn,
    only_empty: bool,
) -> Res<Vec<CategoryCandidate>> {
    let rows = sqlx::query(
        "SELECT id, merchant, description, category_id FROM ledger_rows
         WHERE ? = 0 OR category_id IS NULL",
    )
    .bind(only_empty)
    .fetch_all(&mut *conn)
    .await?;
    rows.iter()
        .map(|r| {
            let merchant: Option<String> = r.try_get("merchant")?;
            Ok(CategoryCandidate {
                id: id(r, "id")?,
                texts: merchant
                    .into_iter()
                    .chain([r.try_get("description")?])
                    .collect(),
                category_id: opt_id(r, "category_id")?,
            })
        })
        .collect()
}

pub async fn update_invoice_category(
    conn: &mut Conn,
    id: Uuid,
    category_id: Uuid,
    now: DateTime<Utc>,
) -> Res<()> {
    set_category(conn, "invoices", id, category_id, now).await
}

pub async fn update_ledger_category(
    conn: &mut Conn,
    id: Uuid,
    category_id: Uuid,
    now: DateTime<Utc>,
) -> Res<()> {
    set_category(conn, "ledger_rows", id, category_id, now).await
}

async fn set_category(
    conn: &mut Conn,
    table: &'static str,
    id: Uuid,
    category_id: Uuid,
    now: DateTime<Utc>,
) -> Res<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE {table} SET category_id = ?, updated_at = ? WHERE id = ?"
    )))
    .bind(category_id.to_string())
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(())
}

// ======================================================================= accounts

fn account(row: &SqliteRow) -> Res<AccountDto> {
    Ok(AccountDto {
        id: id(row, "id")?,
        name: row.try_get("name")?,
        user_id: opt_id(row, "user_id")?,
        bank: row.try_get("bank")?,
        currency: row.try_get("currency")?,
        iban: row.try_get("iban")?,
        bic: row.try_get("bic")?,
        swift: row.try_get("swift")?,
        account_number: row.try_get("account_number")?,
        last_sync: parse_opt_ts("accounts.last_sync", row.try_get("last_sync")?)?,
        created_at: ts(row, "created_at")?,
        updated_at: ts(row, "updated_at")?,
    })
}

pub async fn list_accounts(conn: &mut Conn) -> Res<Vec<AccountDto>> {
    let rows = sqlx::query("SELECT * FROM accounts ORDER BY name COLLATE NOCASE")
        .fetch_all(&mut *conn)
        .await?;
    rows.iter().map(account).collect()
}

pub async fn get_account(conn: &mut Conn, id: Uuid) -> Res<Option<AccountDto>> {
    let row = sqlx::query("SELECT * FROM accounts WHERE id = ?")
        .bind(id.to_string())
        .fetch_optional(&mut *conn)
        .await?;
    row.as_ref().map(account).transpose()
}

pub async fn insert_account(
    conn: &mut Conn,
    input: &AccountInput,
    now: DateTime<Utc>,
) -> Res<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO accounts (id, name, user_id, bank, currency, iban, bic, swift, account_number,
                               last_sync, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(&input.name)
    .bind(opt_str(input.user_id))
    .bind(&input.bank)
    .bind(&input.currency)
    .bind(&input.iban)
    .bind(&input.bic)
    .bind(&input.swift)
    .bind(&input.account_number)
    .bind(input.last_sync.map(fmt_ts))
    .bind(fmt_ts(now))
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

pub async fn update_account(
    conn: &mut Conn,
    id: Uuid,
    input: &AccountInput,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE accounts SET name = ?, user_id = ?, bank = ?, currency = ?, iban = ?, bic = ?,
                swift = ?, account_number = ?, last_sync = ?, updated_at = ?
         WHERE id = ?",
    )
    .bind(&input.name)
    .bind(opt_str(input.user_id))
    .bind(&input.bank)
    .bind(&input.currency)
    .bind(&input.iban)
    .bind(&input.bic)
    .bind(&input.swift)
    .bind(&input.account_number)
    .bind(input.last_sync.map(fmt_ts))
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

/// Fails with a foreign-key error while ledger rows still reference the account.
pub async fn delete_account(conn: &mut Conn, id: Uuid) -> Res<bool> {
    delete_by_id(conn, "accounts", id).await
}

// ======================================================================= credit cards

fn card(row: &SqliteRow) -> Res<CreditCardDto> {
    Ok(CreditCardDto {
        id: id(row, "id")?,
        name: row.try_get("name")?,
        user_id: opt_id(row, "user_id")?,
        account_id: opt_id(row, "account_id")?,
        provider: row.try_get("provider")?,
        last4: row.try_get("last4")?,
        valid_until: row.try_get("valid_until")?,
        physical: row.try_get("physical")?,
        created_at: ts(row, "created_at")?,
        updated_at: ts(row, "updated_at")?,
    })
}

pub async fn list_cards(conn: &mut Conn) -> Res<Vec<CreditCardDto>> {
    let rows = sqlx::query("SELECT * FROM credit_cards ORDER BY name COLLATE NOCASE")
        .fetch_all(&mut *conn)
        .await?;
    rows.iter().map(card).collect()
}

pub async fn get_card(conn: &mut Conn, id: Uuid) -> Res<Option<CreditCardDto>> {
    let row = sqlx::query("SELECT * FROM credit_cards WHERE id = ?")
        .bind(id.to_string())
        .fetch_optional(&mut *conn)
        .await?;
    row.as_ref().map(card).transpose()
}

pub async fn insert_card(
    conn: &mut Conn,
    input: &CreditCardInput,
    now: DateTime<Utc>,
) -> Res<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO credit_cards (id, name, user_id, account_id, provider, last4, valid_until,
                                   physical, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(&input.name)
    .bind(opt_str(input.user_id))
    .bind(opt_str(input.account_id))
    .bind(&input.provider)
    .bind(&input.last4)
    .bind(&input.valid_until)
    .bind(input.physical)
    .bind(fmt_ts(now))
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

pub async fn update_card(
    conn: &mut Conn,
    id: Uuid,
    input: &CreditCardInput,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE credit_cards SET name = ?, user_id = ?, account_id = ?, provider = ?, last4 = ?,
                valid_until = ?, physical = ?, updated_at = ?
         WHERE id = ?",
    )
    .bind(&input.name)
    .bind(opt_str(input.user_id))
    .bind(opt_str(input.account_id))
    .bind(&input.provider)
    .bind(&input.last4)
    .bind(&input.valid_until)
    .bind(input.physical)
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete_card(conn: &mut Conn, id: Uuid) -> Res<bool> {
    delete_by_id(conn, "credit_cards", id).await
}

// ======================================================================= budgets

const BUDGET_SELECT: &str = "SELECT b.*,
    (SELECT json_group_array(bc.category_id) FROM budget_categories bc WHERE bc.budget_id = b.id)
        AS category_ids_json
    FROM budgets b";

fn budget(row: &SqliteRow) -> Res<BudgetDto> {
    Ok(BudgetDto {
        id: id(row, "id")?,
        name: row.try_get("name")?,
        amount_cents: row.try_get("amount_cents")?,
        currency: row.try_get("currency")?,
        frequency: parse_enum(row, "frequency")?,
        user_id: opt_id(row, "user_id")?,
        category_ids: id_list(row, "category_ids_json")?,
        created_at: ts(row, "created_at")?,
        updated_at: ts(row, "updated_at")?,
    })
}

pub async fn list_budgets(conn: &mut Conn) -> Res<Vec<BudgetDto>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{BUDGET_SELECT} ORDER BY b.name COLLATE NOCASE"
    )))
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(budget).collect()
}

pub async fn get_budget(conn: &mut Conn, id: Uuid) -> Res<Option<BudgetDto>> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{BUDGET_SELECT} WHERE b.id = ?"
    )))
    .bind(id.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    row.as_ref().map(budget).transpose()
}

async fn set_budget_categories(conn: &mut Conn, id: Uuid, categories: &[Uuid]) -> Res<()> {
    sqlx::query("DELETE FROM budget_categories WHERE budget_id = ?")
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    for category in categories {
        sqlx::query(
            "INSERT OR IGNORE INTO budget_categories (budget_id, category_id) VALUES (?, ?)",
        )
        .bind(id.to_string())
        .bind(category.to_string())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

pub async fn insert_budget(conn: &mut Conn, input: &BudgetInput, now: DateTime<Utc>) -> Res<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO budgets (id, name, amount_cents, currency, frequency, user_id, created_at,
                              updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(&input.name)
    .bind(input.amount_cents)
    .bind(&input.currency)
    .bind(input.frequency.as_str())
    .bind(opt_str(input.user_id))
    .bind(fmt_ts(now))
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    set_budget_categories(conn, id, &input.category_ids).await?;
    Ok(id)
}

pub async fn update_budget(
    conn: &mut Conn,
    id: Uuid,
    input: &BudgetInput,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE budgets SET name = ?, amount_cents = ?, currency = ?, frequency = ?, user_id = ?,
                updated_at = ?
         WHERE id = ?",
    )
    .bind(&input.name)
    .bind(input.amount_cents)
    .bind(&input.currency)
    .bind(input.frequency.as_str())
    .bind(opt_str(input.user_id))
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    if res.rows_affected() == 0 {
        return Ok(false);
    }
    set_budget_categories(conn, id, &input.category_ids).await?;
    Ok(true)
}

pub async fn delete_budget(conn: &mut Conn, id: Uuid) -> Res<bool> {
    delete_by_id(conn, "budgets", id).await
}

/// Expenses counted by `budget` between `start` and `end` (inclusive): not excluded from
/// budgets, in the budget's currency, in its categories (any, if none) and, for a personal
/// budget, of its user.
pub async fn budget_spent(
    conn: &mut Conn,
    budget: &BudgetDto,
    start: NaiveDate,
    end: NaiveDate,
) -> Res<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(SUM(r.amount_cents), 0) FROM ledger_rows r
         WHERE r.kind = 'expense' AND r.excluded_from_budget = 0
           AND r.date BETWEEN ?1 AND ?2 AND r.currency = ?3
           AND (?4 IS NULL OR r.user_id = ?4)
           AND (NOT EXISTS (SELECT 1 FROM budget_categories WHERE budget_id = ?5)
                OR r.category_id IN (SELECT category_id FROM budget_categories WHERE budget_id = ?5))",
    )
    .bind(fmt_date(start))
    .bind(fmt_date(end))
    .bind(&budget.currency)
    .bind(opt_str(budget.user_id))
    .bind(budget.id.to_string())
    .fetch_one(&mut *conn)
    .await?)
}

// ======================================================================= invoices

const INVOICE_SELECT: &str = "SELECT i.*,
    COALESCE((SELECT SUM(l.allocated_cents) FROM invoice_ledger_links l WHERE l.invoice_id = i.id), 0)
        AS paid_cents,
    (SELECT json_group_array(f.file_id) FROM invoice_files f WHERE f.invoice_id = i.id)
        AS file_ids_json,
    (SELECT json_group_array(json_object('ledger_row_id', a.id,
                                         'allocated_cents', a.allocated_cents,
                                         'date', a.date, 'description', a.description))
     FROM (SELECT r.id, r.date, r.description, l.allocated_cents
           FROM invoice_ledger_links l JOIN ledger_rows r ON r.id = l.ledger_row_id
           WHERE l.invoice_id = i.id ORDER BY r.date, r.id) a) AS allocations_json
    FROM invoices i";

/// Reads an invoice, reporting an `unpaid` one past its due date as `overdue` (never an
/// `undefined` one).
fn invoice(row: &SqliteRow, today: NaiveDate) -> Res<InvoiceDto> {
    let due_date = date(row, "due_date")?;
    let mut status: InvoiceStatus = parse_enum(row, "status")?;
    if status == InvoiceStatus::Unpaid && due_date < today {
        status = InvoiceStatus::Overdue;
    }
    Ok(InvoiceDto {
        id: id(row, "id")?,
        provider: row.try_get("provider")?,
        reference: row.try_get("reference")?,
        description: row.try_get("description")?,
        amount_cents: row.try_get("amount_cents")?,
        paid_cents: row.try_get("paid_cents")?,
        currency: row.try_get("currency")?,
        invoice_date: date(row, "invoice_date")?,
        due_date,
        paid_at: parse_opt_ts("invoices.paid_at", row.try_get("paid_at")?)?,
        status,
        category_id: opt_id(row, "category_id")?,
        user_id: opt_id(row, "user_id")?,
        file_ids: id_list(row, "file_ids_json")?,
        allocations: serde_json::from_str(row.try_get("allocations_json")?)
            .map_err(|e| StorageError::corrupt("invoices.allocations", e))?,
        created_at: ts(row, "created_at")?,
        updated_at: ts(row, "updated_at")?,
    })
}

pub async fn get_invoice(conn: &mut Conn, id: Uuid, today: NaiveDate) -> Res<Option<InvoiceDto>> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{INVOICE_SELECT} WHERE i.id = ?"
    )))
    .bind(id.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    row.map(|r| invoice(&r, today)).transpose()
}

/// Newest invoice date first. `overdue`/`unpaid` filters use `today`.
pub async fn list_invoices(
    conn: &mut Conn,
    q: &InvoiceQuery,
    today: NaiveDate,
) -> Res<Vec<InvoiceDto>> {
    let status_clause = match q.status {
        None => "1",
        Some(InvoiceStatus::Overdue) => "i.status IN ('unpaid', 'overdue') AND i.due_date < ?1",
        Some(InvoiceStatus::Unpaid) => "i.status = 'unpaid' AND i.due_date >= ?1",
        Some(_) => "i.status = ?2",
    };
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{INVOICE_SELECT}
         WHERE {status_clause}
           AND (?3 IS NULL OR i.user_id = ?3) AND (?4 IS NULL OR i.category_id = ?4)
           AND (?5 IS NULL OR i.invoice_date >= ?5) AND (?6 IS NULL OR i.invoice_date <= ?6)
           AND (?9 IS NULL OR instr(lower(i.provider), lower(?9)) > 0)
           AND (?10 IS NULL OR i.due_date >= ?10) AND (?11 IS NULL OR i.due_date <= ?11)
           AND (?12 IS NULL OR i.amount_cents >= ?12) AND (?13 IS NULL OR i.amount_cents <= ?13)
           AND (?14 = 0 OR i.user_id IS NULL)
           AND (?15 IS NULL OR lower(trim(i.reference)) = lower(?15))
         ORDER BY i.invoice_date DESC, i.id DESC
         LIMIT ?7 OFFSET ?8"
    )))
    .bind(fmt_date(today))
    .bind(q.status.map(|s| s.as_str()))
    .bind(opt_str(q.user_id))
    .bind(opt_str(q.category_id))
    .bind(q.from.map(fmt_date))
    .bind(q.to.map(fmt_date))
    .bind(page(q.limit))
    .bind(i64::from(q.offset))
    .bind(
        q.provider
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty()),
    )
    .bind(q.due_from.map(fmt_date))
    .bind(q.due_to.map(fmt_date))
    .bind(q.min_amount_cents)
    .bind(q.max_amount_cents)
    .bind(q.shared_only)
    .bind(
        q.reference
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty()),
    )
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(|r| invoice(r, today)).collect()
}

async fn set_invoice_files(conn: &mut Conn, id: Uuid, files: &[Uuid]) -> Res<()> {
    sqlx::query("DELETE FROM invoice_files WHERE invoice_id = ?")
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    for file in files {
        sqlx::query("INSERT OR IGNORE INTO invoice_files (invoice_id, file_id) VALUES (?, ?)")
            .bind(id.to_string())
            .bind(file.to_string())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Inserts an invoice with its manual status (default `undefined`); call
/// [`recompute_invoice_status`] after linking payments.
pub async fn insert_invoice(
    conn: &mut Conn,
    input: &InvoiceInput,
    now: DateTime<Utc>,
) -> Res<Uuid> {
    let id = Uuid::now_v7();
    let status = input.status.unwrap_or(InvoiceStatus::Undefined);
    let paid_at = (status == InvoiceStatus::Paid).then(|| fmt_ts(now));
    sqlx::query(
        "INSERT INTO invoices (id, provider, reference, description, amount_cents, currency,
                               invoice_date, due_date, status, paid_at, category_id, user_id,
                               created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(&input.provider)
    .bind(&input.reference)
    .bind(&input.description)
    .bind(input.amount_cents)
    .bind(&input.currency)
    .bind(fmt_date(input.invoice_date))
    .bind(fmt_date(input.due_date))
    .bind(status.as_str())
    .bind(paid_at)
    .bind(opt_str(input.category_id))
    .bind(opt_str(input.user_id))
    .bind(fmt_ts(now))
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    set_invoice_files(conn, id, &input.file_ids).await?;
    Ok(id)
}

/// Replaces an invoice's fields. A given manual status replaces the stored one; `None`
/// keeps it. Call [`recompute_invoice_status`] afterwards.
pub async fn update_invoice(
    conn: &mut Conn,
    id: Uuid,
    input: &InvoiceInput,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE invoices SET provider = ?, reference = ?, description = ?, amount_cents = ?,
                currency = ?, invoice_date = ?, due_date = ?, category_id = ?, user_id = ?,
                status = COALESCE(?, status),
                updated_at = ?
         WHERE id = ?",
    )
    .bind(&input.provider)
    .bind(&input.reference)
    .bind(&input.description)
    .bind(input.amount_cents)
    .bind(&input.currency)
    .bind(fmt_date(input.invoice_date))
    .bind(fmt_date(input.due_date))
    .bind(opt_str(input.category_id))
    .bind(opt_str(input.user_id))
    .bind(input.status.map(InvoiceStatus::as_str))
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    if res.rows_affected() == 0 {
        return Ok(false);
    }
    set_invoice_files(conn, id, &input.file_ids).await?;
    Ok(true)
}

/// Partial change applied to each invoice of a bulk update.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvoiceBulkPatch {
    pub provider: Option<String>,
    /// `Some(None)` clears the category.
    pub category_id: Option<Option<Uuid>>,
    /// `Some(None)` makes the invoice shared.
    pub user_id: Option<Option<Uuid>>,
    pub status: Option<InvoiceStatus>,
}

/// Applies `patch` to one invoice. Call [`recompute_invoice_status`] afterwards if it sets
/// the status. Returns `false` if the invoice does not exist.
pub async fn patch_invoice(
    conn: &mut Conn,
    id: Uuid,
    patch: &InvoiceBulkPatch,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE invoices
         SET provider = COALESCE(?1, provider),
             category_id = CASE WHEN ?2 THEN ?3 ELSE category_id END,
             user_id = CASE WHEN ?4 THEN ?5 ELSE user_id END,
             status = COALESCE(?6, status),
             updated_at = ?7
         WHERE id = ?8",
    )
    .bind(&patch.provider)
    .bind(patch.category_id.is_some())
    .bind(opt_str(patch.category_id.flatten()))
    .bind(patch.user_id.is_some())
    .bind(opt_str(patch.user_id.flatten()))
    .bind(patch.status.map(InvoiceStatus::as_str))
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete_invoice(conn: &mut Conn, id: Uuid) -> Res<bool> {
    delete_by_id(conn, "invoices", id).await
}

/// Derives an invoice's stored status from its payments (cancelled invoices stay so) and
/// keeps `paid_at` in step. Without payments, a manual `unpaid` is kept and anything else
/// becomes `undefined`, except that `keep_manual_paid` decides about `paid`:
/// - `true` after editing the invoice: it was marked paid by hand and stays paid.
/// - `false` after payment links changed: its last payment is gone, so it is open again.
///
/// Returns `(old, new)` stored statuses.
pub async fn recompute_invoice_status(
    conn: &mut Conn,
    id: Uuid,
    now: DateTime<Utc>,
    keep_manual_paid: bool,
) -> Res<Option<(InvoiceStatus, InvoiceStatus)>> {
    let Some(row) = sqlx::query(
        "SELECT i.status, i.amount_cents, i.paid_at,
                COALESCE((SELECT SUM(allocated_cents) FROM invoice_ledger_links
                          WHERE invoice_id = i.id), 0) AS paid
         FROM invoices i WHERE i.id = ?",
    )
    .bind(id.to_string())
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    let old: InvoiceStatus = parse_enum(&row, "status")?;
    let amount: i64 = row.try_get("amount_cents")?;
    let paid: i64 = row.try_get("paid")?;
    let new = if old == InvoiceStatus::Cancelled {
        InvoiceStatus::Cancelled
    } else if paid > 0 && paid >= amount {
        InvoiceStatus::Paid
    } else if paid > 0 {
        InvoiceStatus::PartiallyPaid
    } else if keep_manual_paid && old == InvoiceStatus::Paid {
        InvoiceStatus::Paid
    } else if matches!(old, InvoiceStatus::Unpaid | InvoiceStatus::Overdue) {
        InvoiceStatus::Unpaid
    } else {
        InvoiceStatus::Undefined
    };
    let paid_at: Option<String> = row.try_get("paid_at")?;
    let new_paid_at = match (new, paid_at) {
        (InvoiceStatus::Paid, Some(existing)) => Some(existing),
        (InvoiceStatus::Paid, None) => Some(fmt_ts(now)),
        _ => None,
    };
    sqlx::query("UPDATE invoices SET status = ?, paid_at = ?, updated_at = ? WHERE id = ?")
        .bind(new.as_str())
        .bind(new_paid_at)
        .bind(fmt_ts(now))
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(Some((old, new)))
}

// ======================================================================= ledger

const LEDGER_SELECT: &str = "SELECT r.*,
    COALESCE((SELECT SUM(l.allocated_cents) FROM invoice_ledger_links l WHERE l.ledger_row_id = r.id), 0)
        AS allocated_cents,
    (SELECT json_group_array(l.invoice_id) FROM invoice_ledger_links l WHERE l.ledger_row_id = r.id)
        AS linked_invoice_ids_json
    FROM ledger_rows r";

fn ledger(row: &SqliteRow) -> Res<LedgerRowDto> {
    Ok(LedgerRowDto {
        id: id(row, "id")?,
        kind: parse_enum(row, "kind")?,
        amount_cents: row.try_get("amount_cents")?,
        allocated_cents: row.try_get("allocated_cents")?,
        currency: row.try_get("currency")?,
        date: date(row, "date")?,
        description: row.try_get("description")?,
        merchant: row.try_get("merchant")?,
        notes: row.try_get("notes")?,
        account_id: id(row, "account_id")?,
        credit_card_id: opt_id(row, "credit_card_id")?,
        category_id: opt_id(row, "category_id")?,
        user_id: opt_id(row, "user_id")?,
        external_fingerprint: row.try_get("external_fingerprint")?,
        excluded_from_budget: row.try_get("excluded_from_budget")?,
        linked_invoice_ids: id_list(row, "linked_invoice_ids_json")?,
        created_at: ts(row, "created_at")?,
        updated_at: ts(row, "updated_at")?,
    })
}

pub async fn get_ledger_row(conn: &mut Conn, id: Uuid) -> Res<Option<LedgerRowDto>> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{LEDGER_SELECT} WHERE r.id = ?"
    )))
    .bind(id.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    row.as_ref().map(ledger).transpose()
}

pub async fn find_ledger_by_fingerprint(
    conn: &mut Conn,
    account_id: Uuid,
    fingerprint: &str,
) -> Res<Option<LedgerRowDto>> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{LEDGER_SELECT} WHERE r.account_id = ? AND r.external_fingerprint = ?"
    )))
    .bind(account_id.to_string())
    .bind(fingerprint)
    .fetch_optional(&mut *conn)
    .await?;
    row.as_ref().map(ledger).transpose()
}

/// Newest date first.
pub async fn list_ledger(conn: &mut Conn, q: &LedgerQuery) -> Res<Vec<LedgerRowDto>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{LEDGER_SELECT}
         WHERE (?1 IS NULL OR r.kind = ?1) AND (?2 IS NULL OR r.account_id = ?2)
           AND (?3 IS NULL OR r.category_id = ?3) AND (?4 IS NULL OR r.user_id = ?4)
           AND (?5 IS NULL OR r.date >= ?5) AND (?6 IS NULL OR r.date <= ?6)
           AND (?9 IS NULL OR r.credit_card_id = ?9)
           AND (?10 = 0 OR r.user_id IS NULL)
           AND (?11 IS NULL OR instr(lower(r.description || ' ' || COALESCE(r.merchant, '')),
                                     lower(?11)) > 0)
         ORDER BY r.date DESC, r.id DESC
         LIMIT ?7 OFFSET ?8"
    )))
    .bind(q.kind.map(|k| k.as_str()))
    .bind(opt_str(q.account_id))
    .bind(opt_str(q.category_id))
    .bind(opt_str(q.user_id))
    .bind(q.from.map(fmt_date))
    .bind(q.to.map(fmt_date))
    .bind(page(q.limit))
    .bind(i64::from(q.offset))
    .bind(opt_str(q.credit_card_id))
    .bind(q.shared_only)
    .bind(q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(ledger).collect()
}

pub async fn insert_ledger_row(
    conn: &mut Conn,
    input: &LedgerRowInput,
    now: DateTime<Utc>,
) -> Res<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO ledger_rows (id, kind, amount_cents, currency, date, description, merchant,
                                  notes, account_id, credit_card_id, category_id, user_id,
                                  external_fingerprint, excluded_from_budget, created_at,
                                  updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(input.kind.as_str())
    .bind(input.amount_cents)
    .bind(&input.currency)
    .bind(fmt_date(input.date))
    .bind(&input.description)
    .bind(&input.merchant)
    .bind(&input.notes)
    .bind(input.account_id.to_string())
    .bind(opt_str(input.credit_card_id))
    .bind(opt_str(input.category_id))
    .bind(opt_str(input.user_id))
    .bind(&input.external_fingerprint)
    .bind(input.excluded_from_budget)
    .bind(fmt_ts(now))
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

pub async fn update_ledger_row(
    conn: &mut Conn,
    id: Uuid,
    input: &LedgerRowInput,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE ledger_rows SET kind = ?, amount_cents = ?, currency = ?, date = ?,
                description = ?, merchant = ?, notes = ?, account_id = ?, credit_card_id = ?,
                category_id = ?, user_id = ?, external_fingerprint = ?, excluded_from_budget = ?,
                updated_at = ?
         WHERE id = ?",
    )
    .bind(input.kind.as_str())
    .bind(input.amount_cents)
    .bind(&input.currency)
    .bind(fmt_date(input.date))
    .bind(&input.description)
    .bind(&input.merchant)
    .bind(&input.notes)
    .bind(input.account_id.to_string())
    .bind(opt_str(input.credit_card_id))
    .bind(opt_str(input.category_id))
    .bind(opt_str(input.user_id))
    .bind(&input.external_fingerprint)
    .bind(input.excluded_from_budget)
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

/// Fields to change on several ledger rows; `None` leaves a field as it is.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LedgerBulkPatch {
    pub kind: Option<LedgerKind>,
    /// `Some(None)` clears the category.
    pub category_id: Option<Option<Uuid>>,
    /// `Some(None)` makes the row shared.
    pub user_id: Option<Option<Uuid>>,
    pub account_id: Option<Uuid>,
    /// `Some(None)` clears the card.
    pub credit_card_id: Option<Option<Uuid>>,
    pub excluded_from_budget: Option<bool>,
}

/// Applies `patch` to one ledger row. Returns `false` if the row does not exist.
pub async fn patch_ledger_row(
    conn: &mut Conn,
    id: Uuid,
    patch: &LedgerBulkPatch,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE ledger_rows
         SET kind = COALESCE(?1, kind),
             category_id = CASE WHEN ?2 THEN ?3 ELSE category_id END,
             user_id = CASE WHEN ?4 THEN ?5 ELSE user_id END,
             account_id = COALESCE(?6, account_id),
             credit_card_id = CASE WHEN ?7 THEN ?8 ELSE credit_card_id END,
             excluded_from_budget = COALESCE(?9, excluded_from_budget),
             updated_at = ?10
         WHERE id = ?11",
    )
    .bind(patch.kind.map(LedgerKind::as_str))
    .bind(patch.category_id.is_some())
    .bind(opt_str(patch.category_id.flatten()))
    .bind(patch.user_id.is_some())
    .bind(opt_str(patch.user_id.flatten()))
    .bind(opt_str(patch.account_id))
    .bind(patch.credit_card_id.is_some())
    .bind(opt_str(patch.credit_card_id.flatten()))
    .bind(patch.excluded_from_budget)
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete_ledger_row(conn: &mut Conn, id: Uuid) -> Res<bool> {
    delete_by_id(conn, "ledger_rows", id).await
}

// ======================================================================= reconciliation

/// Links (or re-allocates) an invoice and a ledger row.
pub async fn upsert_link(
    conn: &mut Conn,
    invoice_id: Uuid,
    ledger_row_id: Uuid,
    allocated_cents: i64,
    now: DateTime<Utc>,
) -> Res<()> {
    sqlx::query(
        "INSERT INTO invoice_ledger_links (invoice_id, ledger_row_id, allocated_cents, created_at)
         VALUES (?, ?, ?, ?)
         ON CONFLICT (invoice_id, ledger_row_id) DO UPDATE SET allocated_cents = excluded.allocated_cents",
    )
    .bind(invoice_id.to_string())
    .bind(ledger_row_id.to_string())
    .bind(allocated_cents)
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn delete_link(conn: &mut Conn, invoice_id: Uuid, ledger_row_id: Uuid) -> Res<bool> {
    let res =
        sqlx::query("DELETE FROM invoice_ledger_links WHERE invoice_id = ? AND ledger_row_id = ?")
            .bind(invoice_id.to_string())
            .bind(ledger_row_id.to_string())
            .execute(&mut *conn)
            .await?;
    Ok(res.rows_affected() > 0)
}

// ======================================================================= summary

/// `(income, expense)` cents with `date` in `[start, end]`.
/// Whose rows a summary covers: everyone, one user, or only shared (unassigned) rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Owner {
    pub user_id: Option<Uuid>,
    pub shared_only: bool,
}

impl Owner {
    /// Whether a row assigned to `user_id` belongs to this owner filter.
    pub fn includes(&self, user_id: Option<Uuid>) -> bool {
        (self.user_id.is_none() || self.user_id == user_id)
            && (!self.shared_only || user_id.is_none())
    }
}

pub async fn ledger_totals(
    conn: &mut Conn,
    start: NaiveDate,
    end: NaiveDate,
    owner: Owner,
) -> Res<(i64, i64)> {
    let row = sqlx::query(
        "SELECT COALESCE(SUM(CASE WHEN kind = 'income' THEN amount_cents END), 0) AS income,
                COALESCE(SUM(CASE WHEN kind = 'expense' THEN amount_cents END), 0) AS expense
         FROM ledger_rows WHERE date BETWEEN ?1 AND ?2
           AND (?3 IS NULL OR user_id = ?3) AND (?4 = 0 OR user_id IS NULL)",
    )
    .bind(fmt_date(start))
    .bind(fmt_date(end))
    .bind(opt_str(owner.user_id))
    .bind(owner.shared_only)
    .fetch_one(&mut *conn)
    .await?;
    Ok((row.try_get("income")?, row.try_get("expense")?))
}

/// `(open count, outstanding cents, overdue count)` over undefined, unpaid and partially
/// paid invoices; only `unpaid` ones past due count as overdue.
pub async fn open_invoice_stats(
    conn: &mut Conn,
    today: NaiveDate,
    owner: Owner,
) -> Res<(i64, i64, i64)> {
    let row = sqlx::query(
        "SELECT COUNT(*) AS open_count,
                COALESCE(SUM(MAX(i.amount_cents - COALESCE(
                    (SELECT SUM(allocated_cents) FROM invoice_ledger_links l
                     WHERE l.invoice_id = i.id), 0), 0)), 0) AS outstanding,
                COALESCE(SUM(CASE WHEN i.status IN ('unpaid', 'overdue') AND i.due_date < ?1
                             THEN 1 ELSE 0 END), 0) AS overdue_count
         FROM invoices i WHERE i.status IN ('undefined', 'unpaid', 'partially_paid', 'overdue')
           AND (?2 IS NULL OR i.user_id = ?2) AND (?3 = 0 OR i.user_id IS NULL)",
    )
    .bind(fmt_date(today))
    .bind(opt_str(owner.user_id))
    .bind(owner.shared_only)
    .fetch_one(&mut *conn)
    .await?;
    Ok((
        row.try_get("open_count")?,
        row.try_get("outstanding")?,
        row.try_get("overdue_count")?,
    ))
}

/// Open invoices (`undefined`, `unpaid`, `partially_paid`) with `due_date` in `[today, end]`
/// (inclusive), soonest due first. Nothing due from today on can be overdue.
pub async fn list_upcoming_invoices(
    conn: &mut Conn,
    today: NaiveDate,
    end: NaiveDate,
    owner: Owner,
) -> Res<Vec<InvoiceDto>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{INVOICE_SELECT}
         WHERE i.status IN ('undefined', 'unpaid', 'partially_paid')
           AND i.due_date BETWEEN ?1 AND ?2
           AND (?3 IS NULL OR i.user_id = ?3) AND (?4 = 0 OR i.user_id IS NULL)
         ORDER BY i.due_date ASC, i.id ASC"
    )))
    .bind(fmt_date(today))
    .bind(fmt_date(end))
    .bind(opt_str(owner.user_id))
    .bind(owner.shared_only)
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(|r| invoice(r, today)).collect()
}
