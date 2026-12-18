# Task 07: Ticket/Events UI — `/events` Page, Event Form Drawer & 1-Click Ticket/QR Viewer (#16)

## Dependencies
- **Task 05** (`05-tickets-events-backend.md`) — provides `/api/v1/tickets/events/*` endpoints, DTOs, and generated `web/src/api/schema.d.ts`.

## Goal
Build the complete `/events` management experience, scannable QR code renderer, 1-click ticket viewer modal (reused by Dashboard in Task 08), and event/ticket form drawer:
1. Install `qrcode` + `@types/qrcode` in `web/` using **Bun** (`bun add qrcode && bun add -D @types/qrcode`).
2. Add frontend type aliases (`web/src/api/types.ts`), query/mutation hooks (`web/src/api/queries.ts` using `queryKey: ["tickets", ...]` for automatic SSE refresh), and status badge colors (`web/src/components/StatusBadge.tsx`).
3. Create reusable components under `web/src/features/tickets/`:
   - `ticketMeta.ts`: category labels/icons, countdown formatting (`"Today"`, `"Tomorrow"`, `"In 5 days"`, `"3 days ago"`), date/time formatting (`"Fri, 18 Dec · 20:30"`).
   - `QrCodeSvg.tsx`: synchronous, vector-crisp React `<svg>` QR renderer built from `QRCode.create(...)` (no `dangerouslySetInnerHTML`!), rendered on a high-contrast white quiet-zone card (`bg-white p-3 rounded-md`) so scanners work reliably on Caviar's dark theme.
   - `TicketViewerModal.tsx`: 1-click ticket viewer usable from both `/events` and `/` Dashboard — supports switching between attached tickets and renders:
     - **`file`**: inline image (`<img>`) or PDF (`<iframe>` with `navigator.pdfViewerEnabled` fallback) via `/api/v1/files/{file_id}` + Open/Download link.
     - **`qr`**: large scannable `<QrCodeSvg />` + label/seat + copyable raw code payload.
     - **`link`**: prominent external `"Open ticket link"` button (`target="_blank" rel="noopener noreferrer"`) + URL display + Copy link button.
   - `EventFormDrawer.tsx`: create/edit drawer for all event fields (title, category, status, date, start time, end date/time, location, URL, owner `<UserSelect />`, linked invoice `<InvoicePicker />`, notes) + inline **Tickets** editor supporting adding, reordering, and removing `file` (via `<FileDropZone />` uploaded to `/api/v1/files`), `qr` (payload input + live mini `<QrCodeSvg />` preview), and `link` tickets.
4. Create `web/src/pages/EventsPage.tsx`, wire `/events` in `web/src/App.tsx`, and add **"Events"** to `NAV_ITEMS` in `web/src/components/AppShell.tsx`.

---

## Part 1: Install QR Library & Add API Types / Queries

### 1. Install `qrcode` via Bun
```bash
(cd web && bun add qrcode && bun add -D @types/qrcode)
```
*(Never use `npm` or generate `package-lock.json` — keep `web/bun.lock` clean.)*

### 2. Type Aliases (`web/src/api/types.ts`)
Export:
```ts
export type TicketEvent = S["TicketEventDto"];
export type EventTicket = S["EventTicketDto"];
export type EventTicketInput = S["EventTicketInput"];
export type EventCategory = S["EventCategory"];
export type TicketEventStatus = S["TicketEventStatus"];
export type TicketKind = S["TicketKind"];
export type CreateTicketEventRequest = S["CreateTicketEventRequest"];
```

### 3. Queries & Mutations (`web/src/api/queries.ts`)
Add `useTicketEvents(query?: ...)`:
```ts
export const useTicketEvents = (query?: Record<string, string | number | boolean | undefined>) =>
  useQuery({
    queryKey: ["tickets", "events", query ?? {}],
    queryFn: () =>
      call(
        api.GET("/api/v1/tickets/events", {
          params: { query: query as never },
        }),
      ),
  });
```
*(Match the exact typing pattern of `usePackages` right above it in `web/src/api/queries.ts`! Because the key starts with `"tickets"`, SSE `domain.changed { domain: "tickets" }` automatically invalidates all ticket event queries.)*

### 4. Status Badge (`web/src/components/StatusBadge.tsx`)
Add badge styles for `upcoming` (blue/cyan), `attended` (green), and `cancelled` (muted/red — verify `"cancelled"` is already styled cleanly).

---

## Part 2: Reusable Ticket Components (`web/src/features/tickets/`)

### 1. `web/src/features/tickets/ticketMeta.ts`
- `EVENT_CATEGORIES`: ordered list of `{ value: EventCategory; label: string }` (`concert` → `"Concert"`, `festival` → `"Festival"`, `cinema` → `"Cinema"`, `theater` → `"Theater"`, `sports` → `"Sports"`, `travel` → `"Travel"`, `conference` → `"Conference"`, `other` → `"Other"`).
- `EVENT_STATUSES`: `upcoming` (`"Upcoming"`), `attended` (`"Attended"`), `cancelled` (`"Cancelled"`).
- `TICKET_KINDS`: `file` (`"File (PDF / image)"`), `qr` (`"QR code"`), `link` (`"Link"`).
- `eventCountdown(eventDate: string, endDate?: string | null, today = localIsoDate()): { label: string; soon: boolean; past: boolean }`:
  - Computes calendar-day delta from local today (`YYYY-MM-DD`):
    - `0` (or `eventDate <= today && endDate >= today`) → `{ label: "Today", soon: true, past: false }`
    - `1` → `{ label: "Tomorrow", soon: true, past: false }`
    - `2..=7` → `{ label: \`In ${d} days\`, soon: true, past: false }`
    - `> 7` → `{ label: \`In ${d} days\`, soon: false, past: false }`
    - `< 0` → `{ label: \`${Math.abs(d)}d ago\`, soon: false, past: true }`
- `formatEventSchedule(event: Pick<TicketEvent, "event_date" | "start_time" | "end_date" | "end_time">): string`:
  - Formats concise human schedule, e.g. `"Fri, 18 Dec 2026 · 20:30"` or `"18–20 Dec 2026 · 14:00"`.

### 2. `web/src/features/tickets/QrCodeSvg.tsx`
Build a pure, synchronous React SVG QR code component using `QRCode.create` from `"qrcode"`:
```tsx
import { useMemo } from "react";
import QRCode from "qrcode";

export default function QrCodeSvg({
  value,
  size = 220,
  className = "",
}: {
  value: string;
  size?: number;
  className?: string;
}) {
  const qr = useMemo(() => {
    try {
      const created = QRCode.create(value, { errorCorrectionLevel: "M" });
      const n = created.modules.size;
      const parts: string[] = [];
      for (let y = 0; y < n; y += 1) {
        for (let x = 0; x < n; x += 1) {
          if (created.modules.get(x, y)) parts.push(`M${x},${y}h1v1h-1z`);
        }
      }
      return { size: n, d: parts.join("") };
    } catch {
      return null;
    }
  }, [value]);

  if (!qr) return <p className="text-xs text-accent-red">Could not encode QR payload.</p>;

  const quiet = 2;
  const viewBox = `${-quiet} ${-quiet} ${qr.size + quiet * 2} ${qr.size + quiet * 2}`;
  return (
    <div className={`inline-flex rounded-md bg-white p-3 shadow-sm ${className}`}>
      <svg
        width={size}
        height={size}
        viewBox={viewBox}
        shapeRendering="crispEdges"
        role="img"
        aria-label="Ticket QR code"
      >
        <rect x={-quiet} y={-quiet} width={qr.size + quiet * 2} height={qr.size + quiet * 2} fill="#ffffff" />
        <path d={qr.d} fill="#000000" />
      </svg>
    </div>
  );
}
```
Zero `dangerouslySetInnerHTML`, crisp vector modules at any DPI, guaranteed black-on-white quiet zone for phone/venue scanners in dark mode!

### 3. `web/src/features/tickets/TicketViewerModal.tsx`
Export `TicketViewerModal({ event, onClose, onEdit }: { event: TicketEvent; onClose: () => void; onEdit?: () => void })`:
- Uses shared `Modal` (`width="max-w-2xl"`).
- Header/meta strip: event title, category pill, schedule (`formatEventSchedule`), location (`MapPin`), and optional event `url` link.
- If `event.tickets.length === 0`: clean empty state `"No tickets attached to this event yet."` (with Edit button if `onEdit` is provided).
- If `event.tickets.length > 1`: horizontal pill/tab strip to flip between tickets (`t.label || \`Ticket ${i + 1}\`` + kind icon: `FileText`/`Image`, `QrCode`, `ExternalLink` + optional `t.seat`).
- Active ticket body:
  - Header bar with ticket label, seat badge (`Seat: ${t.seat}`), and kind badge.
  - **`file`**:
    - Uses `fileUrl(t.file_id)` (`/api/v1/files/${t.file_id}`) and `t.file_mime_type` / `t.file_name` (already hydrated by the server!).
    - If `file_id` is missing (deleted file): muted notice `"Attached file is no longer available."`.
    - If `file_mime_type?.startsWith("image/")`: `<img src={url} alt={t.file_name ?? t.label} className="max-h-[60vh] mx-auto rounded border border-subtle object-contain" />`.
    - Else if `file_mime_type === "application/pdf"` and `navigator.pdfViewerEnabled !== false`: `<iframe src={url} title={t.file_name ?? "Ticket PDF"} className="h-[60vh] w-full rounded border border-subtle bg-white" />`.
    - Always show an action bar with filename + `<a href={url} target="_blank" rel="noopener noreferrer">` ("Open / Download").
  - **`qr`**:
    - Centered `<QrCodeSvg value={t.qr_content ?? ""} size={240} />` on white card.
    - Monospace payload text underneath + `"Copy code"` button (`navigator.clipboard.writeText`) with copied toast/feedback.
  - **`link`**:
    - Centered card showing the ticket URL, prominent `"Open ticket link"` primary button (`<a href={t.url} target="_blank" rel="noopener noreferrer">`), and `"Copy link"` button.

### 4. `web/src/features/tickets/EventFormDrawer.tsx`
Create `EventFormDrawer({ event, onClose }: { event: TicketEvent | null; onClose: () => void })`:
- Uses shared `Drawer` (`width="max-w-2xl"`), `useQueryClient`, `useToast`, `useFinanceUsers()`, `<UserSelect />`, and `<InvoicePicker />` (export or reuse `InvoicePicker` from `web/src/features/packages/PackageFormDrawer.tsx` — move `InvoicePicker` to a shared module or export it cleanly!).
- Event fields:
  - Title (required)
  - Category `<select>` + Status `<select>` (2-col grid)
  - Event date (`<input type="date" required>`) + Start time (`<input type="time">`)
  - End date (`<input type="date">`, optional) + End time (`<input type="time">`, optional)
  - Location / venue (`<input type="text" placeholder="Altice Arena, Lisbon">`)
  - Event URL (`<input type="url" placeholder="https://...">`)
  - Owner `<UserSelect />` + Linked invoice `<InvoicePicker />`
  - Notes (`<textarea>`)
- **Inline Tickets section**:
  - Action buttons: **`+ File ticket`**, **`+ QR code`**, **`+ Link`**.
  - Each ticket row (in a bordered card with move up/down & remove buttons):
    - Kind badge + `Label` input (`placeholder="e.g. Floor Standing, Boarding Pass"`) + `Seat` input (`placeholder="Row A · Seat 12"`).
    - If `kind === "file"`:
      - Shows existing file chip (`file_name`) if already uploaded, OR `<FileDropZone multiple={false} ... />` to pick a PDF/image file (uploaded via `postForm<StoredFile[]>("/api/v1/files", filesForm([pendingFile]))` on submit!).
    - If `kind === "qr"`:
      - `<textarea>` / `<input>` for QR code text/payload (`placeholder="Paste barcode/QR payload or booking code"`), plus a live mini `<QrCodeSvg value={qr_content} size={96} />` preview when non-empty!
    - If `kind === "link"`:
      - `<input type="url" placeholder="https://tickets.example.com/..." />`.
- On submit:
  - Validates required fields (title, event_date, each ticket's file/qr_content/url).
  - Uploads any pending local `File` objects to `POST /api/v1/files` first to obtain their `file_id`s.
  - Sends `POST /api/v1/tickets/events` or `PUT /api/v1/tickets/events/{id}`.
  - Invalidates `["tickets"]`, shows success toast, closes drawer.

---

## Part 3: `/events` Page & App Navigation

### 1. `web/src/pages/EventsPage.tsx`
- Read optional `?event=<id>` search param (if present and matching a loaded event, auto-open `TicketViewerModal` for it and clear/keep param cleanly!).
- Header (`PageHeader title="Events"`):
  - `New event` primary button (`Plus`).
- Filter bar:
  - Segmented scope toggle: **`Upcoming`** (`upcoming_only: true`, default) vs **`All`** (shows upcoming, attended, cancelled, and past).
  - Category `<select>` (`All categories` + `EVENT_CATEGORIES`).
  - Status `<select>` (shown in `All` mode).
  - Owner filter (`useOwner()` + `ownerQuery(owner)` from `financeData.ts`, matching `PackagesPage.tsx`).
  - Search input (`Search title, location, notes…`).
- Event list (clean responsive table or card rows matching `PackagesPage.tsx`):
  - Date column: formatted date + optional start time + countdown badge (`Today` / `Tomorrow` highlighted in amber/blue).
  - Event column: clickable title (opens `TicketViewerModal` if tickets exist, or `EventFormDrawer`), category pill, `StatusBadge`, location (`MapPin`), external event link icon if `url` set, `UserLabel` owner badge, and linked invoice badge/link if `invoice_id` set.
  - Tickets column: prominent button showing ticket count & kind icons (e.g. `2 tickets` with `Ticket` icon) — **1 click opens `TicketViewerModal`**!
  - Actions column: quick status toggle (`Check` for Mark attended when upcoming), Edit (`Pencil`), Delete (`Trash2` with confirmation).
- Empty states: clear message for no upcoming events vs no matching filter results.

### 2. Wire Router & Sidebar
- **`web/src/App.tsx`**: add `<Route path="events" element={<EventsPage />} />`.
- **`web/src/components/AppShell.tsx`**: import `Ticket` from `"lucide-react"` and add `{ to: "/events", label: "Events", icon: Ticket }` to `NAV_ITEMS` right after `Packages`.

---

## Verification Checks

1. Verify TypeScript types, ESLint, and production build pass cleanly.
2. Check all user flows:
   - Navigate to `/events` from sidebar → create a concert event with 1 uploaded PDF/image ticket, 1 QR code ticket (confirm live mini QR preview), and 1 link ticket.
   - Click the ticket button on the event row → `TicketViewerModal` opens showing all 3 tickets with tabs: PDF/image renders cleanly, QR renders crisp black-on-white SVG with Copy button, Link opens in new tab.
   - Filter by Upcoming vs All, Category, Owner, Search.
   - Mark event attended / cancelled and delete an event.

---

## Files to Touch
- `web/package.json` & `web/bun.lock` (`qrcode`, `@types/qrcode`)
- `web/src/api/types.ts`
- `web/src/api/queries.ts`
- `web/src/components/StatusBadge.tsx`
- `web/src/features/packages/PackageFormDrawer.tsx` (export `InvoicePicker` or move to shared component)
- `web/src/features/tickets/ticketMeta.ts` (new)
- `web/src/features/tickets/QrCodeSvg.tsx` (new)
- `web/src/features/tickets/TicketViewerModal.tsx` (new)
- `web/src/features/tickets/EventFormDrawer.tsx` (new)
- `web/src/pages/EventsPage.tsx` (new)
- `web/src/App.tsx`
- `web/src/components/AppShell.tsx`

## Verification
```bash
(cd web && bun install --frozen-lockfile && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
