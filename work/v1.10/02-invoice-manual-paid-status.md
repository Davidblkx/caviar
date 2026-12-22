# Task 02: Allow Manual `paid` Status on Invoices (#25)

## Dependencies
- None.

## Goal
Allow creating and updating invoices with manual `status: "paid"` (even when no bank ledger payment is linked yet, e.g. when an invoice arrives after already being paid) across the Finance service, workflow nodes (`finance_create_invoice` & `finance_update_invoice`), Studio dropdowns, and Finance UI drawers/modals—while keeping manually-paid invoices reconcilable with bank ledger entries later and keeping `partially_paid` and `overdue` auto-derived.

---

## Detailed Changes

### 1. Backend Storage: `paid_at` on insert & preserve manual `paid` on edit

1. **`crates/caviar-storage/src/finance.rs`**:
   - **`insert_invoice`**:
     - Also set `paid_at` in the `INSERT INTO invoices (...)` statement:
       ```rust
       let status = input.status.unwrap_or(InvoiceStatus::Undefined);
       let paid_at = (status == InvoiceStatus::Paid).then(|| fmt_ts(now));
       ```
       Include `paid_at` in the column list and bind `paid_at` so newly created `paid` invoices have a `paid_at` timestamp matching paid invoices elsewhere.
   - **`recompute_invoice_status`**:
     - Update the signature to take `keep_manual_paid: bool` (or a small enum `RecomputeMode`):
       ```rust
       pub async fn recompute_invoice_status(
           conn: &mut Conn,
           id: Uuid,
           now: DateTime<Utc>,
           keep_manual_paid: bool,
       ) -> Res<Option<(InvoiceStatus, InvoiceStatus)>>
       ```
     - In the status derivation when `paid == 0`:
       ```rust
       let new = if paid > 0 && paid >= amount {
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
       ```
     - Keep the `new_paid_at` logic intact:
       - `(InvoiceStatus::Paid, Some(existing)) => Some(existing)`
       - `(InvoiceStatus::Paid, None) => Some(fmt_ts(now))`
       - `_ => None` (clears `paid_at` when transitioning away from `paid`).
     - Update the doc comment on `recompute_invoice_status` to explain `keep_manual_paid`:
       - `true` on manual edits (`update_invoice`, `bulk_update_invoices`) so a manually-paid invoice stays `paid` when its fields are edited.
       - `false` when payment links change (`pay_invoice`, `reconcile`, `unlink_reconciliation`, `delete_ledger_row`) so unlinking/deleting the last linked payment still reverts the invoice to `undefined` and clears `paid_at`.

---

### 2. Backend Service & Nodes: Permit `InvoiceStatus::Paid` as manual status

1. **`crates/caviar-core/src/finance.rs`**:
   - **`check_manual_status`**:
     - Only reject `InvoiceStatus::PartiallyPaid | InvoiceStatus::Overdue`:
       ```rust
       fn check_manual_status(status: Option<InvoiceStatus>) -> Res<()> {
           if let Some(status @ (InvoiceStatus::PartiallyPaid | InvoiceStatus::Overdue)) = status {
               return Err(FinanceError::Invalid(format!(
                   "status `{}` is derived automatically: set undefined, unpaid, paid or cancelled",
                   status.as_str()
               )));
           }
           Ok(())
       }
       ```
   - **`update_invoice`**:
     - Load `current = Self::load_invoice(&mut tx, id, today).await?` before `db::update_invoice` (remember `current.status` can be `Overdue` if computed, or we can check `current.status` / `current.paid_cents`):
       - If `input.status.is_some() && current.paid_cents > 0` → return `FinanceError::Conflict("cannot manually change status of an invoice with linked payments".into())` (unchanged).
     - Call `db::recompute_invoice_status(&mut tx, id, now, true)` so manual `paid` is preserved and gets `paid_at` populated (or cleared if switched away from `paid`).
     - Emit `entity_event(invoice_change_event(current.status, new), &dto)`! Using `current.status` (captured *before* `db::update_invoice` overwrote the column) ensures manually transitioning an invoice from `undefined`/`unpaid`/`overdue` to `paid` properly emits `finance.invoice.paid`, while editing fields on an already-`paid` invoice emits `finance.invoice.updated`.
   - **`bulk_update_invoices`**:
     - Call `db::recompute_invoice_status(&mut tx, id, now, true)` when `patch.status.is_some()`.
   - **`pay_invoice`, `reconcile`, `unlink_reconciliation`, `delete_ledger_row`**:
     - Pass `keep_manual_paid = false` to `db::recompute_invoice_status(&mut tx, ..., false)`.
     - Verify `pay_invoice` and `reconcile` work on a manually-paid invoice (`status == Paid`, `paid_cents == 0`):
       - `pay_invoice` checks `invoice.status == Cancelled` and `remaining = amount_cents - paid_cents > 0` → works!
       - `reconcile` checks `invoice.status == Cancelled` → works!
       - If a user reconciles a manually-paid invoice with a full payment, `paid >= amount` keeps it `paid` and preserves its existing `paid_at`. If they later unlink that payment, `keep_manual_paid = false` reverts it to `undefined` (consistent with unlinking any payment).
2. **`crates/caviar-nodes/src/finance.rs`**:
   - **`opt_manual_invoice_status`**:
     - Only reject `InvoiceStatus::PartiallyPaid | InvoiceStatus::Overdue`:
       ```rust
       fn opt_manual_invoice_status(input: &RRValue) -> Result<Option<InvoiceStatus>, String> {
           match opt_enum::<InvoiceStatus>(input, "status")? {
               Some(other @ (InvoiceStatus::PartiallyPaid | InvoiceStatus::Overdue)) => Err(format!(
                   "status `{}` cannot be set directly: use `undefined`, `unpaid`, `paid` or `cancelled`",
                   other.as_str()
               )),
               status => Ok(status),
           }
       }
       ```
   - Update `node_meta!` descriptions and `status` field descriptions on both `CreateInvoice` and `UpdateInvoice` to list `undefined`, `unpaid`, `paid` or `cancelled`.

---

### 3. Frontend: Finance UI & Workflow Studio

1. **`web/src/features/finance/financeData.ts`**:
   - Extend `MANUAL_STATUSES`:
     ```ts
     export const MANUAL_STATUSES = ["undefined", "unpaid", "paid", "cancelled"] as const satisfies readonly InvoiceStatus[];
     ```
2. **`web/src/features/finance/InvoiceFormDrawer.tsx`**:
   - Update `manualStatus`:
     ```ts
     function manualStatus(status: InvoiceStatus | undefined): ManualStatus {
       if (status === "paid") return "paid";
       if (status === "cancelled") return "cancelled";
       if (status === "unpaid" || status === "overdue") return "unpaid";
       return "undefined";
     }
     ```
   - Update the Status field `hint`:
     `"Paid can be set manually when no ledger payment is linked; partially paid follows from linked statements, and overdue applies to Not Paid invoices past due date."`
3. **`web/src/features/finance/BulkEditInvoicesModal.tsx`**:
   - Automatically picks up `"paid"` from `MANUAL_STATUSES`! Verify no hardcoded status assumptions need adjustment (it already disables status changes when `paidCount > 0` based on `i.paid_cents > 0`, which means invoices with *linked* payments are still protected while manually-paid invoices with `paid_cents === 0` can be bulk-updated).
4. **`web/src/features/finance/InvoicesTab.tsx`**:
   - Keep manually-paid invoices reconcilable from the table:
     - Currently:
       ```tsx
       {isOpen(i) && (
         <Button size="sm" icon={Wallet} onClick={() => setReconciling([i.id])}>Pay / reconcile</Button>
       )}
       {!isOpen(i) && i.allocations.length > 0 && (
         <Button size="sm" variant="ghost" icon={Link2} onClick={() => setReconciling([i.id])} aria-label={`Payments of ${i.provider}`} title="Linked payments" />
       )}
       ```
     - Extend the `!isOpen(i)` icon button so manually-paid invoices (`i.status === "paid" && i.allocations.length === 0`) ALSO show the compact ghost `Link2` button:
       ```tsx
       {!isOpen(i) && (i.allocations.length > 0 || i.status === "paid") && (
         <Button
           size="sm"
           variant="ghost"
           icon={Link2}
           onClick={() => setReconciling([i.id])}
           aria-label={i.allocations.length > 0 ? `Payments of ${i.provider}` : `Link payment to ${i.provider}`}
           title={i.allocations.length > 0 ? "Linked payments" : "Link ledger payment"}
         />
       )}
       ```
5. **`web/src/features/finance/ConsolidationDrawer.tsx`**:
   - When opening `ConsolidationDrawer` for a single manually-paid invoice (`open.length === 1 && open[0]!.status === "paid"`), default `mode` to `"match"` instead of `"pay"` (since the invoice is already marked paid and the user typically wants to match it to an existing bank debit, while still keeping the `"Pay & create ledger entry"` tab available because `canPay` is `true`).
6. **`web/src/features/workflows/components/NodeInspector.tsx`**:
   - In the `(entry.key === "finance_create_invoice" || entry.key === "finance_update_invoice") && field.name === "status"` branch (around lines 193–228):
     - Update `known`:
       `const known = raw === "" || raw === "undefined" || raw === "unpaid" || raw === "paid" || raw === "cancelled";`
     - Add `<option value="paid">Paid</option>` between `unpaid` and `cancelled`.

---

### 4. Tests & Documentation

1. **`crates/caviar-nodes/tests/domain_nodes.rs`**:
   - Update `finance_create_invoice_accepts_manual_status`:
     - Add `(json!("paid"), "2099-01-31", "paid")` and `(json!("paid"), "2020-01-31", "paid")` to the accepted cases, asserting `created["paid_at"].is_string()` and `created["paid_cents"] == 0`.
     - Remove `"paid"` from the rejected loop (keep `["partially_paid", "overdue"]`).
   - Add assertions (or a companion test) for `finance_update_invoice`:
     - Updating an existing invoice's description/provider on a manually-paid invoice preserves `status == "paid"` and its original `paid_at`.
     - Updating an invoice with no payments to `status: "paid"` sets `status == "paid"` and populates `paid_at`, and changing it back to `"unpaid"` clears `paid_at`.
     - Updating `status` on an invoice that HAS linked payments still fails with a conflict.
2. **`crates/caviar-server/tests/finance_api_test.rs`**:
   - Update the derived-status rejection test (around line 272) from `["paid", "partially_paid", "overdue"]` to `["partially_paid", "overdue"]`.
   - Add API test coverage for:
     - `POST /api/v1/finance/invoices` with `status: "paid"` → `201`, `status == "paid"`, `paid_at` is set, `paid_cents == 0`, not counted in `open_invoice_stats` / `upcoming_invoices`.
     - `PUT /api/v1/finance/invoices/{id}` editing provider on a manually-paid invoice keeps `status == "paid"` and `paid_at`.
     - `PUT /api/v1/finance/invoices/{id}` switching to `"paid"` sets `paid_at`; switching back to `"undefined"` clears `paid_at`.
     - `POST /api/v1/finance/invoices/reconcile` works on a manually-paid invoice, and unlinking that payment still reverts to `"undefined"` with `paid_at: null`.
     - Update the bulk-update test (around line 1248): replace `(json!({ "invoice_ids": ids, "status": "paid" }), 422)` with `status: "overdue"` (or `"partially_paid"`) for the 422 case, and test bulk-setting `status: "paid"` on unpaid invoices succeeds (and still fails with 409 when any selected invoice has linked payments).
3. **Documentation**:
   - **`docs/nodes/finance_create_invoice.md`**: Update `status` input row to allow `"paid"` (for invoices received after payment; payments can still be reconciled later with `finance_consolidate_invoice`), rejecting only `"partially_paid"` and `"overdue"`.
   - **`docs/nodes/finance_update_invoice.md`**: Update intro and `status` input row similarly.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / UI checks:
1. In Workflow Studio, select `finance_create_invoice` and `finance_update_invoice` → confirm the `status` dropdown includes **Paid**.
2. Run a workflow creating an invoice with `status: "paid"` → succeeds without error, invoice shows **Paid** with `paid_at` set.
3. In **Finance → Invoices**:
   - Confirm creating/editing an invoice in `InvoiceFormDrawer` allows selecting **Paid** (when no payments are linked) and bulk-editing allows setting **Paid**.
   - Confirm a manually-paid invoice shows the link icon in the Actions column and opens `ConsolidationDrawer` on the **Match existing ledger entry** tab so a bank statement can be linked later.
   - Confirm editing the description of a manually-paid invoice keeps it **Paid**.
