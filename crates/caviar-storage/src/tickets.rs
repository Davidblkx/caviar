//! `ticket_events` and `event_tickets` tables.

use std::collections::HashMap;

use caviar_protocol::tickets::{
    CreateTicketEventRequest, EventTicketDto, EventTicketInput, TicketEventDto,
    TicketEventListQuery,
};
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::sqlite::SqliteRow;
use sqlx::{AssertSqlSafe, Row, SqliteConnection};
use uuid::Uuid;

use crate::StorageError;
use crate::time::{fmt_date, fmt_ts, parse_date, parse_ts, parse_uuid};

type Res<T> = Result<T, StorageError>;

/// Tickets with the metadata of their stored file.
const SELECT_TICKETS: &str =
    "SELECT t.*, f.original_filename AS file_name, f.mime_type AS file_mime_type
     FROM event_tickets t LEFT JOIN stored_files f ON f.id = t.file_id";

fn opt_id(row: &SqliteRow, col: &'static str) -> Res<Option<Uuid>> {
    let raw: Option<String> = row.try_get(col)?;
    raw.map(|r| parse_uuid(col, &r)).transpose()
}

fn parsed<T: std::str::FromStr<Err = String>>(
    row: &SqliteRow,
    col: &str,
    name: &'static str,
) -> Res<T> {
    let raw: &str = row.try_get(col)?;
    raw.parse().map_err(|e| StorageError::corrupt(name, e))
}

fn ticket(row: &SqliteRow) -> Res<EventTicketDto> {
    Ok(EventTicketDto {
        id: parse_uuid("event_tickets.id", row.try_get("id")?)?,
        event_id: parse_uuid("event_tickets.event_id", row.try_get("event_id")?)?,
        kind: parsed(row, "kind", "event_tickets.kind")?,
        label: row.try_get("label")?,
        seat: row.try_get("seat")?,
        file_id: opt_id(row, "file_id")?,
        file_name: row.try_get("file_name")?,
        file_mime_type: row.try_get("file_mime_type")?,
        qr_content: row.try_get("qr_content")?,
        url: row.try_get("url")?,
        position: row.try_get("position")?,
        created_at: parse_ts("event_tickets.created_at", row.try_get("created_at")?)?,
        updated_at: parse_ts("event_tickets.updated_at", row.try_get("updated_at")?)?,
    })
}

fn event(row: &SqliteRow, tickets: &mut HashMap<Uuid, Vec<EventTicketDto>>) -> Res<TicketEventDto> {
    let id = parse_uuid("ticket_events.id", row.try_get("id")?)?;
    let end_date: Option<String> = row.try_get("end_date")?;
    Ok(TicketEventDto {
        id,
        title: row.try_get("title")?,
        category: parsed(row, "category", "ticket_events.category")?,
        status: parsed(row, "status", "ticket_events.status")?,
        event_date: parse_date("ticket_events.event_date", row.try_get("event_date")?)?,
        start_time: row.try_get("start_time")?,
        end_date: end_date
            .map(|d| parse_date("ticket_events.end_date", &d))
            .transpose()?,
        end_time: row.try_get("end_time")?,
        location: row.try_get("location")?,
        url: row.try_get("url")?,
        notes: row.try_get("notes")?,
        user_id: opt_id(row, "user_id")?,
        invoice_id: opt_id(row, "invoice_id")?,
        tickets: tickets.remove(&id).unwrap_or_default(),
        created_at: parse_ts("ticket_events.created_at", row.try_get("created_at")?)?,
        updated_at: parse_ts("ticket_events.updated_at", row.try_get("updated_at")?)?,
    })
}

/// Tickets of many events in one query, in display order.
async fn load_tickets_for_events(
    conn: &mut SqliteConnection,
    event_ids: &[String],
) -> Res<HashMap<Uuid, Vec<EventTicketDto>>> {
    let mut by_event: HashMap<Uuid, Vec<EventTicketDto>> = HashMap::new();
    if event_ids.is_empty() {
        return Ok(by_event);
    }
    let rows = sqlx::query(AssertSqlSafe(format!(
        "{SELECT_TICKETS} WHERE t.event_id IN (SELECT value FROM json_each(?))
         ORDER BY t.position, t.created_at, t.id"
    )))
    .bind(serde_json::json!(event_ids).to_string())
    .fetch_all(&mut *conn)
    .await?;
    for row in &rows {
        let ticket = ticket(row)?;
        by_event.entry(ticket.event_id).or_default().push(ticket);
    }
    Ok(by_event)
}

pub async fn get(conn: &mut SqliteConnection, id: Uuid) -> Res<Option<TicketEventDto>> {
    let id = id.to_string();
    let Some(row) = sqlx::query("SELECT * FROM ticket_events WHERE id = ?")
        .bind(&id)
        .fetch_optional(&mut *conn)
        .await?
    else {
        return Ok(None);
    };
    let mut tickets = load_tickets_for_events(conn, &[id]).await?;
    event(&row, &mut tickets).map(Some)
}

/// Latest date first; with `upcoming_only`, soonest first. Events without a start time
/// come after the timed ones of their day. `today` decides what is over.
pub async fn list(
    conn: &mut SqliteConnection,
    q: &TicketEventListQuery,
    today: NaiveDate,
) -> Res<Vec<TicketEventDto>> {
    let order = if q.upcoming_only {
        "event_date, COALESCE(start_time, '99:99'), id"
    } else {
        "event_date DESC, COALESCE(start_time, '99:99') DESC, id DESC"
    };
    let rows = sqlx::query(AssertSqlSafe(format!(
        "SELECT * FROM ticket_events
         WHERE (?1 IS NULL OR status = ?1)
           AND (?2 IS NULL OR category = ?2)
           AND (?3 = 0 OR (status = 'upcoming' AND COALESCE(end_date, event_date) >= ?4))
           AND (?5 IS NULL OR COALESCE(end_date, event_date) >= ?5)
           AND (?6 IS NULL OR event_date <= ?6)
           AND (?7 IS NULL OR user_id = ?7)
           AND (?8 = 0 OR user_id IS NULL)
           AND (?9 IS NULL OR invoice_id = ?9)
           AND (?10 IS NULL OR instr(lower(title || ' ' || COALESCE(location, '') || ' ' ||
                                           COALESCE(notes, '')), lower(?10)) > 0)
         ORDER BY {order}
         LIMIT ?11 OFFSET ?12"
    )))
    .bind(q.status.map(|s| s.as_str()))
    .bind(q.category.map(|c| c.as_str()))
    .bind(q.upcoming_only)
    .bind(fmt_date(today))
    .bind(q.from_date.map(fmt_date))
    .bind(q.to_date.map(fmt_date))
    .bind(q.user_id.map(|id| id.to_string()))
    .bind(q.shared_only)
    .bind(q.invoice_id.map(|id| id.to_string()))
    .bind(q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(i64::from(q.limit.unwrap_or(100).clamp(1, 1000)))
    .bind(i64::from(q.offset))
    .fetch_all(&mut *conn)
    .await?;
    let ids = rows
        .iter()
        .map(|row| row.try_get("id"))
        .collect::<Result<Vec<String>, _>>()?;
    let mut tickets = load_tickets_for_events(conn, &ids).await?;
    rows.iter().map(|row| event(row, &mut tickets)).collect()
}

/// Inserts the event's own fields; see [`replace_tickets`] for its tickets.
pub async fn insert_event(
    conn: &mut SqliteConnection,
    input: &CreateTicketEventRequest,
    now: DateTime<Utc>,
) -> Res<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO ticket_events (title, category, status, event_date, start_time, end_date,
                                    end_time, location, url, notes, user_id, invoice_id,
                                    updated_at, id, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&input.title)
    .bind(input.category.as_str())
    .bind(input.status.as_str())
    .bind(fmt_date(input.event_date))
    .bind(&input.start_time)
    .bind(input.end_date.map(fmt_date))
    .bind(&input.end_time)
    .bind(&input.location)
    .bind(&input.url)
    .bind(&input.notes)
    .bind(input.user_id.map(|id| id.to_string()))
    .bind(input.invoice_id.map(|id| id.to_string()))
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// Updates the event's own fields, leaving its tickets alone.
pub async fn update_event(
    conn: &mut SqliteConnection,
    id: Uuid,
    input: &CreateTicketEventRequest,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE ticket_events SET title = ?, category = ?, status = ?, event_date = ?,
                start_time = ?, end_date = ?, end_time = ?, location = ?, url = ?, notes = ?,
                user_id = ?, invoice_id = ?, updated_at = ?
         WHERE id = ?",
    )
    .bind(&input.title)
    .bind(input.category.as_str())
    .bind(input.status.as_str())
    .bind(fmt_date(input.event_date))
    .bind(&input.start_time)
    .bind(input.end_date.map(fmt_date))
    .bind(&input.end_time)
    .bind(&input.location)
    .bind(&input.url)
    .bind(&input.notes)
    .bind(input.user_id.map(|id| id.to_string()))
    .bind(input.invoice_id.map(|id| id.to_string()))
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

/// Deletes the event and, by cascade, its tickets (their stored files are kept).
pub async fn delete_event(conn: &mut SqliteConnection, id: Uuid) -> Res<bool> {
    let res = sqlx::query("DELETE FROM ticket_events WHERE id = ?")
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn replace_tickets(
    conn: &mut SqliteConnection,
    event_id: Uuid,
    tickets: &[EventTicketInput],
    now: DateTime<Utc>,
) -> Res<()> {
    sqlx::query("DELETE FROM event_tickets WHERE event_id = ?")
        .bind(event_id.to_string())
        .execute(&mut *conn)
        .await?;
    for ticket in tickets {
        insert_ticket(conn, event_id, ticket, now).await?;
    }
    Ok(())
}

pub async fn get_ticket(
    conn: &mut SqliteConnection,
    event_id: Uuid,
    ticket_id: Uuid,
) -> Res<Option<EventTicketDto>> {
    let row = sqlx::query(AssertSqlSafe(format!(
        "{SELECT_TICKETS} WHERE t.id = ? AND t.event_id = ?"
    )))
    .bind(ticket_id.to_string())
    .bind(event_id.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    row.as_ref().map(ticket).transpose()
}

/// Appends a ticket after the event's existing ones.
pub async fn insert_ticket(
    conn: &mut SqliteConnection,
    event_id: Uuid,
    input: &EventTicketInput,
    now: DateTime<Utc>,
) -> Res<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO event_tickets (id, event_id, kind, label, seat, file_id, qr_content, url,
                                    position, created_at, updated_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, COALESCE(MAX(position) + 1, 0), ?9, ?9
         FROM event_tickets WHERE event_id = ?2",
    )
    .bind(id.to_string())
    .bind(event_id.to_string())
    .bind(input.kind.as_str())
    .bind(&input.label)
    .bind(&input.seat)
    .bind(input.file_id.map(|id| id.to_string()))
    .bind(&input.qr_content)
    .bind(&input.url)
    .bind(fmt_ts(now))
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

pub async fn update_ticket(
    conn: &mut SqliteConnection,
    event_id: Uuid,
    ticket_id: Uuid,
    input: &EventTicketInput,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE event_tickets SET kind = ?, label = ?, seat = ?, file_id = ?, qr_content = ?,
                url = ?, updated_at = ?
         WHERE id = ? AND event_id = ?",
    )
    .bind(input.kind.as_str())
    .bind(&input.label)
    .bind(&input.seat)
    .bind(input.file_id.map(|id| id.to_string()))
    .bind(&input.qr_content)
    .bind(&input.url)
    .bind(fmt_ts(now))
    .bind(ticket_id.to_string())
    .bind(event_id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete_ticket(
    conn: &mut SqliteConnection,
    event_id: Uuid,
    ticket_id: Uuid,
) -> Res<bool> {
    let res = sqlx::query("DELETE FROM event_tickets WHERE id = ? AND event_id = ?")
        .bind(ticket_id.to_string())
        .bind(event_id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(res.rows_affected() > 0)
}

/// A table events and tickets point into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reference {
    User,
    Invoice,
    File,
}

pub async fn reference_exists(
    conn: &mut SqliteConnection,
    reference: Reference,
    id: Uuid,
) -> Res<bool> {
    let sql = match reference {
        Reference::User => "SELECT EXISTS (SELECT 1 FROM users WHERE id = ?)",
        Reference::Invoice => "SELECT EXISTS (SELECT 1 FROM invoices WHERE id = ?)",
        Reference::File => "SELECT EXISTS (SELECT 1 FROM stored_files WHERE id = ?)",
    };
    Ok(sqlx::query_scalar(sql)
        .bind(id.to_string())
        .fetch_one(&mut *conn)
        .await?)
}
