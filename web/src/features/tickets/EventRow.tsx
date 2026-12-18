import { Link } from "react-router-dom";
import { Check, ExternalLink, FileText, MapPin, Pencil, Ticket, Trash2 } from "lucide-react";
import type { TicketEvent } from "../../api/types.ts";
import StatusBadge from "../../components/StatusBadge.tsx";
import { Button } from "../../components/ui.tsx";
import { Pill, UserLabel } from "../finance/common.tsx";
import type { FinanceUser } from "../finance/financeData.ts";
import { safeUrl } from "../packages/packageModel.ts";
import { TICKET_KINDS, categoryLabel, eventCountdown, formatEventSchedule, isImminent } from "./ticketMeta.ts";

/** "Today" and "Tomorrow" stand out; the rest of the week is blue. */
export function CountdownPill({ event, today }: { event: TicketEvent; today: string }) {
  const countdown = eventCountdown(event.event_date, event.end_date, today);
  return <Pill tone={isImminent(event, today) ? "amber" : countdown.soon ? "blue" : "muted"}>{countdown.label}</Pill>;
}

/** One event: when and where it is, its tickets, and the quick actions. */
export default function EventRow({
  event,
  users,
  today,
  busy,
  onOpen,
  onTickets,
  onAttended,
  onEdit,
  onDelete,
}: {
  event: TicketEvent;
  users: Map<string, FinanceUser>;
  today: string;
  busy: string | null;
  onOpen: () => void;
  onTickets: () => void;
  onAttended: () => void;
  onEdit: () => void;
  onDelete: () => void;
}) {
  const url = safeUrl(event.url);
  const kinds = [...new Set(event.tickets.map((t) => t.kind))];
  return (
    <li className="flex flex-col gap-3 rounded-md border border-subtle bg-surface p-4 min-[1280px]:flex-row min-[1280px]:items-center">
      <div className="flex shrink-0 flex-wrap items-center gap-2 min-[1280px]:w-60 min-[1280px]:flex-col min-[1280px]:items-start">
        <span className="text-[13px] text-bright">{formatEventSchedule(event)}</span>
        {event.status === "upcoming" && <CountdownPill event={event} today={today} />}
      </div>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <button type="button" onClick={onOpen} className="min-w-0 truncate text-left text-[14px] font-medium text-bright hover:text-accent-blue">
            {event.title}
          </button>
          <Pill tone="purple">{categoryLabel(event.category)}</Pill>
          <StatusBadge status={event.status} />
        </div>
        <div className="mt-1.5 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted">
          {event.location && (
            <span className="inline-flex items-center gap-1"><MapPin className="size-3" aria-hidden /> {event.location}</span>
          )}
          {url && (
            <a href={url} target="_blank" rel="noopener noreferrer" className="inline-flex items-center gap-1 text-accent-blue hover:underline">
              <ExternalLink className="size-3" aria-hidden /> Event page
            </a>
          )}
          {event.invoice_id && (
            <Link to={`/finance?tab=invoices&invoice=${event.invoice_id}`} className="inline-flex items-center gap-1 hover:text-accent-blue">
              <FileText className="size-3" aria-hidden /> Invoice
            </Link>
          )}
          <UserLabel users={users} id={event.user_id} />
        </div>
        {event.notes && <p className="mt-1.5 line-clamp-2 text-xs text-primary">{event.notes}</p>}
      </div>
      <div className="flex flex-wrap items-center gap-1.5">
        {event.tickets.length > 0 && (
          <Button size="sm" icon={Ticket} onClick={onTickets} aria-label={`View tickets for ${event.title}`}>
            {event.tickets.length} ticket{event.tickets.length === 1 ? "" : "s"}
            {kinds.map((kind) => {
              const Icon = TICKET_KINDS[kind].icon;
              return <Icon key={kind} className="size-3 text-muted" aria-hidden />;
            })}
          </Button>
        )}
        {event.status === "upcoming" && (
          <Button size="sm" variant="ghost" icon={Check} busy={busy === `attended:${event.id}`} onClick={onAttended} title="Mark attended" aria-label={`Mark ${event.title} attended`} />
        )}
        <Button size="sm" variant="ghost" icon={Pencil} onClick={onEdit} aria-label={`Edit ${event.title}`} />
        <Button size="sm" variant="ghost" icon={Trash2} busy={busy === `delete:${event.id}`} onClick={onDelete} className="hover:text-accent-red" aria-label={`Delete ${event.title}`} />
      </div>
    </li>
  );
}
