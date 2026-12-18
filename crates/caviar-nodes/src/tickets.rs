//! Ticket/Events nodes over [`caviar_core::tickets::TicketService`].

use async_trait::async_trait;
use caviar_core::domain::{DomainError, MutationCtx};
use caviar_core::node::{
    Node, NodeBranch, NodeCategory, NodeContext, NodeField, NodeFieldType as T, NodeOutcome,
};
use caviar_protocol::tickets::{
    CreateTicketEventRequest, EventCategory, EventTicketInput, TicketEventListQuery,
    TicketEventStatus, TicketKind, UpdateTicketEventRequest,
};
use rr_value::RRValue;

use crate::util::{
    domain_failure, emit_events_field, map, opt, opt_bool, opt_date, opt_enum, opt_i64,
    opt_nonempty, opt_str, opt_uuid, req_str, req_uuid, to_rr, try_domain, try_node,
};

const CATEGORIES: &str = "concert, festival, cinema, theater, sports, travel, conference or other";
const STATUSES: &str = "upcoming, attended or cancelled";

fn field(name: &str, value_type: T, description: &str) -> NodeField {
    NodeField::optional(name, value_type, description)
}

fn mutation(ctx: &NodeContext, input: &RRValue) -> Result<MutationCtx, String> {
    Ok(MutationCtx::node(
        opt_bool(input, "emit_events", true)? && !ctx.suppress_events(),
        &ctx.origin,
    ))
}

/// The fields of a [`TicketEventDto`](caviar_protocol::tickets::TicketEventDto).
fn event_output() -> Vec<NodeField> {
    vec![
        NodeField::required("id", T::String, "Event id"),
        NodeField::required("title", T::String, "Event title"),
        NodeField::required("category", T::String, CATEGORIES),
        NodeField::required("status", T::String, STATUSES),
        NodeField::required("event_date", T::String, "Date, or first day (YYYY-MM-DD)"),
        NodeField::optional("start_time", T::String, "Start time (HH:MM)"),
        NodeField::optional("end_date", T::String, "Last day (YYYY-MM-DD)"),
        NodeField::optional("end_time", T::String, "End time (HH:MM)"),
        NodeField::optional("location", T::String, "Venue or address"),
        NodeField::optional("url", T::String, "Event page"),
        NodeField::optional("notes", T::String, "Notes"),
        NodeField::optional("user_id", T::String, "Finance user"),
        NodeField::optional("invoice_id", T::String, "Linked invoice"),
        NodeField::required("tickets", T::Array, "Attached tickets"),
        NodeField::required("created_at", T::String, "Created at"),
        NodeField::required("updated_at", T::String, "Last updated at"),
    ]
}

/// The fields of an [`EventTicketDto`](caviar_protocol::tickets::EventTicketDto).
fn ticket_output() -> Vec<NodeField> {
    vec![
        NodeField::required("id", T::String, "Ticket id"),
        NodeField::required("event_id", T::String, "Event id"),
        NodeField::required("kind", T::String, "file, qr or link"),
        NodeField::required("label", T::String, "Ticket label"),
        NodeField::optional("seat", T::String, "Seat, section or row"),
        NodeField::optional("file_id", T::String, "Stored file id"),
        NodeField::optional("file_name", T::String, "Name of the stored file"),
        NodeField::optional("file_mime_type", T::String, "MIME type of the stored file"),
        NodeField::optional("qr_content", T::String, "Text in the QR code"),
        NodeField::optional("url", T::String, "Ticket link"),
        NodeField::required("position", T::Int, "Order within the event"),
        NodeField::required("created_at", T::String, "Created at"),
        NodeField::required("updated_at", T::String, "Last updated at"),
    ]
}

/// The inputs shared by create and update after their own leading ones.
fn detail_inputs() -> Vec<NodeField> {
    vec![
        field("start_time", T::String, "HH:MM (24h)"),
        field("end_date", T::String, "Last day, YYYY-MM-DD"),
        field("end_time", T::String, "HH:MM (24h)"),
        field("location", T::String, "Venue or address"),
        field("url", T::String, "Event page URL"),
        field("notes", T::String, "Notes"),
        field("user_id", T::String, "Finance user"),
        field("invoice_id", T::String, "Linked invoice"),
    ]
}

fn not_found_branch(key: &str) -> NodeBranch {
    NodeBranch::new("not_found", "Not found", "No event with this id")
        .with_output(vec![NodeField::required(key, T::String, "The id")])
}

fn not_found(key: &str, id: uuid::Uuid) -> NodeOutcome {
    NodeOutcome::next("not_found", map([(key, RRValue::from(id.to_string()))]))
}

/// The inline `tickets` list. Blank and null fields count as unset, since extracted data
/// usually has every key.
fn parse_tickets(input: &RRValue) -> Result<Vec<EventTicketInput>, String> {
    let items = match opt(input, "tickets") {
        None => return Ok(Vec::new()),
        Some(RRValue::Array(items)) => items,
        Some(RRValue::String(s)) if s.trim().is_empty() => return Ok(Vec::new()),
        Some(other) => {
            return Err(format!(
                "`tickets` must be a list, got {}",
                other.type_name()
            ));
        }
    };
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let mut value = serde_json::to_value(item).map_err(|e| format!("tickets[{i}]: {e}"))?;
            let Some(fields) = value.as_object_mut() else {
                return Err(format!(
                    "tickets[{i}]: must be a map, got {}",
                    item.type_name()
                ));
            };
            fields.retain(|_, v| !v.is_null() && v.as_str().is_none_or(|s| !s.trim().is_empty()));
            serde_json::from_value(value).map_err(|e| format!("tickets[{i}]: {e}"))
        })
        .collect()
}

/// Adds an event, with its tickets if there are any.
pub struct TicketsCreateEvent;

#[async_trait]
impl Node for TicketsCreateEvent {
    fn key(&self) -> &'static str {
        "tickets_create_event"
    }
    fn name(&self) -> &'static str {
        "Create event"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Tickets
    }
    fn description(&self) -> &'static str {
        "Adds a concert, trip or other event to Events, optionally with its tickets (files, \
         QR codes or links)."
    }
    fn inputs(&self) -> Vec<NodeField> {
        let mut inputs = vec![
            NodeField::required("title", T::String, "Event title"),
            NodeField::required("event_date", T::String, "YYYY-MM-DD"),
            field("category", T::String, CATEGORIES).with_default("other"),
            field("status", T::String, STATUSES).with_default("upcoming"),
        ];
        inputs.extend(detail_inputs());
        inputs.push(field(
            "tickets",
            T::Array,
            "List of { kind: file|qr|link, label?, seat?, file_id?, qr_content?, url? }",
        ));
        inputs.push(emit_events_field());
        inputs
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![NodeBranch::new("ok", "Created", "The created event").with_output(event_output())]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let mutation = try_node!(mutation(ctx, &input));
        let request = CreateTicketEventRequest {
            title: try_node!(req_str(&input, "title")).to_owned(),
            category: try_node!(opt_enum(&input, "category")).unwrap_or_default(),
            status: try_node!(opt_enum(&input, "status")).unwrap_or_default(),
            event_date: try_node!(
                opt_date(&input, "event_date")
                    .and_then(|d| d.ok_or_else(|| "`event_date` is required".to_owned()))
            ),
            start_time: opt_nonempty(&input, "start_time"),
            end_date: try_node!(opt_date(&input, "end_date")),
            end_time: opt_nonempty(&input, "end_time"),
            location: opt_nonempty(&input, "location"),
            url: opt_nonempty(&input, "url"),
            notes: opt_nonempty(&input, "notes"),
            user_id: try_node!(opt_uuid(&input, "user_id")),
            invoice_id: try_node!(opt_uuid(&input, "invoice_id")),
            tickets: try_node!(parse_tickets(&input)),
        };
        let dto = try_domain!(ctx.domain.tickets.create(request, &mutation).await);
        NodeOutcome::next("ok", to_rr(&dto))
    }
}

/// Changes some fields of an event.
pub struct TicketsUpdateEvent;

#[async_trait]
impl Node for TicketsUpdateEvent {
    fn key(&self) -> &'static str {
        "tickets_update_event"
    }
    fn name(&self) -> &'static str {
        "Update event"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Tickets
    }
    fn description(&self) -> &'static str {
        "Changes the given fields of an event; the others and its tickets are kept. Becoming \
         `cancelled` also emits tickets.event.cancelled."
    }
    fn inputs(&self) -> Vec<NodeField> {
        let mut inputs = vec![
            NodeField::required("id", T::String, "Event id"),
            field("title", T::String, "Event title"),
            field("category", T::String, CATEGORIES),
            field("status", T::String, STATUSES),
            field("event_date", T::String, "YYYY-MM-DD"),
        ];
        inputs.extend(detail_inputs());
        inputs.push(emit_events_field());
        inputs
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Updated", "The updated event").with_output(event_output()),
            not_found_branch("id"),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let mutation = try_node!(mutation(ctx, &input));
        let id = try_node!(req_uuid(&input, "id"));
        let category: Option<EventCategory> = try_node!(opt_enum(&input, "category"));
        let status: Option<TicketEventStatus> = try_node!(opt_enum(&input, "status"));
        let event_date = try_node!(opt_date(&input, "event_date"));
        // Given but blank clears these.
        let given = |key: &str| opt(&input, key).is_some();
        let end_date = try_node!(opt_date(&input, "end_date"));
        let user_id = try_node!(opt_uuid(&input, "user_id"));
        let invoice_id = try_node!(opt_uuid(&input, "invoice_id"));
        let text_or = |key: &str, current: Option<String>| match opt_str(&input, key) {
            Some(text) => Some(text.to_owned()),
            None => current,
        };
        let edit = |current: caviar_protocol::tickets::TicketEventDto| {
            Ok(UpdateTicketEventRequest {
                title: opt_nonempty(&input, "title").unwrap_or(current.title),
                category: category.unwrap_or(current.category),
                status: status.unwrap_or(current.status),
                event_date: event_date.unwrap_or(current.event_date),
                start_time: text_or("start_time", current.start_time),
                end_date: if given("end_date") {
                    end_date
                } else {
                    current.end_date
                },
                end_time: text_or("end_time", current.end_time),
                location: text_or("location", current.location),
                url: text_or("url", current.url),
                notes: text_or("notes", current.notes),
                user_id: if given("user_id") {
                    user_id
                } else {
                    current.user_id
                },
                invoice_id: if given("invoice_id") {
                    invoice_id
                } else {
                    current.invoice_id
                },
                tickets: Vec::new(),
            })
        };
        match ctx.domain.tickets.patch(id, edit, &mutation).await {
            Ok(dto) => NodeOutcome::next("ok", to_rr(&dto)),
            Err(DomainError::NotFound(_)) => not_found("id", id),
            Err(e) => domain_failure(e),
        }
    }
}

/// Attaches a ticket to an event.
pub struct TicketsAddTicket;

#[async_trait]
impl Node for TicketsAddTicket {
    fn key(&self) -> &'static str {
        "tickets_add_ticket"
    }
    fn name(&self) -> &'static str {
        "Add ticket to event"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Tickets
    }
    fn description(&self) -> &'static str {
        "Attaches a stored file, a QR code or a link to an existing event."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            NodeField::required("event_id", T::String, "Event id"),
            NodeField::required("kind", T::String, "file, qr or link"),
            field(
                "label",
                T::String,
                "Ticket label (e.g. VIP Pass, Main Gate)",
            ),
            field("seat", T::String, "Seat, section or row"),
            field(
                "file_id",
                T::String,
                "Stored file id (required when kind is file)",
            ),
            field(
                "qr_content",
                T::String,
                "Text in the QR code (required when kind is qr)",
            ),
            field("url", T::String, "Ticket link (required when kind is link)"),
            emit_events_field(),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        vec![
            NodeBranch::new("ok", "Added", "The added ticket").with_output(ticket_output()),
            not_found_branch("event_id"),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let mutation = try_node!(mutation(ctx, &input));
        let event_id = try_node!(req_uuid(&input, "event_id"));
        let kind: Option<TicketKind> = try_node!(opt_enum(&input, "kind"));
        let ticket = EventTicketInput {
            kind: try_node!(kind.ok_or("`kind` is required (file, qr or link)")),
            label: opt_nonempty(&input, "label").unwrap_or_default(),
            seat: opt_nonempty(&input, "seat"),
            file_id: try_node!(opt_uuid(&input, "file_id")),
            qr_content: opt_nonempty(&input, "qr_content"),
            url: opt_nonempty(&input, "url"),
        };
        let added = ctx
            .domain
            .tickets
            .add_ticket(event_id, ticket, &mutation)
            .await;
        match added {
            Ok(dto) => NodeOutcome::next("ok", to_rr(&dto)),
            Err(DomainError::NotFound(_)) => not_found("event_id", event_id),
            Err(e) => domain_failure(e),
        }
    }
}

/// Lists events matching filters.
pub struct TicketsFindEvents;

#[async_trait]
impl Node for TicketsFindEvents {
    fn key(&self) -> &'static str {
        "tickets_find_events"
    }
    fn name(&self) -> &'static str {
        "Find events"
    }
    fn category(&self) -> NodeCategory {
        NodeCategory::Tickets
    }
    fn description(&self) -> &'static str {
        "Lists events by text, status, category, dates, user or invoice. `upcoming_only` \
         keeps events that are not over, soonest first; otherwise the latest comes first."
    }
    fn inputs(&self) -> Vec<NodeField> {
        vec![
            field("search", T::String, "Matches title, location or notes"),
            field("status", T::String, STATUSES),
            field("category", T::String, CATEGORIES),
            field(
                "upcoming_only",
                T::Bool,
                "Only upcoming events that are not over",
            )
            .with_default(false),
            field("from_date", T::String, "On or after, YYYY-MM-DD"),
            field("to_date", T::String, "On or before, YYYY-MM-DD"),
            field("user_id", T::String, "Finance user"),
            field("invoice_id", T::String, "Linked invoice"),
            field("limit", T::Int, "Maximum results (1 to 1000)").with_default(20),
        ]
    }
    fn branches(&self, _: &RRValue) -> Vec<NodeBranch> {
        let events = || NodeField::required("events", T::Array, "Matching events");
        let count = || NodeField::required("count", T::Int, "Number of events returned");
        vec![
            NodeBranch::new("found", "Found", "At least one event").with_output(vec![
                events(),
                NodeField::required("first", T::Map, "The first matching event"),
                count(),
            ]),
            NodeBranch::new("empty", "Empty", "No event matched")
                .with_output(vec![events(), count()]),
        ]
    }
    async fn run(&self, ctx: &NodeContext, input: RRValue) -> NodeOutcome {
        let limit = match try_node!(opt_i64(&input, "limit")).unwrap_or(20) {
            n @ 1..=1000 => n as u32,
            n => return NodeOutcome::fail(format!("`limit` must be between 1 and 1000, got {n}")),
        };
        let query = TicketEventListQuery {
            search: opt_nonempty(&input, "search"),
            status: try_node!(opt_enum(&input, "status")),
            category: try_node!(opt_enum(&input, "category")),
            upcoming_only: try_node!(opt_bool(&input, "upcoming_only", false)),
            from_date: try_node!(opt_date(&input, "from_date")),
            to_date: try_node!(opt_date(&input, "to_date")),
            user_id: try_node!(opt_uuid(&input, "user_id")),
            invoice_id: try_node!(opt_uuid(&input, "invoice_id")),
            limit: Some(limit),
            ..Default::default()
        };
        let found = try_domain!(ctx.domain.tickets.find(&query).await);
        let events: Vec<RRValue> = found.iter().map(to_rr).collect();
        let count = RRValue::from(events.len() as i64);
        match events.first().cloned() {
            Some(first) => NodeOutcome::next(
                "found",
                map([
                    ("events", RRValue::Array(events)),
                    ("first", first),
                    ("count", count),
                ]),
            ),
            None => NodeOutcome::next(
                "empty",
                map([("events", RRValue::Array(events)), ("count", count)]),
            ),
        }
    }
}
