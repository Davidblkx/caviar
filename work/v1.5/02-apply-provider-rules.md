# Task 02: Reapply Provider Category Rules (#9)

## Dependencies
None.

## Goal
Allow users on `/finance?tab=categories` to retroactively reapply all `provider → category` rules to existing invoices and/or ledger rows:
1. Backend endpoint `POST /api/v1/finance/provider-mappings/apply` that evaluates current provider rules against invoices (matching `provider`) and/or ledger rows (matching `merchant`, then `description`).
2. Options:
   - `apply_to_invoices` (default `true`)
   - `apply_to_ledger` (default `true`)
   - `override_existing` (default `false`): when `false`, only rows with `category_id IS NULL` are updated; when `true`, rows that match a rule are updated to that rule's category (rows matching **no** rule always keep their current category).
3. Frontend **"Apply rules"** button in the `Provider → category rules` card header on `CategoriesMappingsTab.tsx`, opening a compact `Modal` with checkboxes for Invoices, Ledger rows, and Override existing categories, showing a clear toast summary of updated counts.

---

## Part 1: Protocol DTOs (`crates/caviar-protocol/src/finance.rs`)

Add request and response DTOs in the `// --- provider mappings` section:

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ApplyProviderMappingsRequest {
    /// Update invoices whose `provider` matches a rule.
    #[serde(default = "default_true")]
    pub apply_to_invoices: bool,
    /// Update ledger rows whose `merchant` (or fallback `description`) matches a rule.
    #[serde(default = "default_true")]
    pub apply_to_ledger: bool,
    /// When `false` (default), only rows without a category (`category_id IS NULL`) are updated.
    /// When `true`, rows with an existing category are overwritten if a rule matches; rows
    /// matching no rule keep their current category.
    #[serde(default)]
    pub override_existing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ApplyProviderMappingsResponse {
    pub invoices_updated: u64,
    pub ledger_rows_updated: u64,
}
```

---

## Part 2: Storage & Rule-Matching Logic (`crates/caviar-storage/src/finance.rs` & `crates/caviar-core/src/finance.rs`)

### Matching Rules Consistency
Reuse the **exact same matching precedence** as `lookup_mapping`:
1. Normalize candidate text with `normalize_provider(text)` (`text.trim().to_lowercase()`).
2. Ignore empty normalized strings.
3. Exact match (`match_mode == MatchMode::Exact && m.provider_pattern == normalized`) wins over `contains`.
4. Among `contains` rules (`!m.provider_pattern.is_empty() && normalized.contains(&m.provider_pattern)`), the **longest `provider_pattern`** wins (tie-breaker: lexicographically smallest `provider_pattern`, matching `ORDER BY length(m.provider_pattern) DESC, m.provider_pattern`).
5. For **invoices**: match `invoice.provider`.
6. For **ledger rows**: match `ledger_row.merchant` first (if `Some` and non-empty); if no rule matches, fall back to `ledger_row.description` (matching `create_ledger_row`).

### Implementation Approach (Single Transaction, In-Memory Mapping Lookup)
Instead of issuing N+1 `lookup_category` SQL queries per row, load all mappings once inside the write transaction (`db::list_mappings(&mut tx).await?`), sort/index them in Rust into `(exact_map, contains_sorted_desc)` with a pure helper `match_provider(mappings, normalized) -> Option<Uuid>`, and then:

In `crates/caviar-storage/src/finance.rs`, add lightweight helpers:
- `pub async fn list_invoice_category_candidates(conn: &mut Conn, only_empty: bool) -> Res<Vec<(Uuid, String, Option<Uuid>)>>`
  - Query `SELECT id, provider, category_id FROM invoices` (adding `WHERE category_id IS NULL` when `only_empty` is `true`).
- `pub async fn update_invoice_category(conn: &mut Conn, id: Uuid, category_id: Uuid, now: DateTime<Utc>) -> Res<()>`
  - `UPDATE invoices SET category_id = ?, updated_at = ? WHERE id = ?`
- `pub async fn list_ledger_category_candidates(conn: &mut Conn, only_empty: bool) -> Res<Vec<(Uuid, Option<String>, String, Option<Uuid>)>>`
  - Query `SELECT id, merchant, description, category_id FROM ledger_rows` (adding `WHERE category_id IS NULL` when `only_empty` is `true`).
- `pub async fn update_ledger_category(conn: &mut Conn, id: Uuid, category_id: Uuid, now: DateTime<Utc>) -> Res<()>`
  - `UPDATE ledger_rows SET category_id = ?, updated_at = ? WHERE id = ?`

In `crates/caviar-core/src/finance.rs`:
- Add `pub async fn apply_provider_mappings(&self, req: ApplyProviderMappingsRequest) -> Res<ApplyProviderMappingsResponse>`:
  1. Validate that at least one of `req.apply_to_invoices || req.apply_to_ledger` is `true`; otherwise return `Err(FinanceError::Invalid("select at least one target (invoices or ledger rows)".into()))`.
  2. Begin write transaction `let mut tx = self.begin().await?;` and capture `let now = time::now();`.
  3. Load `let mappings = db::list_mappings(&mut tx).await?;`.
     - If `mappings.is_empty()`, commit/drop and return `{ invoices_updated: 0, ledger_rows_updated: 0 }`.
  4. Build an in-memory matcher (unit-tested to match `db::lookup_mapping` semantics identically: exact wins, then longest `contains`, then lexicographical `provider_pattern`).
  5. If `req.apply_to_invoices`:
     - Fetch candidates with `only_empty = !req.override_existing`.
     - For each `(id, provider, current_cat)`:
       - Resolve `matched = matcher.resolve(&normalize_provider(&provider))`.
       - Only update when `let Some(new_cat) = matched` **and** `current_cat != Some(new_cat)` (do not count no-op writes where the category is already identical, and never clear `current_cat` when `matched` is `None`).
       - Call `db::update_invoice_category(&mut tx, id, new_cat, now).await?` and increment `invoices_updated`.
  6. If `req.apply_to_ledger`:
     - Fetch candidates with `only_empty = !req.override_existing`.
     - For each `(id, merchant, description, current_cat)`:
       - Resolve `merchant` first if `Some`, falling back to `description` (identical to `create_ledger_row`).
       - Only update when `let Some(new_cat) = matched` **and** `current_cat != Some(new_cat)`.
       - Call `db::update_ledger_category(&mut tx, id, new_cat, now).await?` and increment `ledger_rows_updated`.
  7. Call `self.finish(tx, &MutationCtx::api(), &[]).await?;` — commits atomically and emits a single `domain.changed { domain: "finance" }` SSE event without flooding per-row workflow events.
  8. Return `ApplyProviderMappingsResponse { invoices_updated, ledger_rows_updated }`.

---

## Part 3: HTTP Route (`crates/caviar-server/src/finance_api.rs`)

Add handler and register route in `finance_api::routes()` (note: register `/finance/provider-mappings/apply` cleanly alongside `/finance/provider-mappings`):

```rust
#[utoipa::path(
    post,
    path = "/finance/provider-mappings/apply",
    tag = "finance",
    request_body = ApplyProviderMappingsRequest,
    responses(
        (status = 200, body = ApplyProviderMappingsResponse),
        (status = 422, body = ApiErrorResponse)
    )
)]
async fn apply_mappings(
    State(state): State<AppState>,
    _: RequireFull,
    ApiJson(req): ApiJson<ApplyProviderMappingsRequest>,
) -> ApiResult<Json<ApplyProviderMappingsResponse>> {
    Ok(Json(state.finance.apply_provider_mappings(req).await?))
}
```

Register `.routes(routes!(apply_mappings))` in `finance_api::routes()`.

---

## Part 4: OpenAPI & Frontend (`web/src/features/finance/CategoriesMappingsTab.tsx`)

1. Regenerate OpenAPI schema and TypeScript types:
   ```bash
   cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
   (cd web && bun --bun run gen:api)
   ```

2. Update `MappingsCard` in `web/src/features/finance/CategoriesMappingsTab.tsx`:
   - Import `Wand2` (or `Play` / `Sparkles`) from `lucide-react` and `Modal` from `../../components/ui.tsx`.
   - Pass an `actions` prop to `<Card title="Provider → category rules" actions={...} bodyClassName="">`:
     - Render `<Button size="sm" icon={Wand2} disabled={mappings.length === 0} onClick={() => setApplyOpen(true)}>Apply rules</Button>`.
   - Render `<ApplyRulesModal />` (using shared `Modal` from `../../components/ui.tsx`) when `applyOpen` is `true`:
     - Local state:
       - `applyToInvoices` (default `true`)
       - `applyToLedger` (default `true`)
       - `overrideExisting` (default `false`)
     - Clear checkboxes:
       - **Apply to invoices** (`Matches against invoice provider`)
       - **Apply to ledger rows** (`Matches against merchant, falling back to description`)
       - Divider + **Override existing categories** (`Reassign items that already have a category when a rule matches. Items with no matching rule keep their current category.`)
     - Footer buttons:
       - `Cancel` (`variant="ghost"`)
       - `Apply rules` (`variant="primary"`, `busy={busy === "apply"}`, `disabled={!applyToInvoices && !applyToLedger}`)
     - On submit:
       - Call `POST /api/v1/finance/provider-mappings/apply` via `useFinanceAction().run("apply", ...)`.
       - Show a helpful toast summarizing exact counts, e.g.:
         - If both 0: `"No items needed updating"`
         - Otherwise: `"Updated 3 invoices and 5 ledger rows"` (using singular/plural cleanly and omitting targets that weren't selected).
       - Close the modal on success (`useFinanceAction` automatically invalidates all `["finance"]` queries).

---

## Tests to Write

1. **Unit tests in `crates/caviar-core/src/finance.rs`**:
   - Matcher precedence: `exact` beats `contains`, longer `contains` beats shorter `contains`, case-insensitive & trimmed, empty pattern/text ignored.
2. **HTTP integration tests in `crates/caviar-server/tests/finance_api_test.rs`**:
   - Create two categories (`Utilities`, `Internet`) and rules (`edp` contains → `Utilities`, `vodafone` exact → `Internet`).
   - Create invoices and ledger rows: some uncategorized matching a rule, some already categorized matching a different rule, some already categorized matching NO rule, and some already having the matching rule's category.
   - `POST /api/v1/finance/provider-mappings/apply` with `{ apply_to_invoices: true, apply_to_ledger: true, override_existing: false }`:
     - Only uncategorized matching items are updated; already-categorized items remain untouched; counts match exact number of changed rows.
   - Repeat with `override_existing: true`:
     - Categorized items matching a different rule are updated; items already having the same category are NOT double-counted; items matching NO rule **keep** their existing category.
   - Target filtering: `{ apply_to_invoices: true, apply_to_ledger: false }` leaves ledger rows untouched; `{ apply_to_invoices: false, apply_to_ledger: false }` returns `422`.

---

## Files to Touch
- `crates/caviar-protocol/src/finance.rs`
- `crates/caviar-storage/src/finance.rs`
- `crates/caviar-core/src/finance.rs`
- `crates/caviar-server/src/finance_api.rs`
- `crates/caviar-server/tests/finance_api_test.rs`
- `web/openapi.json` (generated)
- `web/src/api/schema.d.ts` (generated)
- `web/src/features/finance/CategoriesMappingsTab.tsx`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p caviar-server --bin export_openapi -- --out web/openapi.json
(cd web && bun install --frozen-lockfile && bun --bun run gen:api && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
