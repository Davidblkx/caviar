# Task 11: Credit Card Monthly PDF Statement Import Guide & Updated Bank CSV Workflow (Docs)

## Dependencies
- **Task 07** (`transfer_out` & `transfer_in` ledger kinds) and **Task 08** (paying/matching card bill invoices with `transfer_out`).

## Goal
Update `docs/workflows/README.md` with:
1. An upgraded **Bank CSV Import** workflow example that derives `kind` (`expense` / `income` from amount sign, and `transfer_out` / `transfer_in` when the description matches a transfer condition such as the card issuer's name) and avoids fragile row-index fingerprints across overlapping exports.
2. A **Credit Card Monthly PDF Statement Import** guide and starter workflow (monthly PDF parsed via `pdf_reader` → `gemini` → `emit_event` / `finance_create_ledger_row`), documenting the account setup, transfer kinds, overlapping/duplicate safety, and how to handle invoices paid by card without double-counting.

> [!IMPORTANT]
> `crates/caviar-nodes/tests/starter_workflows_doc.rs` parses **every** JSON code block in `docs/workflows/README.md` and validates it against Caviar's live DAG validator in CI. Every workflow JSON block added or edited MUST pass `cargo test -p caviar-nodes --test starter_workflows_doc`!

---

## Detailed Changes

### 1. Update Bank CSV Example in `docs/workflows/README.md` (Section 3)

In Section 3 (`3b. Bank CSV Row Processor`):
1. **Derive `kind` dynamically** instead of hardcoding `"kind": "expense"`:
   - In `shape_row` (`transform` with `eval_expressions: true`):
     - Compute signed `raw_cents` (`to_cents($input.item.Amount)`).
     - Compute positive `amount_cents`: `if(to_cents($input.item.Amount) < 0, -to_cents($input.item.Amount), to_cents($input.item.Amount))`.
     - Compute `kind` using a clear transfer condition (e.g. matching the card issuer or own-account transfer label in `description`, falling back to `expense` for negative amounts and `income` for positive amounts):
       ```json
       "kind": "if(contains(lower($input.item.Description), \"wizink\") || contains(lower($input.item.Description), \"transfer\"), if(to_cents($input.item.Amount) < 0, \"transfer_out\", \"transfer_in\"), if(to_cents($input.item.Amount) < 0, \"expense\", \"income\"))"
       ```
       (Adapt wording/example to be generic and clear, e.g. `"credit card"` / `"own transfer"`.)
2. **Fix overlapping-export fingerprints**:
   - Replace the fragile `{{$input.index}}` suffix in `external_fingerprint` with a stable bank transaction ID field (e.g. `{{$input.item.TransactionId}}`), and add a brief note explaining that if a bank CSV has no transaction ID, you should avoid raw row position (`$input.index`) because overlapping date-range exports shift row numbers — instead number identical `(date, amount, description)` rows per day/statement or use a deterministic statement-scoped key.
3. **Pass `kind` and positive `amount_cents`** into `insert_mapped` and `insert_unmapped` (`finance_create_ledger_row`).

### 2. Add Credit Card Monthly PDF Statement Import Guide & Starter Workflow (`docs/workflows/README.md`, new Section 5)

Add a dedicated section covering the end-to-end credit card setup and monthly PDF statement import:

1. **Setup & Conceptual Guide**:
   - **Account setup**: Create a dedicated **Account** in **Finance → Accounts & cards** for the card issuer (e.g. `"Visa Card"`). All card statement transactions are imported into this account.
   - **How transfers prevent double-counting**:
     - Card purchase (€60 groceries) → Card account, `kind: "expense"` (counts in budgets & Overview).
     - Monthly bill leaves main bank account (€840) → Main account, `kind: "transfer_out"` (excluded from budgets & Overview; can still pay/match the card bill invoice).
     - Payment arrives on card statement (€840) → Card account, `kind: "transfer_in"` (excluded from budgets & Overview).
   - **Invoices paid by card**: Mark the invoice **Paid** by hand (status `paid`, no ledger entry created yet), then **Match** it to the imported card transaction once the monthly statement arrives. Do **not** use "Pay", which would create a duplicate ledger row.
   - **Checking past-month budgets**: Because the PDF statement arrives after the month ends, pick that month in **Finance → Overview** to inspect its Monthly and Yearly budgets once imported.
   - **Safe fingerprints**: Include the statement period/month + occurrence sequence for identical purchases on the same date (`{{statement_month}}|{{date}}|{{amount_cents}}|{{description}}|{{occurrence}}`) so re-importing the same PDF is idempotent.
2. **Starter Workflows (valid `WorkflowInput` JSON verified by `starter_workflows_doc`)**:
   - **5a. Card Statement PDF Importer** (`file_upload` or manual file input → `pdf_reader` → `gemini` extracting `{ statement_month, transactions: [{ date, description, merchant, amount_cents, kind, occurrence }] }` → `emit_event` with `split_array: true` emitting `custom.card_statement_tx`).
   - **5b. Card Statement Transaction Processor** (subscribes to `custom.card_statement_tx` → `finance_create_ledger_row` inserting into the card account with `kind` (`expense` / `income` / `transfer_in`), positive `amount_cents`, and idempotent `external_fingerprint` — letting `finance_create_ledger_row`'s built-in provider-rule lookup assign categories automatically).
   - Verify all node keys, required inputs, expressions, and branches are 100% valid against the current `NodeRegistry` and `EventCatalog`.

### 3. Verify Doc Tests

Run `cargo test -p caviar-nodes --test starter_workflows_doc` and inspect every validated workflow block.

---

## Verification

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd web && bun install --frozen-lockfile && bun --bun run lint && bun --bun run typecheck && bun --bun run build)
```
