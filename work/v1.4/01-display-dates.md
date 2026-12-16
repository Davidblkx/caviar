# Task 01: Display Dates as `YYYY-MM-DD` (and `YYYY-MM-DD HH:mm`)

## Dependencies
None.

## Goal
Replace browser-locale date/time formatting (`toLocaleDateString` / `toLocaleString`) with consistent ISO-style formatting across the entire web UI:
- `formatDate(...)` → `YYYY-MM-DD`
- `formatDateTime(...)` → `YYYY-MM-DD HH:mm` (24-hour, browser local timezone)
- Keep `relativeTime(...)` (`3m ago`, `in 2h`) and native `<input type="date">` elements unchanged.

---

## Part 1: Formatting Helpers (`web/src/lib/format.ts`)

Update `formatDate` and `formatDateTime` in `web/src/lib/format.ts`:

```ts
const PLAIN_DATE_RE = /^\d{4}-\d{2}-\d{2}$/;

function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

function localYmd(d: Date): string {
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

export function formatDateTime(iso: string | null | undefined): string {
  if (!iso) return "—";
  // Plain calendar date passed to formatDateTime: avoid TZ shift and return YYYY-MM-DD 00:00 or YYYY-MM-DD.
  if (PLAIN_DATE_RE.test(iso)) return iso;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return `${localYmd(d)} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

export function formatDate(iso: string | null | undefined): string {
  if (!iso) return "—";
  // Plain dates (YYYY-MM-DD) are calendar days: return unchanged without timezone shift.
  if (PLAIN_DATE_RE.test(iso)) return iso;
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : localYmd(d);
}
```

### Edge Cases to Preserve
- `null`, `undefined`, or `""` → `"—"`.
- Plain `"2026-12-16"` → `"2026-12-16"` verbatim (never shifted by timezone).
- Full RFC 3339 / ISO timestamps (e.g. `"2026-12-16T01:08:59Z"` or `"2026-12-16T01:08:59+02:00"`) → formatted in the **browser's local timezone** using `getFullYear()`, `getMonth() + 1`, `getDate()`, `getHours()`, `getMinutes()` zero-padded to 2 digits (4 digits for year if needed via `String(d.getFullYear()).padStart(4, "0")`).
- Unparseable strings → returned unchanged (matching current behavior).

---

## Part 2: Audit All Date Displays & Fixed-Width Containers

1. Search `web/src/` for any direct calls to `toLocaleDateString`, `toLocaleString`, `toLocaleTimeString`, or `Intl.DateTimeFormat` and verify none are bypassing `formatDate` / `formatDateTime`.
   - Do **not** touch `relativeTime` (`Intl.RelativeTimeFormat`) or currency formatting (`Intl.NumberFormat`).
2. Check tight fixed-width date spans where `"2026-12-16"` (10 monospace/proportional chars) could wrap or clip:
   - `web/src/features/finance/ConsolidationDrawer.tsx` (lines ~268 and ~318): currently uses `w-20 shrink-0` — widen to `w-24 shrink-0 whitespace-nowrap tabular-nums` (or `font-mono text-[11px]`) so `YYYY-MM-DD` always fits cleanly on one line.
   - Check `web/src/features/packages/PackageCardOrRow.tsx`, `web/src/features/finance/InvoicesTab.tsx`, `web/src/features/finance/LedgerTab.tsx`, `web/src/features/jobs/HistoryTable.tsx`, `web/src/features/settings/DedupKeysTab.tsx`, and `web/src/features/settings/ApiTokensTab.tsx` to ensure dates don't wrap awkwardly (add `tabular-nums` / `whitespace-nowrap` where helpful).

---

## Tests / Verification Checks

Verify `formatDate` and `formatDateTime` directly (e.g. via `node --experimental-strip-types -e ...` or a quick check script not left committed):
1. `formatDate(null)` → `"—"`, `formatDate("")` → `"—"`.
2. `formatDate("2026-01-05")` → `"2026-01-05"`.
3. `formatDate("2026-01-05T12:00:00Z")` → `"2026-01-05"`.
4. `formatDateTime("2026-01-05T09:04:55Z")` → matches `/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$/` (24h local time).
5. `formatDate("not-a-date")` → `"not-a-date"`.

---

## Files to Touch
- `web/src/lib/format.ts`
- `web/src/features/finance/ConsolidationDrawer.tsx`
- Any other UI component found during the audit with tight fixed-width date columns or stray locale date calls.

## Verification
```bash
cd web && npm run typecheck && npm run lint && npm run build
```
