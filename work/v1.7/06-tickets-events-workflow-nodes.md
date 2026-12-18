# Task 06: Ticket/Events Workflow Nodes, Studio Category & Node Docs (#16)

## Dependencies
- **Task 05** (`05-tickets-events-backend.md`) — provides `TicketService`, `DomainServices.tickets`, and `caviar_protocol::tickets` DTOs.

## Goal
Expose Ticket/Events automation to workflows so email-parsing or webhook workflows can automatically create concerts/travel events and attach PDF/image/QR/link tickets:
1. Add `NodeCategory::Tickets` across `caviar-core`, `caviar-protocol`, `caviar-server`, and `web/src/features/workflows/studioContext.ts`.
2. Add 4 built-in workflow nodes in `crates/caviar-nodes/src/tickets.rs` (registered in `register_domain_nodes`):
   - `tickets_create_event` — creates an event with optional inline `tickets` array.
   - `tickets_update_event` — partially updates an existing event (preserving omitted fields and existing tickets).
   - `tickets_add_ticket` — attaches a `file`, `qr`, or `link` ticket to an existing event.
   - `tickets_find_events` — searches events by text, status, category, date range, owner, or invoice (`found` / `empty`).
3. Write node documentation in `docs/nodes/tickets_*.md` and link them in `docs/nodes/README.md` (enforced by `crates/caviar-nodes/tests/node_docs.rs`!).
4. Regenerate `web/openapi.json` & `web/src/api/schema.d.ts` and add node execution tests.

---

## Part 1: Add `NodeCategory::Tickets`

1. **`crates/caviar-core/src/node.rs`**: add `Tickets` variant to `pub enum NodeCategory`.
2. **`crates/caviar-protocol/src/workflows.rs`**: add `Tickets` variant to `pub enum NodeCategoryDto`.
3. **`crates/caviar-server/src/catalog_api.rs`**: map `NodeCategory::Tickets => NodeCategoryDto::Tickets`.
4. **`web/src/features/workflows/studioContext.ts`**:
   - Import `Ticket` from `"lucide-react"`.
   - Add `tickets: { label: "Events & Tickets", icon: Ticket, color: "var(--accent-amber)" }` to `CATEGORY_META`.
   - Add `"tickets"` to `CATEGORY_ORDER` (after `"packages"`).
   - Check for any other exhaustive `Record<NodeCategory, ...>` maps in `web/src/` via `bun --bun run typecheck`.

---

## Part 2: Built-in Workflow Nodes (`crates/caviar-nodes/src/tickets.rs`)

Create `crates/caviar-nodes/src/tickets.rs`, export `pub mod tickets;` in `crates/caviar-nodes/src/lib.rs`, and register all four nodes in `register_domain_nodes`:

Mirror the exact idioms of `crates/caviar-nodes/src/packages.rs` (`MutationCtx::node`, `try_node!`, `try_domain!`, `domain_failure`, `emit_events_field()`, `to_rr`).

### Shared Output Schemas
- `event_output() -> Vec<NodeField>`: fields of `TicketEventDto` (`id`, `title`, `category`, `status`, `event_date`, `start_time`, `end_date`, `end_time`, `location`, `url`, `notes`, `user_id`, `invoice_id`, `tickets` (`T::Array`), `created_at`, `updated_at`).
- `ticket_output() -> Vec<NodeField>`: fields of `EventTicketDto` (`id`, `event_id`, `kind`, `label`, `seat`, `file_id`, `file_name`, `file_mime_type`, `qr_content`, `url`, `position`, `created_at`, `updated_at`).

### 1. `TicketsCreateEvent` (`key: "tickets_create_event"`, name: `"Create event"`)
- **Inputs**:
  - `title` (required, `String`)
  - `event_date` (required, `String`, `"YYYY-MM-DD"`)
  - `category` (optional, `String`, `"concert, festival, cinema, theater, sports, travel, conference or other"`, default `"other"`)
  - `status` (optional, `String`, `"upcoming, attended or cancelled"`, default `"upcoming"`)
  - `start_time` (optional, `String`, `"HH:MM (24h)"`)
  - `end_date` (optional, `String`, `"YYYY-MM-DD"`)
  - `end_time` (optional, `String`, `"HH:MM (24h)"`)
  - `location` (optional, `String`, `"Venue or address"`)
  - `url` (optional, `String`, `"Event page URL"`)
  - `notes` (optional, `String`, `"Notes"`)
  - `user_id` (optional, `String`, `"Finance user"`)
  - `invoice_id` (optional, `String`, `"Linked invoice"`)
  - `tickets` (optional, `Array`, `"List of { kind: file|qr|link, label?, seat?, file_id?, qr_content?, url? }"`)
  - `emit_events_field()`
- **Parsing `tickets`**:
  - Parse each array element as a map (or via `serde_json::from_value::<EventTicketInput>(serde_json::to_value(item)?)`, giving clear index-tagged error messages like ``tickets[0]: ...``).
- **Branches**:
  - `ok` (`"Created"`) → `event_output()`.

### 2. `TicketsUpdateEvent` (`key: "tickets_update_event"`, name: `"Update event"`)
- **Inputs**:
  - `id` (required, `String`, `"Event id"`)
  - Optional partial-update fields: `title`, `category`, `status`, `event_date`, `start_time`, `end_date`, `end_time`, `location`, `url`, `notes`, `user_id`, `invoice_id`
  - `emit_events_field()`
- **Behavior**:
  - Uses `ctx.domain.tickets.patch(id, |existing| { ... }, &mutation)` so omitted fields and existing attached `tickets` are preserved!
- **Branches**:
  - `ok` (`"Updated"`) → `event_output()`
  - `not_found` (`"Not found"`) → empty output (`DomainError::NotFound(_)` routes to `not_found`).

### 3. `TicketsAddTicket` (`key: "tickets_add_ticket"`, name: `"Add ticket to event"`)
- **Inputs**:
  - `event_id` (required, `String`, `"Event id"`)
  - `kind` (required, `String`, `"file, qr or link"`)
  - `label` (optional, `String`, `"Ticket label (e.g. VIP Pass, Main Gate)"`)
  - `seat` (optional, `String`, `"Seat / section / row"`)
  - `file_id` (optional, `String`, `"Stored file id (required when kind is file)"`)
  - `qr_content` (optional, `String`, `"QR code text/payload (required when kind is qr)"`)
  - `url` (optional, `String`, `"Ticket link URL (required when kind is link)"`)
  - `emit_events_field()`
- **Branches**:
  - `ok` (`"Added"`) → `ticket_output()`
  - `not_found` (`"Not found"`) → empty output (`DomainError::NotFound(_)` routes to `not_found`).

### 4. `TicketsFindEvents` (`key: "tickets_find_events"`, name: `"Find events"`)
- **Inputs**:
  - `search` (optional, `String`, `"Matches title, location or notes"`)
  - `status` (optional, `String`, `"upcoming, attended or cancelled"`)
  - `category` (optional, `String`, `"concert, festival, cinema, theater, sports, travel, conference or other"`)
  - `upcoming_only` (optional, `Bool`, `"Only upcoming events on or after today"`)
  - `from_date` (optional, `String`, `"YYYY-MM-DD"`)
  - `to_date` (optional, `String`, `"YYYY-MM-DD"`)
  - `user_id` (optional, `String`, `"Finance user"`)
  - `invoice_id` (optional, `String`, `"Linked invoice"`)
  - `limit` (optional, `Int`, `"Maximum results (default 20)"`).with_default(20)
- **Branches** (matching `package_find`):
  - `found` (`"Found"`) → `[events (Array), first (Map), count (Int)]`
  - `empty` (`"Empty"`) → `[events (Array), count (Int)]`

---

## Part 3: Node Documentation (`docs/nodes/`)

`crates/caviar-nodes/tests/node_docs.rs` requires every registered built-in node to have a doc file and a link in `docs/nodes/README.md`:
1. Create:
   - `docs/nodes/tickets_create_event.md`
   - `docs/nodes/tickets_update_event.md`
   - `docs/nodes/tickets_add_ticket.md`
   - `docs/nodes/tickets_find_events.md`
   Follow the exact structure of `docs/nodes/package_create.md` / `package_find.md` (inputs table, branches & outputs, practical example such as saving a concert ticket extracted from an email with `backup` → `tickets_create_event` / `tickets_add_ticket`).
2. Add an **Events & Tickets** section to `docs/nodes/README.md` linking all four files.

---

## Part 4: Regenerate OpenAPI & TypeScript Schema

```bash
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun --bun run gen:api)
```

---

## Tests to Write

Create `crates/caviar-nodes/tests/tickets_nodes.rs`:
1. Run `tickets_create_event` with inline `qr` and `link` tickets → verify `ok` branch output contains created event + both tickets.
2. Run `tickets_add_ticket` with a `file` ticket (backed by `StoredFileService::save_bytes`) → verify `ok` branch output has hydrated `file_name` and `file_mime_type`; unknown `event_id` routes to `not_found`.
3. Run `tickets_update_event` changing only `location` and `status` → verify existing title, date, and attached tickets are preserved; unknown `id` routes to `not_found`.
4. Run `tickets_find_events` matching by `search` / `category` / `upcoming_only` → routes to `found` with `first`, `events`, `count`, and routes to `empty` when nothing matches.
5. Verify `cargo test -p caviar-nodes --test node_docs` passes!

---

## Files to Touch
- `crates/caviar-core/src/node.rs`
- `crates/caviar-protocol/src/workflows.rs`
- `crates/caviar-server/src/catalog_api.rs`
- `crates/caviar-nodes/src/lib.rs`
- `crates/caviar-nodes/src/tickets.rs` (new)
- `crates/caviar-nodes/tests/tickets_nodes.rs` (new)
- `docs/nodes/tickets_create_event.md` (new)
- `docs/nodes/tickets_update_event.md` (new)
- `docs/nodes/tickets_add_ticket.md` (new)
- `docs/nodes/tickets_find_events.md` (new)
- `docs/nodes/README.md`
- `web/src/features/workflows/studioContext.ts`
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
