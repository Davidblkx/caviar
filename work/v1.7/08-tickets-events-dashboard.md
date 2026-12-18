# Task 08: Dashboard Integration — Upcoming Events KPI Card & 1-Click Ticket Widget (#16)

## Dependencies
- **Task 07** (`07-tickets-events-ui-and-qr-viewer.md`) — provides `useTicketEvents`, `TicketViewerModal`, `eventCountdown`, and `formatEventSchedule`.

## Goal
Surface upcoming concerts and events directly on the main Dashboard (`/`) so the user can see what's coming up at a glance and pop open any ticket (PDF, image, QR code, or link) in 1 click without leaving the Dashboard:
1. **Top KPI strip (`web/src/pages/DashboardPage.tsx`)**:
   - Expand the top attention strip from 4 to 5 cards (`grid-cols-2 gap-4 min-[1280px]:grid-cols-5`).
   - Add an **"Upcoming events"** `<AttentionCard>` linking to `/events`, showing the count of upcoming events within the next **30 days** (`today ..= today + 30 days`) and highlighting in `"amber"` when any event is happening today or tomorrow!
2. **"Upcoming events" widget card (`web/src/pages/DashboardPage.tsx`)**:
   - Add `<Card title="Upcoming events" actions={<Link to="/events" className="text-xs text-accent-blue hover:underline">All events</Link>}>` in the main widget grid alongside Finance Snapshot, Recent Jobs, and Active Packages.
   - Show the next **5** upcoming events (already returned soonest-first by `useTicketEvents({ upcoming_only: true, limit: 100 })`), displaying:
     - Event title + category pill
     - Date & optional start time (`formatEventSchedule`) + countdown label (`Today`, `Tomorrow`, `In 5 days`)
     - Location (`MapPin`) when set
     - **1-click ticket button** (`Ticket` icon + count when `event.tickets.length > 0`, or clicking the row opens `TicketViewerModal`!) launching `<TicketViewerModal />` directly on the Dashboard.

---

## Part 1: Dashboard Queries & 30-Day KPI Card (`web/src/pages/DashboardPage.tsx`)

1. Load upcoming events:
   ```ts
   const events = useTicketEvents({ upcoming_only: true, limit: 100 });
   const upcomingEvents = events.data ?? [];
   ```
2. Compute 30-day window stats using local calendar dates (`YYYY-MM-DD`, consistent with `eventCountdown`):
   ```ts
   const today = localIsoDate();
   const in30Days = localIsoDateOffset(30);
   const next30Events = upcomingEvents.filter((e) => e.event_date <= in30Days);
   const hasImminent = upcomingEvents.some((e) => eventCountdown(e.event_date, e.end_date, today).soon && e.event_date <= localIsoDateOffset(1));
   ```
   *(Place small pure helpers `localIsoDate()` and `localIsoDateOffset(days: number)` in `web/src/features/tickets/ticketMeta.ts` so `EventsPage` and `DashboardPage` share the exact same local-date math.)*
3. Update top KPI strip container:
   - Change `grid-cols-2 gap-4 min-[1280px]:grid-cols-4` → `grid-cols-2 gap-4 min-[1280px]:grid-cols-5`.
   - Add 5th `<AttentionCard>`:
     ```tsx
     <AttentionCard
       to="/events"
       icon={Ticket}
       label="Events (next 30d)"
       value={events.data ? String(next30Events.length) : "…"}
       tone={hasImminent ? "amber" : "muted"}
     />
     ```

---

## Part 2: "Upcoming events" Widget Card & 1-Click `TicketViewerModal`

1. Add state in `DashboardPage`:
   `const [viewingEvent, setViewingEvent] = useState<TicketEvent | null>(null);`
2. Add `<Card title="Upcoming events">` in the Dashboard grid (check responsive layout at `1280px` and `1920px` so cards balance cleanly—e.g. placing Finance Snapshot + Recent Jobs + Active Packages + Upcoming Events cleanly across the `min-[1280px]:grid-cols-2` / `min-[1920px]:grid-cols-4` grid without orphan awkwardness!).
   - Layout option that stays balanced at BOTH `1280px` (2 cols) and `1920px` (4 cols):
     - Row 1 / grid:
       - `FinanceSnapshot` (1 col)
       - `Recent jobs` (`min-[1280px]:col-span-1 min-[1920px]:col-span-2`)
       - `Active packages` (1 col)
       - `Upcoming events` (1 col on 2-col `1280px` pairing cleanly, and e.g. `min-[1920px]:col-span-2` or a clean 2nd row — verify visually in Tailwind classes so there are no cramped columns!).
     - Even cleaner:
       - `FinanceSnapshot` (1 col)
       - `Recent jobs` (`min-[1920px]:col-span-1` or `col-span-2` — actually with 4 cards: `FinanceSnapshot`, `Recent jobs`, `Active packages`, `Upcoming events`, a uniform `grid-cols-1 gap-4 min-[1280px]:grid-cols-2 min-[1920px]:grid-cols-4` makes a **perfect 2×2 grid at 1280px and a perfect 4-column single row at 1920px**! Remove `min-[1920px]:col-span-2` from `Recent jobs` or give `Recent jobs` `min-[1280px]:col-span-2` if you want Recent Jobs wider on a second row. A clean 2×2 at 1280px and 4×1 at 1920px is super symmetric and fits every viewport cleanly!)
3. Implement `<UpcomingEvents events={upcomingEvents} onOpenTickets={setViewingEvent} />` (mirroring `<UpcomingPackages />` in `DashboardPage.tsx:217-238`):
   - Empty state: `<EmptyState>No upcoming events.</EmptyState>`
   - Renders `events.slice(0, 5)`:
     - Left: event title (truncated, link to `/events?event=${ev.id}` or button opening `TicketViewerModal`), muted subtitle with `formatEventSchedule(ev)` and optional location (`MapPin`).
     - Right:
       - Countdown badge (`Today` / `Tomorrow` in amber, others muted).
       - If `ev.tickets.length > 0`: compact button (`Button size="sm" variant="ghost" icon={Ticket}` showing `${ev.tickets.length}`, `title="View tickets"`, `aria-label={\`View tickets for ${ev.title}\`}`) calling `onOpenTickets(ev)`.
       - If `ev.tickets.length === 0`: subtle link to `/events?event=${ev.id}` so clicking still reaches the event.
4. Render modal when `viewingEvent` is non-null:
   ```tsx
   {viewingEvent && (
     <TicketViewerModal
       event={viewingEvent}
       onClose={() => setViewingEvent(null)}
     />
   )}
   ```

---

## Verification Checks

1. Verify TypeScript types, ESLint, and production build pass cleanly.
2. Check Dashboard flows:
   - With no events: KPI card shows `0`, widget shows `"No upcoming events."`.
   - With 1 event tomorrow (with a QR ticket) and 1 event in 45 days:
     - KPI card shows `1` (next 30 days) highlighted in amber (event tomorrow).
     - Widget lists both upcoming events soonest-first (`Tomorrow` badge on the first).
     - Clicking the ticket button on the Dashboard row opens `TicketViewerModal` immediately showing the scannable QR code without navigating away from `/`.

---

## Files to Touch
- `web/src/features/tickets/ticketMeta.ts` (`localIsoDate`, `localIsoDateOffset`)
- `web/src/pages/DashboardPage.tsx`

## Verification
```bash
(cd web && bun install --frozen-lockfile && bun --bun run typecheck && bun --bun run lint && bun --bun run build)
```
