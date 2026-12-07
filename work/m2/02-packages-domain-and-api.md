# M2.2 — Package Tracking Domain, Events & API

## Goal
Implement the lightweight Package Tracking repository, domain service (with invoice/user links, automatic `delivered_at` handling, and transactional `packages.package.*` events), and `/api/v1/packages/*` REST endpoints.

## Prerequisites
- M2.1 (or M1.6; links optionally to `invoices` and `users`)

## Files to Create / Modify
- **Modify**: `crates/caviar-protocol/src/lib.rs`, `crates/caviar-storage/src/lib.rs`, `crates/caviar-core/src/lib.rs`, `crates/caviar-server/src/lib.rs`
- **Create**:
  - `crates/caviar-protocol/src/packages.rs`
  - `crates/caviar-storage/src/packages.rs`
  - `crates/caviar-core/src/packages.rs`
  - `crates/caviar-server/src/packages_api.rs`
  - `crates/caviar-server/tests/packages_api_test.rs`

## Detailed Specification

1. **DTOs (`crates/caviar-protocol/src/packages.rs`)**:
   - `PackageStatus`: `Ordered | Shipped | InTransit | OutForDelivery | Delivered | Cancelled` (snake_case).
   - `PackageDto`: `{ id, description, provider, tracking_id?, url?, status, invoice_id?, user_id?, expected_delivery?, delivered_at?, notes?, created_at, updated_at }`.
   - `CreatePackageRequest`, `UpdatePackageRequest`, `UpdatePackageStatusRequest { status, delivered_at? }`, `PackageListQuery { status?, active_only?, user_id?, invoice_id?, provider?, tracking_id? }`.

2. **Service (`crates/caviar-core/src/packages.rs`)**:
   - `create(req, emit_events)` → inserts row, dispatches `packages.package.created` in same SQLite transaction, broadcasts `SseEvent::DomainChanged { domain: "packages" }`.
   - `update(id, req, emit_events)` / `update_status(id, status, delivered_at, emit_events)`:
     - When transitioning to `Delivered` and `delivered_at` is `None`, automatically sets `delivered_at = Some(Utc::now())`.
     - Dispatches `packages.package.updated` AND (if status just became `Delivered`) `packages.package.delivered` in the same transaction.
   - `delete(id, emit_events)` → deletes row and dispatches `packages.package.deleted`.
   - `find(filter)` → supports `active_only = true` (filters `status NOT IN ('delivered', 'cancelled')`), `status`, `tracking_id`, `provider`, `invoice_id`, `user_id`.

3. **REST Routes (`crates/caviar-server/src/packages_api.rs`)**:
   - `GET /api/v1/packages` (`RequireRead`)
   - `POST /api/v1/packages` (`RequireFull`)
   - `GET /api/v1/packages/{id}` (`RequireRead`)
   - `PUT /api/v1/packages/{id}` (`RequireFull`)
   - `POST /api/v1/packages/{id}/status` (`RequireFull`)
   - `DELETE /api/v1/packages/{id}` (`RequireFull`)

## Tests Required
- `packages_api_test.rs`:
  1. Create package linked to an invoice + user; list with `active_only=true`.
  2. Transition status to `delivered` → auto-populates `delivered_at`, excluded from `active_only=true`, emits `packages.package.delivered` event to a subscribed workflow.
  3. Update and delete package; verify `404` on unknown ID and `403` for `read_only` Bearer token on `POST`/`DELETE`.

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Once green, check off **M2.2** in `work/index.md`.
