//! Ticket/Events domain service: real-world events (concerts, trips, …) and their tickets,
//! with transactional `tickets.*` events.

use std::sync::Arc;

use caviar_protocol::tickets::*;
use caviar_storage::tickets::{self as db, Reference};
use caviar_storage::{SqlitePool, time};
use sqlx::{Sqlite, SqliteConnection, Transaction};
use uuid::Uuid;

use crate::config::ConfigStore;
use crate::domain::{DomainError, MutationCtx, commit_with_events, entity_event};
use crate::event_bus::EventDispatcher;
use crate::node::EmittedEvent;
use crate::packages::{blank_to_none, is_web_url};
use crate::sse::SseHub;

pub const DOMAIN: &str = "tickets";

type Res<T> = Result<T, DomainError>;

const EVENT: DomainError = DomainError::NotFound("event");
const TICKET: DomainError = DomainError::NotFound("ticket");

fn invalid<T>(message: impl Into<String>) -> Res<T> {
    Err(DomainError::Invalid(message.into()))
}

/// A strict 24 h `HH:MM` time, so times compare and sort as text.
fn clean_time(raw: Option<String>, field: &str) -> Res<Option<String>> {
    let Some(time) = blank_to_none(raw) else {
        return Ok(None);
    };
    let valid = time.len() == 5 && chrono::NaiveTime::parse_from_str(&time, "%H:%M").is_ok();
    if !valid {
        return invalid(format!("{field} must be a 24-hour time (HH:MM)"));
    }
    Ok(Some(time))
}

fn clean_url(raw: Option<String>) -> Res<Option<String>> {
    let url = blank_to_none(raw);
    match &url {
        Some(u) if !is_web_url(u) => invalid("url must be an http:// or https:// address"),
        _ => Ok(url),
    }
}

/// Checks the field the kind needs and drops those of the other kinds.
fn clean_ticket(input: EventTicketInput) -> Res<EventTicketInput> {
    let mut ticket = EventTicketInput {
        kind: input.kind,
        label: input.label.trim().to_owned(),
        seat: blank_to_none(input.seat),
        file_id: None,
        qr_content: None,
        url: None,
    };
    match input.kind {
        TicketKind::File => {
            ticket.file_id = input.file_id;
            if ticket.file_id.is_none() {
                return invalid("a file ticket needs a file_id");
            }
        }
        TicketKind::Qr => {
            ticket.qr_content = blank_to_none(input.qr_content);
            if ticket.qr_content.is_none() {
                return invalid("a qr ticket needs qr_content");
            }
        }
        TicketKind::Link => {
            ticket.url = clean_url(input.url)?;
            if ticket.url.is_none() {
                return invalid("a link ticket needs a url");
            }
        }
    }
    Ok(ticket)
}

fn clean_event(input: CreateTicketEventRequest) -> Res<CreateTicketEventRequest> {
    let title = input.title.trim().to_owned();
    if title.is_empty() {
        return invalid("title must not be empty");
    }
    let start_time = clean_time(input.start_time, "start_time")?;
    let end_time = clean_time(input.end_time, "end_time")?;
    let last_day = input.end_date.unwrap_or(input.event_date);
    if last_day < input.event_date {
        return invalid("end_date must not be before event_date");
    }
    if last_day == input.event_date
        && let (Some(start), Some(end)) = (&start_time, &end_time)
        && end < start
    {
        return invalid("end_time must not be before start_time");
    }
    Ok(CreateTicketEventRequest {
        title,
        start_time,
        end_time,
        location: blank_to_none(input.location),
        url: clean_url(input.url)?,
        notes: blank_to_none(input.notes),
        tickets: input
            .tickets
            .into_iter()
            .map(clean_ticket)
            .collect::<Res<_>>()?,
        ..input
    })
}

async fn check_reference(
    conn: &mut SqliteConnection,
    reference: Reference,
    field: &str,
    id: Option<Uuid>,
) -> Res<()> {
    match id {
        Some(id) if !db::reference_exists(conn, reference, id).await? => {
            invalid(format!("{field} `{id}` does not exist"))
        }
        _ => Ok(()),
    }
}

async fn check_references(
    conn: &mut SqliteConnection,
    input: &CreateTicketEventRequest,
) -> Res<()> {
    check_reference(conn, Reference::User, "user_id", input.user_id).await?;
    check_reference(conn, Reference::Invoice, "invoice_id", input.invoice_id).await?;
    for ticket in &input.tickets {
        check_reference(conn, Reference::File, "file_id", ticket.file_id).await?;
    }
    Ok(())
}

pub struct TicketService {
    pool: SqlitePool,
    config: Arc<ConfigStore>,
    dispatcher: EventDispatcher,
    sse: SseHub,
}

impl TicketService {
    pub fn new(
        pool: SqlitePool,
        config: Arc<ConfigStore>,
        dispatcher: EventDispatcher,
        sse: SseHub,
    ) -> Self {
        Self {
            pool,
            config,
            dispatcher,
            sse,
        }
    }

    async fn finish(
        &self,
        tx: Transaction<'static, Sqlite>,
        ctx: &MutationCtx,
        events: &[EmittedEvent],
    ) -> Res<()> {
        commit_with_events(tx, &self.dispatcher, &self.sse, DOMAIN, ctx, events).await
    }

    /// `upcoming_only` compares with today in the configured timezone.
    pub async fn find(&self, q: &TicketEventListQuery) -> Res<Vec<TicketEventDto>> {
        let today = self.config.today().await;
        Ok(db::list(&mut *self.pool.acquire().await?, q, today).await?)
    }

    pub async fn get(&self, id: Uuid) -> Res<TicketEventDto> {
        db::get(&mut *self.pool.acquire().await?, id)
            .await?
            .ok_or(EVENT)
    }

    pub async fn create(
        &self,
        input: CreateTicketEventRequest,
        ctx: &MutationCtx,
    ) -> Res<TicketEventDto> {
        let input = clean_event(input)?;
        let now = time::now();
        let mut tx = caviar_storage::begin_write(&self.pool).await?;
        check_references(&mut tx, &input).await?;
        let id = db::insert_event(&mut tx, &input, now).await?;
        db::replace_tickets(&mut tx, id, &input.tickets, now).await?;
        let dto = db::get(&mut tx, id).await?.ok_or(EVENT)?;
        let mut events = vec![entity_event("tickets.event.created", &dto)];
        if dto.status == TicketEventStatus::Cancelled {
            events.push(entity_event("tickets.event.cancelled", &dto));
        }
        self.finish(tx, ctx, &events).await?;
        Ok(dto)
    }

    /// Replaces every field and the ticket list.
    pub async fn update(
        &self,
        id: Uuid,
        input: UpdateTicketEventRequest,
        ctx: &MutationCtx,
    ) -> Res<TicketEventDto> {
        self.apply(id, ctx, true, |_| Ok(input)).await
    }

    /// Changes the event's own fields to `edit(current)`. Its tickets are left alone,
    /// whatever the returned request lists.
    pub async fn patch(
        &self,
        id: Uuid,
        edit: impl FnOnce(TicketEventDto) -> Res<UpdateTicketEventRequest>,
        ctx: &MutationCtx,
    ) -> Res<TicketEventDto> {
        self.apply(id, ctx, false, |current| {
            let mut input = edit(current)?;
            input.tickets.clear();
            Ok(input)
        })
        .await
    }

    pub async fn update_status(
        &self,
        id: Uuid,
        status: TicketEventStatus,
        ctx: &MutationCtx,
    ) -> Res<TicketEventDto> {
        let edit = |current: TicketEventDto| {
            Ok(UpdateTicketEventRequest {
                status,
                ..current.into()
            })
        };
        self.patch(id, edit, ctx).await
    }

    /// Writes `edit(current)` and emits `updated` (plus `cancelled` when the event just
    /// became cancelled).
    async fn apply(
        &self,
        id: Uuid,
        ctx: &MutationCtx,
        replace_tickets: bool,
        edit: impl FnOnce(TicketEventDto) -> Res<UpdateTicketEventRequest>,
    ) -> Res<TicketEventDto> {
        let now = time::now();
        let mut tx = caviar_storage::begin_write(&self.pool).await?;
        let current = db::get(&mut tx, id).await?.ok_or(EVENT)?;
        let was_cancelled = current.status == TicketEventStatus::Cancelled;
        let input = clean_event(edit(current)?)?;
        check_references(&mut tx, &input).await?;
        db::update_event(&mut tx, id, &input, now).await?;
        if replace_tickets {
            db::replace_tickets(&mut tx, id, &input.tickets, now).await?;
        }
        let dto = db::get(&mut tx, id).await?.ok_or(EVENT)?;
        let mut events = vec![entity_event("tickets.event.updated", &dto)];
        if dto.status == TicketEventStatus::Cancelled && !was_cancelled {
            events.push(entity_event("tickets.event.cancelled", &dto));
        }
        self.finish(tx, ctx, &events).await?;
        Ok(dto)
    }

    /// Deletes the event with its tickets; stored files stay.
    pub async fn delete(&self, id: Uuid, ctx: &MutationCtx) -> Res<()> {
        let mut tx = caviar_storage::begin_write(&self.pool).await?;
        if !db::delete_event(&mut tx, id).await? {
            return Err(EVENT);
        }
        self.finish(tx, ctx, &[]).await
    }

    pub async fn add_ticket(
        &self,
        event_id: Uuid,
        input: EventTicketInput,
        ctx: &MutationCtx,
    ) -> Res<EventTicketDto> {
        let mut tx = caviar_storage::begin_write(&self.pool).await?;
        let event = db::get(&mut tx, event_id).await?.ok_or(EVENT)?;
        let input = clean_ticket(input)?;
        check_reference(&mut tx, Reference::File, "file_id", input.file_id).await?;
        let id = db::insert_ticket(&mut tx, event_id, &input, time::now()).await?;
        let dto = db::get_ticket(&mut tx, event_id, id).await?.ok_or(TICKET)?;
        let payload = serde_json::json!({
            "event_id": event_id,
            "event_title": event.title,
            "ticket": &dto,
        });
        let added = entity_event("tickets.ticket.added", &payload);
        self.finish(tx, ctx, &[added]).await?;
        Ok(dto)
    }

    pub async fn update_ticket(
        &self,
        event_id: Uuid,
        ticket_id: Uuid,
        input: EventTicketInput,
        ctx: &MutationCtx,
    ) -> Res<EventTicketDto> {
        let mut tx = caviar_storage::begin_write(&self.pool).await?;
        if db::get_ticket(&mut tx, event_id, ticket_id)
            .await?
            .is_none()
        {
            return Err(TICKET);
        }
        let input = clean_ticket(input)?;
        check_reference(&mut tx, Reference::File, "file_id", input.file_id).await?;
        db::update_ticket(&mut tx, event_id, ticket_id, &input, time::now()).await?;
        let dto = db::get_ticket(&mut tx, event_id, ticket_id)
            .await?
            .ok_or(TICKET)?;
        self.finish(tx, ctx, &[]).await?;
        Ok(dto)
    }

    pub async fn delete_ticket(
        &self,
        event_id: Uuid,
        ticket_id: Uuid,
        ctx: &MutationCtx,
    ) -> Res<()> {
        let mut tx = caviar_storage::begin_write(&self.pool).await?;
        if !db::delete_ticket(&mut tx, event_id, ticket_id).await? {
            return Err(TICKET);
        }
        self.finish(tx, ctx, &[]).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn event(extra: Value) -> Res<CreateTicketEventRequest> {
        let mut body = json!({ "title": " Gig ", "event_date": "2099-05-02" });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        clean_event(serde_json::from_value(body).unwrap())
    }

    fn ticket(body: Value) -> Res<EventTicketInput> {
        clean_ticket(serde_json::from_value(body).unwrap())
    }

    #[test]
    fn times_are_strict() {
        let clean = |raw: &str| clean_time(Some(raw.into()), "start_time");
        for ok in ["19:30", "00:00", "23:59", " 08:05 "] {
            assert_eq!(clean(ok).unwrap().as_deref(), Some(ok.trim()));
        }
        assert_eq!(clean("  ").unwrap(), None);
        for bad in [
            "25:00", "24:00", "12:60", "9:30", "abc", "19-30", "+9:30", "19:30:00",
        ] {
            assert!(clean(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn events_are_validated() {
        let ok = event(json!({ "location": " ", "url": "https://gig.example" })).unwrap();
        assert_eq!((ok.title.as_str(), ok.location), ("Gig", None));
        for good in [
            json!({ "start_time": "21:00", "end_time": "21:00" }),
            json!({ "start_time": "21:00", "end_time": "02:00", "end_date": "2099-05-03" }),
        ] {
            assert!(event(good.clone()).is_ok(), "{good}");
        }
        for bad in [
            json!({ "title": " " }),
            json!({ "end_date": "2099-05-01" }),
            json!({ "start_time": "21:00", "end_time": "20:00" }),
            json!({ "start_time": "21:00", "end_time": "20:00", "end_date": "2099-05-02" }),
            json!({ "url": "javascript:alert(1)" }),
            json!({ "tickets": [{ "kind": "qr" }] }),
        ] {
            assert!(event(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn tickets_need_the_field_of_their_kind() {
        let id = Uuid::now_v7();
        let all = |kind: &str| {
            ticket(json!({ "kind": kind, "file_id": id, "qr_content": " abc ",
                           "url": "https://t.example" }))
            .unwrap()
        };
        let fields = |t: EventTicketInput| (t.file_id, t.qr_content, t.url);
        assert_eq!(fields(all("file")), (Some(id), None, None));
        assert_eq!(fields(all("qr")), (None, Some("abc".into()), None));
        assert_eq!(
            fields(all("link")),
            (None, None, Some("https://t.example".into()))
        );
        for bad in [
            json!({ "kind": "file", "qr_content": "x" }),
            json!({ "kind": "qr", "qr_content": "  " }),
            json!({ "kind": "link" }),
            json!({ "kind": "link", "url": "javascript:alert(1)" }),
        ] {
            assert!(ticket(bad.clone()).is_err(), "{bad}");
        }
    }
}
