# Task 05: Ticket/Events Domain — Migration, Storage, Core Service, Pub/Sub Events & REST API (#16)

## Dependencies
- **Task 01** (`01-workflow-types-backend-core.md`) — migration numbering (`0011` → `0012`).

## Goal
Build the full backend vertical slice for **Ticket/Events** management under the collision-free `tickets` namespace (so there is zero conflict with the workflow pub/sub `caviar_core::events`, `/api/v1/events/catalog`, and `/api/v1/events/emit`):
1. SQLite migration **`0012_tickets_events.sql`**: `ticket_events` and `event_tickets` tables & indexes.
2. Protocol DTOs (`crates/caviar-protocol/src/tickets.rs`): `EventCategory`, `TicketEventStatus`, `TicketKind`, `EventTicketDto`, `EventTicketInput`, `TicketEventDto`, `CreateTicketEventRequest`, `UpdateTicketEventRequest`, `UpdateTicketEventStatusRequest`, `TicketEventListQuery`.
3. Storage layer (`crates/caviar-storage/src/tickets.rs`): CRUD + batch ticket loading joining `stored_files` for `file_name` / `file_mime_type` + ticket add/update/delete/replace helpers.
4. Core domain service (`crates/caviar-core/src/tickets.rs`, wired on `DomainServices.tickets`, `Engine`, `AppState`):
   - Strict validation (title, `HH:MM` times, `end_date >= event_date`, `http(s)://` URLs, per-kind ticket fields, existence of referenced `stored_files`, `users`, `invoices`).
   - Transactional pub/sub events under `"tickets."` (`tickets.event.created`, `tickets.event.updated`, `tickets.event.cancelled`, `tickets.ticket.added`) + SSE `DomainChanged { domain: "tickets" }`.
5. REST API (`crates/caviar-server/src/tickets_api.rs`, mounted in `openapi.rs`, tag `"tickets"`):
   - `GET/POST /api/v1/tickets/events`
   - `GET/PUT/DELETE /api/v1/tickets/events/{id}`
   - `POST /api/v1/tickets/events/{id}/status`
   - `POST /api/v1/tickets/events/{id}/tickets`
   - `PUT/DELETE /api/v1/tickets/events/{id}/tickets/{ticket_id}`
6. Regenerate `web/openapi.json` & `web/src/api/schema.d.ts` and add storage/core/HTTP integration tests.

---

## Part 1: SQLite Migration (`crates/caviar-storage/migrations/0012_tickets_events.sql`)

Create `crates/caviar-storage/migrations/0012_tickets_events.sql`:
```sql
-- Upcoming/past real-world events (concerts, festivals, cinema, travel, etc.) and their
-- attached tickets (stored files, QR payloads, or external links).

CREATE TABLE ticket_events (
    id          TEXT PRIMARY KEY NOT NULL,
    title       TEXT NOT NULL,
    category    TEXT NOT NULL DEFAULT 'other' CHECK (category IN (
                    'concert', 'festival', 'cinema', 'theater', 'sports', 'travel', 'conference', 'other')),
    status      TEXT NOT NULL DEFAULT 'upcoming' CHECK (status IN ('upcoming', 'attended', 'cancelled')),
    event_date  TEXT NOT NULL,
    start_time  TEXT,
    end_date    TEXT,
    end_time    TEXT,
    location    TEXT,
    url         TEXT,
    notes       TEXT,
    user_id     TEXT REFERENCES users (id) ON DELETE SET NULL,
    invoice_id  TEXT REFERENCES invoices (id) ON DELETE SET NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_ticket_events_status_date ON ticket_events (status, event_date, start_time);
CREATE INDEX idx_ticket_events_user ON ticket_events (user_id);
CREATE INDEX idx_ticket_events_invoice ON ticket_events (invoice_id);

CREATE TABLE event_tickets (
    id          TEXT PRIMARY KEY NOT NULL,
    event_id    TEXT NOT NULL REFERENCES ticket_events (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('file', 'qr', 'link')),
    label       TEXT NOT NULL DEFAULT '',
    seat        TEXT,
    file_id     TEXT REFERENCES stored_files (id) ON DELETE SET NULL,
    qr_content  TEXT,
    url         TEXT,
    position    INTEGER NOT NULL DEFAULT 0,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_event_tickets_event ON event_tickets (event_id, position, created_at);
CREATE INDEX idx_event_tickets_file ON event_tickets (file_id);
```

Update `crates/caviar-storage/tests/migrations_test.rs`:
- Add `"event_tickets"` and `"ticket_events"` in exact alphabetical order to `expected` in `all_tables_exist`.

---

## Part 2: Protocol DTOs (`crates/caviar-protocol/src/tickets.rs`)

Create `crates/caviar-protocol/src/tickets.rs` and export `pub mod tickets;` from `crates/caviar-protocol/src/lib.rs`:

```rust
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventCategory {
    Concert,
    Festival,
    Cinema,
    Theater,
    Sports,
    Travel,
    Conference,
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TicketEventStatus {
    #[default]
    Upcoming,
    Attended,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TicketKind {
    File,
    Qr,
    Link,
}
```
Implement `as_str(self) -> &'static str` and `std::str::FromStr` on all three enums (matching `PackageStatus`).

DTOs:
```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EventTicketDto {
    pub id: Uuid,
    pub event_id: Uuid,
    pub kind: TicketKind,
    pub label: String,
    pub seat: Option<String>,
    /// Populated when `kind == "file"`.
    pub file_id: Option<Uuid>,
    /// Original filename from `stored_files` (when `file_id` is set and file exists).
    pub file_name: Option<String>,
    /// MIME type from `stored_files` (when `file_id` is set and file exists).
    pub file_mime_type: Option<String>,
    /// Raw text/payload encoded as a QR code when `kind == "qr"`.
    pub qr_content: Option<String>,
    /// External ticket URL when `kind == "link"`.
    pub url: Option<String>,
    pub position: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EventTicketInput {
    pub kind: TicketKind,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub seat: Option<String>,
    #[serde(default)]
    pub file_id: Option<Uuid>,
    #[serde(default)]
    pub qr_content: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TicketEventDto {
    pub id: Uuid,
    pub title: String,
    pub category: EventCategory,
    pub status: TicketEventStatus,
    pub event_date: NaiveDate,
    /// Optional 24h local time `HH:MM`.
    pub start_time: Option<String>,
    pub end_date: Option<NaiveDate>,
    /// Optional 24h local time `HH:MM`.
    pub end_time: Option<String>,
    pub location: Option<String>,
    pub url: Option<String>,
    pub notes: Option<String>,
    pub user_id: Option<Uuid>,
    pub invoice_id: Option<Uuid>,
    pub tickets: Vec<EventTicketDto>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateTicketEventRequest {
    pub title: String,
    #[serde(default)]
    pub category: EventCategory,
    #[serde(default)]
    pub status: TicketEventStatus,
    pub event_date: NaiveDate,
    #[serde(default)]
    pub start_time: Option<String>,
    #[serde(default)]
    pub end_date: Option<NaiveDate>,
    #[serde(default)]
    pub end_time: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub invoice_id: Option<Uuid>,
    /// Tickets attached to this event (on `PUT`, replaces the event's ticket list).
    #[serde(default)]
    pub tickets: Vec<EventTicketInput>,
}

pub type UpdateTicketEventRequest = CreateTicketEventRequest;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct UpdateTicketEventStatusRequest {
    pub status: TicketEventStatus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TicketEventListQuery {
    pub status: Option<TicketEventStatus>,
    pub category: Option<EventCategory>,
    /// When true, returns only events with `status = 'upcoming'` and `event_date >= today`
    /// (or `COALESCE(end_date, event_date) >= today`), ordered soonest-first.
    #[serde(default)]
    pub upcoming_only: bool,
    pub from_date: Option<NaiveDate>,
    pub to_date: Option<NaiveDate>,
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub shared_only: bool,
    pub invoice_id: Option<Uuid>,
    /// Case-insensitive substring of title, location, or notes.
    pub search: Option<String>,
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: u32,
}
```

---

## Part 3: Storage Layer (`crates/caviar-storage/src/tickets.rs`)

Create `crates/caviar-storage/src/tickets.rs` and export `pub mod tickets;` in `crates/caviar-storage/src/lib.rs`:

- Ticket loading helper:
  ```sql
  SELECT t.*, f.original_filename AS file_name, f.mime_type AS file_mime_type
  FROM event_tickets t
  LEFT JOIN stored_files f ON f.id = t.file_id
  WHERE t.event_id = ?
  ORDER BY t.position ASC, t.created_at ASC, t.id ASC
  ```
  Plus batch loader `load_tickets_for_events(conn, event_ids: &[Uuid]) -> Res<HashMap<Uuid, Vec<EventTicketDto>>>` (when `event_ids` is empty return empty map; otherwise query `WHERE t.event_id IN (?, ?, ...)` so `list()` executes 2 queries total, never N+1!).
- `get(conn, id: Uuid) -> Res<Option<TicketEventDto>>` (loads event + its tickets).
- `list(conn, q: &TicketEventListQuery, today: NaiveDate) -> Res<Vec<TicketEventDto>>`:
  - Filters:
    - `status`: `(?1 IS NULL OR status = ?1)`
    - `category`: `(?2 IS NULL OR category = ?2)`
    - `upcoming_only`: `(?3 = 0 OR (status = 'upcoming' AND COALESCE(end_date, event_date) >= ?4))`
    - `from_date`: `(?5 IS NULL OR COALESCE(end_date, event_date) >= ?5)`
    - `to_date`: `(?6 IS NULL OR event_date <= ?6)`
    - `user_id` & `shared_only`: same as `packages.rs`
    - `invoice_id`: `(?9 IS NULL OR invoice_id = ?9)`
    - `search`: `instr(lower(title || ' ' || COALESCE(location, '') || ' ' || COALESCE(notes, '')), lower(?10)) > 0`
  - Ordering:
    - When `q.upcoming_only` is `true`: `ORDER BY event_date ASC, COALESCE(start_time, '99:99') ASC, id ASC` (soonest first, timed events before untimed on the same day).
    - Otherwise: `ORDER BY event_date DESC, COALESCE(start_time, '99:99') DESC, id DESC` (newest/furthest first).
  - `LIMIT ? OFFSET ?` (clamping `limit.unwrap_or(100).clamp(1, 1000)`).
  - Hydrates `tickets` in one batch via `load_tickets_for_events`.
- `insert_event(conn, input, now) -> Res<Uuid>` + `replace_tickets(conn, event_id, tickets, now) -> Res<()>`:
  - `replace_tickets` deletes existing rows for `event_id` and inserts `tickets` with `position = idx as i64`.
- `update_event(conn, id, input, now) -> Res<bool>`
- `delete_event(conn, id) -> Res<bool>` (cascade-deletes `event_tickets`).
- Individual ticket CRUD:
  - `get_ticket(conn, event_id, ticket_id) -> Res<Option<EventTicketDto>>`
  - `insert_ticket(conn, event_id, input, now) -> Res<Uuid>` (assigns `position = COALESCE(MAX(position) + 1, 0)` for that `event_id`).
  - `update_ticket(conn, event_id, ticket_id, input, now) -> Res<bool>`
  - `delete_ticket(conn, event_id, ticket_id) -> Res<bool>`
- Reference existence helpers (or use existing `stored_files`, `users`, `invoices` lookups): verify `file_id` exists in `stored_files`, `user_id` in `users`, `invoice_id` in `invoices` so invalid IDs return clean `422` instead of raw SQLite FK errors!

---

## Part 4: Core Service & Pub/Sub Events (`crates/caviar-core/`)

### 1. Pub/Sub Events (`crates/caviar-core/src/events.rs`)
- Update `RESERVED_PREFIXES`:
  `pub const RESERVED_PREFIXES: [&str; 4] = ["system.", "finance.", "packages.", "tickets."];`
- Add `ticket_event_fields()` (mirroring `package_fields()`) and register 4 built-in events under category `"tickets"` in `builtin_events()`:
  1. `tickets.event.created` — payload: `TicketEventDto`
  2. `tickets.event.updated` — payload: `TicketEventDto`
  3. `tickets.event.cancelled` — payload: `TicketEventDto`
  4. `tickets.ticket.added` — payload: `{ event_id, event_title, ticket: EventTicketDto }` (or `EventTicketDto` fields + `event_title`)
- Update `builtin_catalog_is_complete` test (`assert_eq!(catalog.builtin().len(), 20);`, was 16).

### 2. Core Service (`crates/caviar-core/src/tickets.rs`, exported in `lib.rs`)
- `pub const DOMAIN: &str = "tickets";`
- `pub struct TicketService { pool: SqlitePool, dispatcher: EventDispatcher, sse: SseHub }`
- Validation helpers:
  - `clean_time(raw: Option<String>, field: &str) -> Res<Option<String>>`: trims, returns `None` if empty, else validates strict `HH:MM` (`00..=23` and `00..=59`, 5 chars with `:` at index 2).
  - `clean_ticket(input: EventTicketInput) -> Res<EventTicketInput>`:
    - Trims `label`, `seat`, `qr_content`, `url`.
    - `TicketKind::File`: requires `file_id.is_some()`, clears `qr_content = None, url = None`.
    - `TicketKind::Qr`: requires non-empty `qr_content`, clears `file_id = None, url = None`.
    - `TicketKind::Link`: requires `url` passing `is_web_url` (`http://` or `https://`), clears `file_id = None, qr_content = None`.
  - `clean_event(input: CreateTicketEventRequest) -> Res<CreateTicketEventRequest>`:
    - Non-empty trimmed `title`.
    - Valid `start_time` / `end_time`.
    - If `end_date` is `Some(end)` and `end < input.event_date` → `Invalid("end_date must not be before event_date")`.
    - If `end_date == Some(input.event_date)` (or `end_date.is_none()`) and both `start_time` and `end_time` are present and `end_time < start_time` → `Invalid("end_time must not be before start_time")`.
    - Validates `url` with `is_web_url` if present.
    - Cleans every item in `input.tickets`.
  - Inside write transactions, verify every referenced `user_id`, `invoice_id`, and ticket `file_id` exists (`DomainError::Invalid` if missing).
- Methods:
  - `find(&self, q: &TicketEventListQuery) -> Res<Vec<TicketEventDto>>` (uses `Utc::now().date_naive()` as `today`)
  - `get(&self, id: Uuid) -> Res<TicketEventDto>`
  - `create(&self, input: CreateTicketEventRequest, ctx: &MutationCtx) -> Res<TicketEventDto>`:
    - Emits `tickets.event.created` (and `tickets.event.cancelled` if created as cancelled).
  - `update(&self, id: Uuid, input: UpdateTicketEventRequest, ctx: &MutationCtx) -> Res<TicketEventDto>`:
    - Replaces fields & tickets; emits `tickets.event.updated` (plus `tickets.event.cancelled` on transition into `Cancelled`).
  - `patch(&self, id: Uuid, edit: impl FnOnce(TicketEventDto) -> Res<UpdateTicketEventRequest>, ctx: &MutationCtx) -> Res<TicketEventDto>`:
    - Clean helper for partial updates (used by `update_status` and Task 06's `tickets_update_event` node — preserving existing tickets!).
  - `update_status(&self, id: Uuid, status: TicketEventStatus, ctx: &MutationCtx) -> Res<TicketEventDto>`
  - `delete(&self, id: Uuid, ctx: &MutationCtx) -> Res<()>`
  - `add_ticket(&self, event_id: Uuid, input: EventTicketInput, ctx: &MutationCtx) -> Res<EventTicketDto>` (verifies event exists → `404`, validates ticket + `file_id`, inserts, emits `tickets.ticket.added` & `DOMAIN` SSE).
  - `update_ticket(&self, event_id: Uuid, ticket_id: Uuid, input: EventTicketInput, ctx: &MutationCtx) -> Res<EventTicketDto>`
  - `delete_ticket(&self, event_id: Uuid, ticket_id: Uuid, ctx: &MutationCtx) -> Res<()>`

### 3. Wire into `DomainServices`, `Engine`, and `AppState`
- `crates/caviar-core/src/domain.rs`: add `pub tickets: Arc<TicketService>` to `DomainServices`.
- `crates/caviar-core/src/engine.rs`: construct `Arc::new(TicketService::new(pool, dispatcher, sse))` in `Engine::new` (and any test constructors).
- `crates/caviar-server/src/lib.rs`: add `pub mod tickets_api;` and `pub tickets: Arc<TicketService>` on `AppState` (wired from `engine.domain().tickets.clone()`).

---

## Part 5: REST API (`crates/caviar-server/src/tickets_api.rs` & `openapi.rs`)

Create `crates/caviar-server/src/tickets_api.rs` with `pub const TAG: &str = "tickets";`:
- `GET /tickets/events` (`RequireRead`, `ApiQuery<TicketEventListQuery>`) → `200 Vec<TicketEventDto>`
- `POST /tickets/events` (`RequireFull`, `ApiJson<CreateTicketEventRequest>`) → `201 TicketEventDto`
- `GET /tickets/events/{id}` (`RequireRead`) → `200 TicketEventDto` (`404`)
- `PUT /tickets/events/{id}` (`RequireFull`, `ApiJson<UpdateTicketEventRequest>`) → `200 TicketEventDto` (`404`, `422`)
- `DELETE /tickets/events/{id}` (`RequireFull`) → `204` (`404`)
- `POST /tickets/events/{id}/status` (`RequireFull`, `ApiJson<UpdateTicketEventStatusRequest>`) → `200 TicketEventDto` (`404`)
- `POST /tickets/events/{id}/tickets` (`RequireFull`, `ApiJson<EventTicketInput>`) → `201 EventTicketDto` (`404`, `422`)
- `PUT /tickets/events/{id}/tickets/{ticket_id}` (`RequireFull`, `ApiJson<EventTicketInput>`) → `200 EventTicketDto` (`404`, `422`)
- `DELETE /tickets/events/{id}/tickets/{ticket_id}` (`RequireFull`) → `204` (`404`)

Mount `.merge(tickets_api::routes())` in `crates/caviar-server/src/openapi.rs` and add `(name = "tickets")` to `ApiDoc` tags!

Regenerate OpenAPI & TypeScript client:
```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)
```

---

## Tests to Write

1. **Migration test (`crates/caviar-storage/tests/migrations_test.rs`)**:
   - Update `all_tables_exist` with `"event_tickets"` and `"ticket_events"`.
   - Verify invalid category/status/kind values fail CHECK constraints.
2. **Core unit tests (`crates/caviar-core/src/tickets.rs`)**:
   - Time validation (`"19:30"` ok, `"25:00"` / `"9:30"` / `"abc"` rejected), `end_date < event_date` rejected, `end_time < start_time` on same day rejected, `http(s)://` URL check.
   - Strict ticket kind validation (`file` without `file_id`, `qr` with blank `qr_content`, `link` with `javascript:...` all rejected).
3. **HTTP integration tests (`crates/caviar-server/tests/tickets_api_test.rs`)**:
   - Full CRUD on `/api/v1/tickets/events` with inline tickets (uploading a real file via `/api/v1/files`, attaching `file`, `qr`, and `link` tickets) → verify `file_name` and `file_mime_type` are hydrated on `EventTicketDto`.
   - `upcoming_only=true` filtering (excludes past dates, `attended`, and `cancelled`; orders soonest-first by `event_date, start_time`).
   - Filter by `category`, `user_id`, `shared_only`, `invoice_id`, `search`, `from_date`/`to_date`.
   - `POST /tickets/events/{id}/status` transitions `upcoming` → `attended` / `cancelled`.
   - Individual ticket endpoints: `POST`, `PUT`, `DELETE` `/tickets/events/{id}/tickets/{ticket_id}`.
   - Deleting an event cascades its tickets; invalid `file_id` / `user_id` / `invoice_id` return `422`.
   - Verify `GET /api/v1/events/catalog` includes `tickets.event.created`, `tickets.event.updated`, `tickets.event.cancelled`, `tickets.ticket.added` without disturbing existing workflow event endpoints.

---

## Files to Touch
- `crates/caviar-storage/migrations/0012_tickets_events.sql` (new)
- `crates/caviar-storage/src/lib.rs`
- `crates/caviar-storage/src/tickets.rs` (new)
- `crates/caviar-storage/tests/migrations_test.rs`
- `crates/caviar-protocol/src/lib.rs`
- `crates/caviar-protocol/src/tickets.rs` (new)
- `crates/caviar-core/src/lib.rs`
- `crates/caviar-core/src/events.rs`
- `crates/caviar-core/src/domain.rs`
- `crates/caviar-core/src/engine.rs`
- `crates/caviar-core/src/tickets.rs` (new)
- `crates/caviar-server/src/lib.rs`
- `crates/caviar-server/src/openapi.rs`
- `crates/caviar-server/src/tickets_api.rs` (new)
- `crates/caviar-server/tests/tickets_api_test.rs` (new)
- `web/openapi.json` (generated)
- `web/src/api/schema.d.ts` (generated)

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun install --frozen-lockfile && bun --bun run gen:api && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
