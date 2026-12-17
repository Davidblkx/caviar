# Task 03: Easy Provider Rule Creation from Invoices (#10)

## Dependencies
- **Task 02** (`02-apply-provider-rules.md`) — reuses `POST /api/v1/finance/provider-mappings/apply` when "Also apply to uncategorized items" is checked.

## Goal
Make creating `provider → category` rules effortless directly from `/finance?tab=invoices`:
1. **Allow selecting any invoice** in `InvoicesTab.tsx` (including `paid` and `cancelled` rows), while keeping **Reconcile selected** scoped to open invoices in the selection.
2. **Selection bar → "Create rules" modal**: Select 1 or more invoices and click **"Create rules"** to open a modal pre-populated with one row per unique normalized provider from the selection, letting the user review/edit pattern, match mode (`contains` / `exact`), and category, update existing rules or skip rows, and optionally apply the rules to uncategorized invoices & ledger rows right away.
3. **Inline in `InvoiceFormDrawer.tsx`**: When creating or editing an invoice with a provider and category set, show a compact checkbox to also save (or update) a provider rule right on submit.

No new backend endpoints are required — this builds on the existing `/api/v1/finance/provider-mappings` CRUD endpoints and Task 02's `POST /api/v1/finance/provider-mappings/apply`.

---

## Part 1: Broaden Invoice Selection (`web/src/features/finance/InvoicesTab.tsx`)

Update row selection in `web/src/features/finance/InvoicesTab.tsx`:
1. Previously `selectable = rows.filter(isOpen)` and row checkboxes only rendered when `isOpen(i)`.
2. Change selection to include **all visible `rows`**:
   - `const chosen = rows.filter((i) => selected.has(i.id));`
   - `const chosenOpen = chosen.filter(isOpen);`
   - Header select-all checkbox toggles all `rows` (`checked={rows.length > 0 && chosen.length === rows.length}`, `aria-label="Select all invoices"`).
   - Every row renders the checkbox unconditionally.
3. Update the selection action buttons in the toolbar:
   - **Reconcile selected**: show when `chosenOpen.length > 0`:
     ```tsx
     {chosenOpen.length > 0 && (
       <Button icon={Link2} onClick={() => setReconciling(chosenOpen.map((i) => i.id))}>
         Reconcile selected ({chosenOpen.length})
       </Button>
     )}
     ```
   - **Create rules**: show when `chosen.length > 0`:
     ```tsx
     {chosen.length > 0 && (
       <Button icon={Tag} onClick={() => setCreatingRulesFor(chosen)}>
         Create rules
       </Button>
     )}
     ```
     (Import `Tag` or `Wand2` from `lucide-react`.)
4. Keep `useProviderMappings()` loaded in `InvoicesTab` (cached 30s via `STATIC`) so both `CreateRulesModal` and `InvoiceFormDrawer` have instant access to existing rules.

---

## Part 2: `CreateRulesModal` (`web/src/features/finance/CreateRulesModal.tsx`)

Create a focused new component `web/src/features/finance/CreateRulesModal.tsx` using shared `Modal` from `../../components/ui.tsx`.

### Props
```ts
interface Props {
  invoices: Invoice[];
  categories: Category[];
  existingMappings: ProviderMapping[];
  onClose: () => void;
  onSuccess?: () => void; // e.g. clear selection in InvoicesTab
}
```

### Initial Row Derivation (Deduplicated by Normalized Provider)
Group `invoices` by `normalized = inv.provider.trim().toLowerCase()` (preserving first-seen order, skipping empty strings):
- For each unique provider:
  - Check `existingByPattern = new Map(existingMappings.map((m) => [m.provider_pattern, m]))`.
  - Also check if any existing `contains` rule already matches `normalized` (exact match takes priority, else longest `contains` where `normalized.includes(m.provider_pattern)`), so we can display a helpful badge when an exact rule already exists vs a broader `contains` rule already covers it.
  - Default `pattern`: `normalized`
  - Default `match_mode`: `exactRule?.match_mode ?? "contains"`
  - Default `category_id`:
    1. First non-null `category_id` among the selected invoices for this provider, else
    2. `exactRule?.category_id`, else
    3. `""` (unselected — user must pick a category or toggle the row off).
  - Default `include`: `true` if either no exact rule exists yet, OR the invoice has a different `category_id` than the exact rule's `category_id`; `false` (unchecked, still toggleable) if an identical exact rule already maps this pattern to the same category.

### Row UI & Validation
Each row in the modal shows:
- Include checkbox (`checked={row.include}`) — lets the user skip any provider without losing it.
- Pattern text input (`font-mono text-xs`, editable so user can shorten `"edp comercial s.a."` to `"edp"`).
- Match mode `<select>`: `contains` / `exact`.
- Category `<select>` (with placeholder `"Select category…"` if empty).
- Live status pill below/beside the row (computed dynamically as `row.pattern` changes!):
  - Exact match exists in `existingByPattern`: `<Pill tone="amber">Updates existing rule</Pill>` (showing current category name if different, or `<Pill>Already matches</Pill>` if identical).
  - No exact pattern match, but covered by a `contains` rule: subtle muted text `"Covered by contains rule “<pattern>”"`.
  - Duplicate pattern across two checked rows in the modal: inline red error `"Duplicate pattern"`.
  - Checked row with blank pattern or empty category: inline red hint; disables Submit.

### Footer Option & Submission
- Above the footer (or in modal body bottom):
  - Checkbox (checked by default):
    **`Also apply rules to uncategorized invoices & ledger rows`**
    (Uses `POST /api/v1/finance/provider-mappings/apply` with `{ apply_to_invoices: true, apply_to_ledger: true, override_existing: false }`.)
- Empty categories guard: if `categories.length === 0`, show `<EmptyState>Create a category first on the Categories tab.</EmptyState>` and disable Save.
- Submit button: `"Save rules (N)"` (`variant="primary"`, disabled if 0 included rows or any included row is invalid/duplicate).
- On submit inside a single `useFinanceAction().run("create-rules", ...)`:
  1. For each included row:
     - `const normalized = row.pattern.trim().toLowerCase();`
     - Look up `existing = existingByPattern.get(normalized)`.
     - If `existing`: call `PUT /api/v1/finance/provider-mappings/{id}` with `{ provider_pattern: normalized, match_mode: row.match_mode, category_id: row.category_id }`.
     - Else: call `POST /api/v1/finance/provider-mappings` with the same body.
  2. Track `created` and `updated` counts.
  3. If `alsoApply` is checked, call `POST /api/v1/finance/provider-mappings/apply` with `{ apply_to_invoices: true, apply_to_ledger: true, override_existing: false }`.
  4. Show a clear summary toast (e.g., `"Saved 2 rules (updated 4 invoices)"` or `"Created 1 rule, updated 1 rule"`).
  5. Call `onSuccess?.()` and `onClose()`.

---

## Part 3: Inline Rule Checkbox in `InvoiceFormDrawer.tsx`

Update `web/src/features/finance/InvoiceFormDrawer.tsx`:
1. Call `const mappings = useProviderMappings();` inside `InvoiceFormDrawer`.
2. Add local state:
   - `const [saveRule, setSaveRule] = useState(false);`
   - `const [ruleMode, setRuleMode] = useState<MatchMode>("contains");`
3. Derive live rule status from `normalizedProvider = f.provider.trim().toLowerCase()` and `f.category_id`:
   - Find `exactMapping = (mappings.data ?? []).find((m) => m.provider_pattern === normalizedProvider)`.
   - Only display the rule option when `normalizedProvider !== ""` and `f.category_id !== null`:
     - If `exactMapping && exactMapping.category_id === f.category_id`:
       - Show a subtle muted note below the Category/User row: `Provider rule already maps “${normalizedProvider}” to this category.` (no checkbox needed).
     - Otherwise:
       - Show a compact inline row below Category/User:
         - Checkbox: `exactMapping ? "Update provider rule for" : "Also save provider rule for"` + `<code className="font-mono text-bright">{normalizedProvider}</code>`
         - When `saveRule` is checked, render a compact `<select>` right next to it for `contains` / `exact` (defaulting to `exactMapping?.match_mode ?? "contains"`).
4. Inside `save()` (within the same `run("save", ...)` callback):
   - After creating or updating the invoice succeeds:
     - If `saveRule && normalizedProvider && f.category_id && !(exactMapping && exactMapping.category_id === f.category_id)`:
       - Upsert the rule (`PUT` if `exactMapping` exists, otherwise `POST`) with `{ provider_pattern: normalizedProvider, match_mode: ruleMode, category_id: f.category_id }`.
   - Adjust the success toast when a rule was also saved (e.g., `"Invoice updated & rule saved"` / `"Invoice created & rule saved"`).

---

## Tests / Verification Checks

Because this task is frontend-only on top of Task 02's tested API:
1. Verify TypeScript compilation, ESLint, and Vite production build pass cleanly.
2. Manual / UI verification scenarios to double-check in code review:
   - Selecting 3 invoices where 2 share the same provider (different casing, e.g. `"EDP"` and `"edp "`) produces 1 deduplicated row in `CreateRulesModal`.
   - Selecting a `paid` invoice enables `"Create rules"` while hiding `"Reconcile selected"`; selecting 1 open + 1 paid invoice shows `"Reconcile selected (1)"` and `"Create rules"`.
   - Editing pattern in `CreateRulesModal` to match an existing rule dynamically switches the badge to `"Updates existing rule"` and calls `PUT` instead of `POST` (avoiding 409 unique constraint errors).
   - In `InvoiceFormDrawer`, picking a category for a brand-new provider reveals the `"Also save provider rule"` checkbox; saving creates both the invoice and the rule in one action.

---

## Files to Touch
- `web/src/features/finance/InvoicesTab.tsx`
- `web/src/features/finance/CreateRulesModal.tsx` (new)
- `web/src/features/finance/InvoiceFormDrawer.tsx`

## Verification
```bash
(cd web && bun install --frozen-lockfile && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
