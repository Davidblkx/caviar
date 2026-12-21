# Task 03: Invoice Status on Create & Studio Dropdown (#23)

## Dependencies
- None.

## Goal
Let workflows set an invoice's initial manual `status` (`undefined`, `unpaid`, or `cancelled`) directly in `finance_create_invoice`—avoiding a redundant `finance_update_invoice` step right after creation—and add a friendly `StructuredOrRaw` status dropdown in Workflow Studio's `NodeInspector` for both `finance_create_invoice` and `finance_update_invoice`.

---

## Detailed Changes

### 1. Backend: Expose optional `status` in `finance_create_invoice`

`InvoiceInput` already has `pub status: Option<InvoiceStatus>`, `FinanceService::clean_invoice` already validates it via `check_manual_status`, and `db::insert_invoice` already defaults `None` to `InvoiceStatus::Undefined`. Only `CreateInvoice` in `crates/caviar-nodes/src/finance.rs` needs to accept and pass it:

1. **`crates/caviar-nodes/src/finance.rs`**:
   - Extract a small helper shared by `CreateInvoice` and `UpdateInvoice`:
     ```rust
     fn opt_manual_invoice_status(input: &RRValue) -> Result<Option<InvoiceStatus>, String> {
         match opt_enum::<InvoiceStatus>(input, "status")? {
             None => Ok(None),
             Some(
                 s @ (InvoiceStatus::Undefined | InvoiceStatus::Unpaid | InvoiceStatus::Cancelled),
             ) => Ok(Some(s)),
             Some(other) => Err(format!(
                 "status `{}` cannot be set directly: use `undefined`, `unpaid` or `cancelled`",
                 other.as_str()
             )),
         }
     }
     ```
   - In `CreateInvoice`:
     - Update `node_meta!` description to note that `status` defaults to `undefined` and may be set to `undefined`, `unpaid`, or `cancelled`.
     - Add to `inputs()` (placed naturally right after `due_date`, matching `UpdateInvoice`):
       ```rust
       field("status", T::String, "`undefined` (default), `unpaid` or `cancelled`"),
       ```
     - In `run()`:
       - Parse `let status = try_node!(opt_manual_invoice_status(&input));`.
       - Pass `status` into `InvoiceInput { ..., status }` (replacing `status: None`).
   - In `UpdateInvoice::run()`:
     - Reuse `let status = try_node!(opt_manual_invoice_status(&input));` to avoid duplicate match arms.

---

### 2. Frontend: Status dropdown in `NodeInspector.tsx`

1. **`web/src/features/workflows/components/NodeInspector.tsx`**:
   - Follow the exact `StructuredOrRaw` + `<select>` pattern already used for `for_each.on_item_error` (around line 163).
   - Add a branch for `(entry.key === "finance_create_invoice" || entry.key === "finance_update_invoice") && field.name === "status"`:
     - `hint`: `"manual invoice status"`
     - `const raw = typeof node.data.input.status === "string" ? node.data.input.status : "";`
     - `const known = raw === "" || raw === "undefined" || raw === "unpaid" || raw === "cancelled";`
     - Render a `<select className={inputClass} value={known ? raw : "__custom__"} onChange={(e) => setInput("status", e.target.value || undefined)} aria-label="status">` with options:
       - If `!known`: `<option value="__custom__" disabled>{raw.includes("{{") ? `Template: ${raw}` : `Custom: ${raw}`}</option>`
       - `<option value="">{entry.key === "finance_create_invoice" ? "Default (undefined)" : "Keep existing"}</option>`
       - `<option value="undefined">Undefined</option>`
       - `<option value="unpaid">Not Paid (unpaid)</option>`
       - `<option value="cancelled">Cancelled</option>`
     - Because it is wrapped in `StructuredOrRaw`, users can click `{{ }}` to switch to a template/expression such as `{{if(is_after_today(extract.parsed.due_date), "unpaid", "undefined")}}`.

---

### 3. Tests & Documentation

1. **Integration tests in `crates/caviar-nodes/tests/domain_nodes.rs`**:
   - Extend the invoice node tests (or add a dedicated `finance_create_invoice_accepts_manual_status` test) covering:
     - Omitting `status` → created invoice has `status == "undefined"`.
     - `status: "unpaid"` with future `due_date` → created invoice has `status == "unpaid"`.
     - `status: "unpaid"` with past `due_date` → created invoice is returned with `status == "overdue"` (computed dynamically by `get_invoice`).
     - `status: "cancelled"` → created invoice has `status == "cancelled"`.
     - `status: "paid"` (and `"partially_paid"` / `"overdue"`) → step fails with `"cannot be set directly"`.
2. **Docs (`docs/nodes/finance_create_invoice.md`)**:
   - Add `status` to the Inputs table: `` `status` | `string` | No | `"undefined"` | Initial manual status: `"undefined"`, `"unpaid"` (Not Paid; becomes `overdue` past `due_date`), or `"cancelled"`. Payments are recorded with `finance_consolidate_invoice`. ``
   - Update the `ok` branch description so it doesn't claim `status` is always `"undefined"` for a new invoice.
   - Add a short example or tip showing conditional status (e.g. `"status": "{{if(is_after_today(extract.parsed.due_date), \"unpaid\", \"undefined\")}}"`).

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```

Manual / UI checks:
1. Open a workflow in Studio and add/select `finance_create_invoice` → `status` shows the dropdown with *Default (undefined)*, *Undefined*, *Not Paid (unpaid)*, *Cancelled*, and a `{{ }}` button to enter an expression.
2. Select `finance_update_invoice` → `status` shows the same dropdown with *Keep existing* as the blank option.
3. Run a workflow creating an invoice with `status: "unpaid"` → invoice is created directly as Not Paid without needing `finance_update_invoice`.
