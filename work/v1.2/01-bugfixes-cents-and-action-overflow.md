# Task 01: Bugfixes — `to_cents` Parsing & Action Needed Message Overflow

## Dependencies
None.

## Goal
Fix two production bugs reported after launch:
1. **`to_cents` punctuation bug**: `parse_cents` in `crates/caviar-core/src/expr.rs` turns strings with an extra/trailing period (e.g. `"11.99€."` or `"Total: 11.99."`) into `119900` cents (`1199.00€`) because it counts two `.` characters and treats them as thousands separators. Also clarify `to_cents` / `amount_cents` documentation so users avoid double-converting integers already in cents.
2. **Action Needed message overflow**: Long unbroken strings (URLs, JSON, tokens) in `ActionCard` and Studio's inline `DebugPanel` user prompt overflow horizontally outside the card body.

---

## Part 1: `to_cents` (`crates/caviar-core/src/expr.rs`)

### Current Behavior
In `crates/caviar-core/src/expr.rs:809-863`, `parse_cents(raw: &str)`:
- Keeps all `'0'..='9' | '.' | ','` in `cleaned` and strips currency symbols/letters/whitespace.
- If `raw` is `"11.99€."`, `cleaned` becomes `"11.99."`.
- Line 835 checks `cleaned.matches('.').count()`: since it is `2` (not `1`), line 838 falls into `_ => (cleaned.as_str(), "")`, stripping all dots and treating `"1199"` as whole euros → `119900` cents (`1199.00€`).
- Similarly, a leading dot or trailing comma (e.g. `"11,99€,"` or `"Total. 11.99"`) misparses as whole units × 100.

### Required Changes
1. In `parse_cents(raw: &str)` (`crates/caviar-core/src/expr.rs`):
   - Trim leading and trailing non-digit punctuation (specifically trailing `.` and `,` from `cleaned`, and leading `.`/`,` if followed by another separator or not immediately before digits in a decimal like `.99`).
   - Specifically:
     - First strip trailing `.` and `,` from `cleaned` (`let cleaned = cleaned.trim_end_matches(['.', ',']);`).
     - Validate thousands-grouping semantics when a separator repeats (`count > 1`): only treat repeated separators as thousands grouping if **every** group after the first has **exactly 3 digits** (e.g. `1.234.567` or `1,234,567`). Otherwise return `Err(bad())` instead of silently multiplying by 100!
     - Also handle mixed separators cleanly: if both `.` and `,` appear, the last separator is the decimal separator (must appear once, and all earlier occurrences of the other separator must separate 3-digit groups).
     - Example: `"11.99€."` → `cleaned` becomes `"11.99"` → `1199` cents.
     - Example: `"1.234.567"` → valid thousands grouping → `123456700` cents.
     - Example: `"Total. 11.99"` → `cleaned` is `".11.99"` → after trimming leading non-digit if followed by digits+sep or rejecting malformed repeated dots, does not silently become `119900`.
2. Update node field description in `crates/caviar-nodes/src/finance.rs:155`:
   - Clarify `amount_cents` description: `"Total in integer cents (e.g. 1199 for 11.99€ — do not call to_cents twice)"`.
3. Add comprehensive unit tests in `crates/caviar-core/src/expr.rs` `#[cfg(test)]`:
   - `to_cents("11.99€")` → `1199`
   - `to_cents("11.99€.")` → `1199`
   - `to_cents("11,99 €")` → `1199`
   - `to_cents("11,99€,")` → `1199`
   - `to_cents("€ 1.234,56")` → `123456`
   - `to_cents("1,234.56")` → `123456`
   - `to_cents("1.234.567")` → `123456700`
   - `to_cents("11.99.5")` → `Err(...)` (must NOT silently produce `1199500`)
   - `to_cents(11.99)` (float) → `1199`
   - `to_cents(12)` (int) → `1200`

---

## Part 2: Action Needed Message Overflow (`web/`)

### Current Behavior
- `web/src/components/ui.tsx:70`: `Card` body wrapper is `<div className="min-h-0 flex-1 p-4">` (missing `min-w-0`).
- `web/src/features/action-needed/ActionCard.tsx:71`: inner flex container is `<div className="flex flex-col gap-3">` (missing `min-w-0`).
- `web/src/features/action-needed/ActionCard.tsx:82`: `<p className="text-[13px] whitespace-pre-wrap text-bright">{prompt.message}</p>` — `whitespace-pre-wrap` does not break long unbroken strings (URLs, JSON, tokens).
- `web/src/features/workflows/components/DebugPanel.tsx:618`: `<p className="mt-0.5 whitespace-pre-wrap text-primary">{prompt.message}</p>` has the same issue.

### Required Changes
1. **`web/src/components/ui.tsx`**:
   - On `Card`'s body wrapper (line 70), add `min-w-0`:
     `className="min-h-0 min-w-0 flex-1 p-4"`.
2. **`web/src/features/action-needed/ActionCard.tsx`**:
   - On the inner flex container (line 71), add `min-w-0`:
     `className="flex min-w-0 flex-col gap-3"`.
   - On the message `<p>` (line 82), add `[overflow-wrap:anywhere] max-h-96 overflow-y-auto`:
     `className="max-h-96 overflow-y-auto text-[13px] whitespace-pre-wrap [overflow-wrap:anywhere] text-bright"`.
   - Also check any `prompt.details` / `links` rendered inside `ActionCard` and ensure their containers have `min-w-0` and `[overflow-wrap:anywhere]` or `break-words` so long URLs or error text cannot overflow either.
3. **`web/src/features/workflows/components/DebugPanel.tsx`**:
   - On line 618, update the prompt message `<p>` to include `[overflow-wrap:anywhere] max-h-60 overflow-y-auto`:
     `className="mt-0.5 max-h-60 overflow-y-auto whitespace-pre-wrap [overflow-wrap:anywhere] text-primary"`.

---

## Files to Touch
- `crates/caviar-core/src/expr.rs`
- `crates/caviar-nodes/src/finance.rs`
- `web/src/components/ui.tsx`
- `web/src/features/action-needed/ActionCard.tsx`
- `web/src/features/workflows/components/DebugPanel.tsx`

## Verification
```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd web && npm run build
```
