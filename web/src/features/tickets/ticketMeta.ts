import { ExternalLink, FileText, QrCode, type LucideIcon } from "lucide-react";
import type { EventCategory, EventTicket, TicketEvent, TicketEventStatus, TicketKind } from "../../api/types.ts";
import { today as localToday } from "../finance/financeData.ts";

export const EVENT_CATEGORIES: { value: EventCategory; label: string }[] = [
  { value: "concert", label: "Concert" },
  { value: "festival", label: "Festival" },
  { value: "cinema", label: "Cinema" },
  { value: "theater", label: "Theater" },
  { value: "sports", label: "Sports" },
  { value: "travel", label: "Travel" },
  { value: "conference", label: "Conference" },
  { value: "other", label: "Other" },
];

export const EVENT_STATUSES: { value: TicketEventStatus; label: string }[] = [
  { value: "upcoming", label: "Upcoming" },
  { value: "attended", label: "Attended" },
  { value: "cancelled", label: "Cancelled" },
];

export const TICKET_KINDS: Record<TicketKind, { label: string; icon: LucideIcon }> = {
  file: { label: "File (PDF / image)", icon: FileText },
  qr: { label: "QR code", icon: QrCode },
  link: { label: "Link", icon: ExternalLink },
};

export const categoryLabel = (category: EventCategory) =>
  EVENT_CATEGORIES.find((c) => c.value === category)?.label ?? category;

export const ticketName = (ticket: Pick<EventTicket, "label">, index: number) => ticket.label || `Ticket ${index + 1}`;

// Event dates are calendar days: count them in UTC so daylight saving never shifts one.
const DAY = 86_400_000;
const dayNumber = (date: string) => Math.round(Date.parse(`${date}T00:00:00Z`) / DAY);

/** The local date `days` from `from`, as `YYYY-MM-DD`. */
export function addDays(days: number, from = localToday()): string {
  return new Date((dayNumber(from) + days) * DAY).toISOString().slice(0, 10);
}

export interface Countdown {
  label: string;
  /** Today, or within a week. */
  soon: boolean;
  past: boolean;
}

/** How far away an event is, in calendar days. A running multi-day event counts as today. */
export function eventCountdown(eventDate: string, endDate?: string | null, today = localToday()): Countdown {
  const now = dayNumber(today);
  const start = dayNumber(eventDate) - now;
  const end = dayNumber(endDate ?? eventDate) - now;
  if (end < 0) return { label: `${-end}d ago`, soon: false, past: true };
  if (start <= 0) return { label: "Today", soon: true, past: false };
  if (start === 1) return { label: "Tomorrow", soon: true, past: false };
  return { label: `In ${start} days`, soon: start <= 7, past: false };
}

/** Happening today or tomorrow. */
export const isImminent = (event: Pick<TicketEvent, "event_date" | "end_date">, today = localToday()) =>
  event.event_date <= addDays(1, today) && (event.end_date ?? event.event_date) >= today;

const part = (date: string, options: Intl.DateTimeFormatOptions) =>
  new Intl.DateTimeFormat("en-GB", { timeZone: "UTC", ...options }).format(new Date(`${date}T00:00:00Z`));

/** "Fri, 18 Dec 2026 · 20:30", "18–20 Dec 2026 · 14:00" or "30 Dec 2026 – 2 Jan 2027". */
export function formatEventSchedule(event: Pick<TicketEvent, "event_date" | "start_time" | "end_date" | "end_time">): string {
  const { event_date: from, end_date, start_time, end_time } = event;
  const full = (date: string) => part(date, { day: "numeric", month: "short", year: "numeric" });
  const to = end_date && end_date !== from ? end_date : null;
  let date: string;
  if (!to) date = `${part(from, { weekday: "short" })}, ${full(from)}`;
  else if (from.slice(0, 7) === to.slice(0, 7)) date = `${part(from, { day: "numeric" })}–${full(to)}`;
  else if (from.slice(0, 4) === to.slice(0, 4)) date = `${part(from, { day: "numeric", month: "short" })} – ${full(to)}`;
  else date = `${full(from)} – ${full(to)}`;
  const time = start_time && end_time ? `${start_time}–${end_time}` : start_time ? start_time : end_time ? `until ${end_time}` : "";
  return time ? `${date} · ${time}` : date;
}
