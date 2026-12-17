# Task 04: Bulk Invoice Editing & Deletion (#11)

## Dependencies
- **Task 03** (`03-easy-rule-creation.md`) — relies on `InvoicesTab.tsx` allowing checkbox selection of any invoice (not just open ones).

## Goal
Allow users on `/finance?tab=invoices` to select multiple invoices and perform bulk operations:
1. **Bulk edit**: Change any combination of **Category** (set or clear), **User / Owner** (set or clear to Shared), **Status** (`undefined` / `unpaid` / `cancelled`), and **Provider** across all selected invoices in a single atomic transaction.
   - If any selected invoice has linked payments (`paid_cents > 0`), changing **Status** is disabled in the modal (with a clear explanation) and rejected atomically with `409 Conflict` by the backend.
2. **Bulk delete**: Delete all selected invoices with confirmation (mentioning linked payments when any selected invoice has allocations), in a single atomic transaction.

---

## Part 1: Protocol DTOs (`crates/caviar-protocol/src/finance.rs`)

Add the bulk request/response DTOs in the `// --- invoices` section:

```rust
/// Patch applied atomically to a set of invoices (`POST /api/v1/finance/invoices/bulk-update`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkUpdateInvoicesRequest {
    pub invoice_ids: Vec<Uuid>,
    /// When `Some`, replace `provider` on every selected invoice (must be non-empty after trim).
    #[serde(default)]
    pub provider: Option<String>,
    /// When `true`, set `category_id` to `self.category_id` (`None` clears the category).
    #[serde(default)]
    pub update_category: bool,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    /// When `true`, set `user_id` to `self.user_id` (`None` assigns to Shared / unassigned).
    #[serde(default)]
    pub update_user: bool,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    /// When `Some`, set manual status (`undefined`, `unpaid`, or `cancelled`).
    /// Rejected atomically with `409 Conflict` if any selected invoice has linked payments.
    #[serde(default)]
    pub status: Option<InvoiceStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkDeleteInvoicesRequest {
    pub invoice_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BulkInvoicesResponse {
    pub affected: u64,
}
```

---

## Part 2: Storage Helpers (`crates/caviar-storage/src/finance.rs`)

Add a focused partial-update helper for invoices in `crates/caviar-storage/src/finance.rs`:

```rust
pub struct InvoiceBulkPatch {
    pub provider: Option<String>,
    pub update_category: bool,
    pub category_id: Option<Uuid>,
    pub update_user: bool,
    pub user_id: Option<Uuid>,
    pub status: Option<InvoiceStatus>,
}

/// Applies `patch` to one invoice inside an active transaction. Returns `false` if not found.
pub async fn patch_invoice(
    conn: &mut Conn,
    id: Uuid,
    patch: &InvoiceBulkPatch,
    now: DateTime<Utc>,
) -> Res<bool> {
    let res = sqlx::query(
        "UPDATE invoices
         SET provider    = COALESCE(?1, provider),
             category_id = CASE WHEN ?2 THEN ?3 ELSE category_id END,
             user_id     = CASE WHEN ?4 THEN ?5 ELSE user_id END,
             status      = COALESCE(?6, status),
             updated_at  = ?7
         WHERE id = ?8",
    )
    .bind(&patch.provider)
    .bind(patch.update_category)
    .bind(opt_str(patch.category_id))
    .bind(patch.update_user)
    .bind(opt_str(patch.user_id))
    .bind(patch.status.map(InvoiceStatus::as_str))
    .bind(fmt_ts(now))
    .bind(id.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected() > 0)
}
```

Note: SQLite foreign-key constraints on `category_id` and `user_id` will automatically validate non-null IDs (mapped to `FinanceError::Invalid` / FK violation just like `update_invoice`).

---

## Part 3: Core Service (`crates/caviar-core/src/finance.rs`)

Add two methods on `FinanceService`:

### 1. `pub async fn bulk_update_invoices(&self, req: BulkUpdateInvoicesRequest) -> Res<BulkInvoicesResponse>`
1. Deduplicate `invoice_ids` (preserving order or via `BTreeSet`). If empty → `Err(FinanceError::Invalid("invoice_ids must not be empty".into()))`.
2. Ensure at least one field is being modified (`req.provider.is_some() || req.update_category || req.update_user || req.status.is_some()`); otherwise → `Err(FinanceError::Invalid("select at least one field to update".into()))`.
3. Validate `provider` if `Some(p)`: `Some(required_text("provider", &p)?)`.
4. Validate `status` if `Some(s)`: reject `Paid | PartiallyPaid | Overdue` with the same message as `clean_invoice`:
   `"status `{}` is derived automatically: set undefined, unpaid or cancelled"`.
5. Begin write transaction (`let mut tx = self.begin().await?;`), capture `today = self.today().await`, `now = time::now()`.
6. For each `id` in deduplicated `invoice_ids`:
   - Load `current = Self::load_invoice(&mut tx, id, today).await?` (returns `NotFound("invoice")` and rolls back transaction if any ID does not exist).
   - If `req.status.is_some() && current.paid_cents > 0`:
     return `Err(FinanceError::Conflict("cannot manually change status of invoices with linked payments".into()))` (rolls back atomically!).
7. Apply `db::patch_invoice(&mut tx, id, &patch, now).await?` to each ID; if `patch.status.is_some()`, also call `db::recompute_invoice_status(&mut tx, id, now).await?` so `paid_at` / derived state stay consistent.
8. Commit via `self.finish(tx, &MutationCtx::api(), &[]).await?;` (emits a single `domain.changed { domain: "finance" }` SSE event without flooding N workflow events).
9. Return `Ok(BulkInvoicesResponse { affected: ids.len() as u64 })`.

### 2. `pub async fn bulk_delete_invoices(&self, req: BulkDeleteInvoicesRequest) -> Res<BulkInvoicesResponse>`
1. Deduplicate `invoice_ids`. If empty → `Err(FinanceError::Invalid("invoice_ids must not be empty".into()))`.
2. Begin write transaction (`let mut tx = self.begin().await?;`).
3. Verify and delete each ID:
   - Call `if !db::delete_invoice(&mut tx, id).await? { return Err(FinanceError::NotFound("invoice")); }` (atomic: if any ID is missing, the transaction rolls back).
4. Commit via `self.finish(tx, &MutationCtx::api(), &[]).await?;`.
5. Return `Ok(BulkInvoicesResponse { affected: ids.len() as u64 })`.

---

## Part 4: HTTP Routes (`crates/caviar-server/src/finance_api.rs`)

Add handlers and register both routes in `finance_api::routes()` **before** `/finance/invoices/{id}` (alongside `/finance/invoices/reconcile`):

```rust
#[utoipa::path(
    post,
    path = "/finance/invoices/bulk-update",
    tag = "finance",
    request_body = BulkUpdateInvoicesRequest,
    responses(
        (status = 200, body = BulkInvoicesResponse),
        (status = 404, body = ApiErrorResponse),
        (status = 409, body = ApiErrorResponse),
        (status = 422, body = ApiErrorResponse)
    )
)]
async fn bulk_update_invoices(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<BulkUpdateInvoicesRequest>,
) -> ApiResult<Json<BulkInvoicesResponse>> {
    Ok(Json(state.finance.bulk_update_invoices(req).await?))
}

#[utoipa::path(
    post,
    path = "/finance/invoices/bulk-delete",
    tag = "finance",
    request_body = BulkDeleteInvoicesRequest,
    responses(
        (status = 200, body = BulkInvoicesResponse),
        (status = 404, body = ApiErrorResponse),
        (status = 422, body = ApiErrorResponse)
    )
)]
async fn bulk_delete_invoices(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<BulkDeleteInvoicesRequest>,
) -> ApiResult<Json<BulkInvoicesResponse>> {
    Ok(Json(state.finance.bulk_delete_invoices(req).await?))
}
```

Register `.routes(routes!(bulk_update_invoices))` and `.routes(routes!(bulk_delete_invoices))` in `finance_api::routes()`.

---

## Part 5: OpenAPI & Frontend (`BulkEditInvoicesModal.tsx` & `InvoicesTab.tsx`)

1. Regenerate OpenAPI schema and TypeScript types:
   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   (cd web && bun --bun run gen:api)
   ```

2. Create `web/src/features/finance/BulkEditInvoicesModal.tsx` using shared `Modal` from `../../components/ui.tsx`:
   - Props:
     ```ts
     interface Props {
       invoices: Invoice[];
       categories: Category[];
       users: FinanceUser[];
       onClose: () => void;
       onSuccess: () => void;
     }
     ```
   - Header: `Bulk edit ${invoices.length} invoice${invoices.length === 1 ? "" : "s"}`.
   - Helper: `const paidCount = invoices.filter((i) => i.paid_cents > 0).length;`.
   - Each of the 4 editable fields is controlled by an opt-in checkbox (all unchecked by default so users never accidentally overwrite unrelated fields):
     1. **Category** (`updateCategory`):
        - When checked, `<select>` with `<option value="">(Clear category)</option>` + all categories.
     2. **User / For** (`updateUser`):
        - When checked, `<UserSelect users={users} value={userId} onChange={setUserId} />` (where `null` = Shared).
     3. **Status** (`updateStatus`):
        - Checkbox is **disabled** when `paidCount > 0`, with an inline muted/amber explanation: `"Disabled because ${paidCount} selected invoice${paidCount === 1 ? "" : "s"} already have linked payments."`
        - When enabled and checked, `<select>` with manual statuses (`undefined`, `unpaid`, `cancelled` rendered via `statusLabel`).
     4. **Provider** (`updateProvider`):
        - When checked, `<input className={inputClass} value={provider} ... placeholder="EDP Comercial" />` (required non-empty when checked).
   - Validation:
     - `anyChecked = updateCategory || updateUser || updateStatus || updateProvider`
     - `providerInvalid = updateProvider && provider.trim() === ""`
     - Submit button: `Update ${invoices.length} invoice${invoices.length === 1 ? "" : "s"}` (`variant="primary"`, `disabled={!anyChecked || providerInvalid}`, `busy={busy === "bulk-update"}`).
   - On submit:
     - Call `POST /api/v1/finance/invoices/bulk-update` via `useFinanceAction().run("bulk-update", ...)` with only the checked fields populated.
     - Toast: ``Updated ${res.affected} invoice${res.affected === 1 ? "" : "s"}``.
     - Call `onSuccess()` (clears selection) and `onClose()`.

3. Update `web/src/features/finance/InvoicesTab.tsx`:
   - When `chosen.length > 0`, show a clean selection action bar (or inline toolbar buttons) alongside **Reconcile selected** and **Create rules**:
     - **Bulk edit (`N`)** (`icon={Pencil}`): opens `<BulkEditInvoicesModal ... />`.
     - **Delete selected (`N`)** (`icon={Trash2}`, `className="hover:text-accent-red"`, `busy={busy === "bulk-delete"}`):
       - Computes `linkedCount = chosen.filter((i) => i.allocations.length > 0).length`.
       - Calls `confirmDelete(...)` with a clear message:
         `${chosen.length} selected invoice${chosen.length === 1 ? "" : "s"}${linkedCount > 0 ? ` (${linkedCount} with linked payments)` : ""}`.
       - On confirm, calls `POST /api/v1/finance/invoices/bulk-delete` with `{ invoice_ids: chosen.map((i) => i.id) }`, clears `selected`, and shows toast `Deleted ${res.affected} invoices`.

---

## Tests to Write

In `crates/caviar-server/tests/finance_api_test.rs`:
1. **Bulk update happy path & clearing**:
   - Create 3 invoices (initially different providers, categories, users, statuses).
   - `POST /api/v1/finance/invoices/bulk-update` setting `update_category: true, category_id: Some(cat_a)` and `update_user: true, user_id: Some(user_1)` → 200 `{ affected: 3 }`; verify all 3 updated while `provider` and `status` remained untouched.
   - `POST /api/v1/finance/invoices/bulk-update` setting `update_category: true, category_id: None`, `update_user: true, user_id: None`, `provider: Some("Unified Corp")`, `status: Some(InvoiceStatus::Unpaid)` → 200 `{ affected: 3 }`; verify `category_id` & `user_id` cleared to `None`, `provider` updated, `status` set to `unpaid`.
2. **Atomic rejection on paid invoices**:
   - Pay one of the 3 invoices so `paid_cents > 0`.
   - `POST /api/v1/finance/invoices/bulk-update` with `status: Some(InvoiceStatus::Cancelled)` and `provider: Some("Should Rollback")` across all 3 IDs → `409 Conflict`; verify **none** of the 3 invoices had `provider` or `status` modified.
   - Updating only `category_id` on those same 3 invoices (without `status`) → `200 OK` succeeds even though one is paid.
3. **Validation errors**:
   - Empty `invoice_ids` → `422`.
   - No fields selected → `422`.
   - Blank `provider: Some("   ")` → `422`.
   - Derived status `status: Some(InvoiceStatus::Paid)` → `422`.
   - Non-existent invoice UUID mixed with valid UUID → `404` and valid invoice unchanged.
4. **Bulk delete**:
   - `POST /api/v1/finance/invoices/bulk-delete` with 2 invoice IDs → `200 { affected: 2 }`; verify both are gone and 3rd still exists.
   - Unknown ID included → `404`, nothing deleted.

---

## Files to Touch
- `crates/caviar-protocol/src/finance.rs`
- `crates/caviar-storage/src/finance.rs`
- `crates/caviar-core/src/finance.rs`
- `crates/caviar-server/src/finance_api.rs`
- `crates/caviar-server/tests/finance_api_test.rs`
- `web/openapi.json` (generated)
- `web/src/api/schema.d.ts` (generated)
- `web/src/features/finance/BulkEditInvoicesModal.tsx` (new)
- `web/src/features/finance/InvoicesTab.tsx`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun install --frozen-lockfile && bun --bun run gen:api && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
