//! `packages` table.

use caviar_protocol::packages::{CreatePackageRequest, PackageDto, PackageListQuery};
use chrono::{DateTime, Utc};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use crate::StorageError;
use crate::time::{fmt_date, fmt_ts, parse_date, parse_opt_ts, parse_ts, parse_uuid};

type Res<T> = Result<T, StorageError>;

fn opt_id(row: &SqliteRow, col: &'static str) -> Res<Option<Uuid>> {
    let raw: Option<String> = row.try_get(col)?;
    raw.map(|r| parse_uuid(col, &r)).transpose()
}

fn package(row: &SqliteRow) -> Res<PackageDto> {
    let status: &str = row.try_get("status")?;
    let expected: Option<String> = row.try_get("expected_delivery")?;
    Ok(PackageDto {
        id: parse_uuid("packages.id", row.try_get("id")?)?,
        description: row.try_get("description")?,
        provider: row.try_get("provider")?,
        tracking_id: row.try_get("tracking_id")?,
        url: row.try_get("url")?,
        status: status
            .parse()
            .map_err(|e| StorageError::corrupt("packages.status", e))?,
        invoice_id: opt_id(row, "invoice_id")?,
        user_id: opt_id(row, "user_id")?,
        expected_delivery: expected
            .map(|d| parse_date("packages.expected_delivery", &d))
            .transpose()?,
        delivered_at: parse_opt_ts("packages.delivered_at", row.try_get("delivered_at")?)?,
        notes: row.try_get("notes")?,
        created_at: parse_ts("packages.created_at", row.try_get("created_at")?)?,
        updated_at: parse_ts("packages.updated_at", row.try_get("updated_at")?)?,
    })
}

pub async fn get(conn: &mut SqliteConnection, id: Uuid) -> Res<Option<PackageDto>> {
    let row = sqlx::query("SELECT * FROM packages WHERE id = ?")
        .bind(id.to_string())
        .fetch_optional(&mut *conn)
        .await?;
    row.as_ref().map(package).transpose()
}

/// Most recently updated first.
pub async fn list(conn: &mut SqliteConnection, q: &PackageListQuery) -> Res<Vec<PackageDto>> {
    let rows = sqlx::query(
        "SELECT * FROM packages
         WHERE (?1 IS NULL OR status = ?1)
           AND (?2 = 0 OR status NOT IN ('delivered', 'cancelled'))
           AND (?3 IS NULL OR user_id = ?3) AND (?4 IS NULL OR invoice_id = ?4)
           AND (?5 IS NULL OR lower(provider) = lower(?5))
           AND (?6 IS NULL OR tracking_id = ?6)
           AND (?9 = 0 OR user_id IS NULL)
           AND (?10 IS NULL OR instr(lower(description || ' ' || provider || ' ' ||
                                           COALESCE(tracking_id, '')), lower(?10)) > 0)
         ORDER BY updated_at DESC, id DESC
         LIMIT ?7 OFFSET ?8",
    )
    .bind(q.status.map(|s| s.as_str()))
    .bind(q.active_only)
    .bind(q.user_id.map(|id| id.to_string()))
    .bind(q.invoice_id.map(|id| id.to_string()))
    .bind(q.provider.as_deref())
    .bind(q.tracking_id.as_deref())
    .bind(i64::from(q.limit.unwrap_or(100).clamp(1, 1000)))
    .bind(i64::from(q.offset))
    .bind(q.shared_only)
    .bind(q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .fetch_all(&mut *conn)
    .await?;
    rows.iter().map(package).collect()
}

pub async fn insert(
    conn: &mut SqliteConnection,
    input: &CreatePackageRequest,
    now: DateTime<Utc>,
) -> Res<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO packages (id, description, provider, tracking_id, url, status, invoice_id,
                               user_id, expected_delivery, delivered_at, notes, created_at,
                               updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(&input.description)
    .bind(&input.provider)
    .bind(&input.tracking_id)
    .bind(&input.url)
    .bind(input.status.as_str())
    .bind(input.invoice_id.map(|id| id.to_string()))
    .bind(input.user_id.map(|id| id.to_string()))
    .bind(input.expected_delivery.map(fmt_date))
    .bind(input.delivered_at.map(fmt_ts))
    .bind(&input.notes)
    .bind(fmt_ts(now))
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

pub async fn update(
    conn: &mut SqliteConnection,
    id: Uuid,
    input: &CreatePackageRequest,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE packages SET description = ?, provider = ?, tracking_id = ?, url = ?, status = ?,
                invoice_id = ?, user_id = ?, expected_delivery = ?, delivered_at = ?, notes = ?,
                updated_at = ?
         WHERE id = ?",
    )
    .bind(&input.description)
    .bind(&input.provider)
    .bind(&input.tracking_id)
    .bind(&input.url)
    .bind(input.status.as_str())
    .bind(input.invoice_id.map(|id| id.to_string()))
    .bind(input.user_id.map(|id| id.to_string()))
    .bind(input.expected_delivery.map(fmt_date))
    .bind(input.delivered_at.map(fmt_ts))
    .bind(&input.notes)
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete(conn: &mut SqliteConnection, id: Uuid) -> Res<bool> {
    let res = sqlx::query("DELETE FROM packages WHERE id = ?")
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected() > 0)
}
