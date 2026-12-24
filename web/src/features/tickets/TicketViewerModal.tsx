import { useState, type ReactNode } from "react";
import { Check, Copy, ExternalLink, MapPin, Pencil } from "lucide-react";
import type { EventTicket, TicketEvent } from "../../api/types.ts";
import { useToast } from "../../components/Toast.tsx";
import { Button, EmptyState, Modal } from "../../components/ui.tsx";
import { Pill } from "../finance/common.tsx";
import { fileUrl } from "../finance/financeData.ts";
import { safeUrl } from "../packages/packageModel.ts";
import QrCodeSvg from "../../components/QrCodeSvg.tsx";
import { TICKET_KINDS, categoryLabel, formatEventSchedule, ticketName } from "./ticketMeta.ts";

const IMAGE = /^image\/(png|jpeg|gif|webp)$/;
const primaryLink =
  "inline-flex h-9 items-center gap-2 rounded bg-accent-blue px-4 text-[13px] font-medium text-canvas hover:opacity-90";

/** An event's tickets, ready to show at the door. */
export default function TicketViewerModal({
  event,
  onClose,
  onEdit,
}: {
  event: TicketEvent;
  onClose: () => void;
  onEdit?: () => void;
}) {
  const [selected, setSelected] = useState(0);
  const index = Math.min(selected, event.tickets.length - 1);
  const ticket = event.tickets[index];
  const url = safeUrl(event.url);
  return (
    <Modal
      title={event.title}
      onClose={onClose}
      width="max-w-2xl"
      footer={onEdit && <Button icon={Pencil} onClick={onEdit}>Edit event</Button>}
    >
      <div className="flex flex-col gap-4">
        <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-xs text-muted">
          <Pill tone="purple">{categoryLabel(event.category)}</Pill>
          <span className="text-bright">{formatEventSchedule(event)}</span>
          {event.location && (
            <span className="inline-flex items-center gap-1"><MapPin className="size-3" aria-hidden /> {event.location}</span>
          )}
          {url && (
            <a href={url} target="_blank" rel="noopener noreferrer" className="inline-flex items-center gap-1 text-accent-blue hover:underline">
              <ExternalLink className="size-3" aria-hidden /> Event page
            </a>
          )}
        </div>
        {event.tickets.length > 1 && (
          <div role="tablist" aria-label="Tickets" className="flex gap-1.5 overflow-x-auto pb-1">
            {event.tickets.map((t, i) => {
              const Icon = TICKET_KINDS[t.kind].icon;
              return (
                <button
                  key={t.id}
                  type="button"
                  role="tab"
                  aria-selected={i === index}
                  onClick={() => setSelected(i)}
                  className={`inline-flex h-8 shrink-0 items-center gap-1.5 rounded-full border px-3 text-[12px] ${
                    i === index ? "border-accent-blue bg-accent-blue/15 text-bright" : "border-subtle text-muted hover:text-bright"
                  }`}
                >
                  <Icon className="size-3.5" aria-hidden />
                  {ticketName(t, i)}
                  {t.seat && <span className="text-muted">· {t.seat}</span>}
                </button>
              );
            })}
          </div>
        )}
        {ticket ? <TicketBody key={ticket.id} ticket={ticket} name={ticketName(ticket, index)} /> : <EmptyState>No tickets attached to this event yet.</EmptyState>}
      </div>
    </Modal>
  );
}

function TicketBody({ ticket, name }: { ticket: EventTicket; name: string }) {
  return (
    <section className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="font-medium text-bright">{name}</h3>
        {ticket.seat && <Pill tone="amber">Seat: {ticket.seat}</Pill>}
        <Pill>{TICKET_KINDS[ticket.kind].label}</Pill>
      </div>
      {ticket.kind === "file" ? <FileTicket ticket={ticket} name={name} /> : ticket.kind === "qr" ? <QrTicket content={ticket.qr_content ?? ""} /> : <LinkTicket url={ticket.url ?? ""} />}
    </section>
  );
}

function FileTicket({ ticket, name }: { ticket: EventTicket; name: string }) {
  if (!ticket.file_id) return <Notice>The attached file is no longer available.</Notice>;
  const url = fileUrl(ticket.file_id);
  const file = ticket.file_name ?? name;
  const mime = ticket.file_mime_type ?? "";
  return (
    <>
      {IMAGE.test(mime) ? (
        <img src={url} alt={file} className="mx-auto max-h-[60vh] rounded border border-subtle object-contain" />
      ) : mime !== "application/pdf" ? (
        <Notice>This file has no preview. Open or download it instead.</Notice>
      ) : !navigator.pdfViewerEnabled ? (
        <Notice>This browser cannot show PDFs inline. Open or download it instead.</Notice>
      ) : (
        <iframe src={url} title={file} className="h-[60vh] w-full rounded border border-subtle bg-white" />
      )}
      <div className="flex items-center justify-between gap-3 text-xs">
        <span className="truncate text-muted">{file}</span>
        <a href={url} target="_blank" rel="noopener noreferrer" className="inline-flex shrink-0 items-center gap-1 text-accent-blue hover:underline">
          <ExternalLink className="size-3" aria-hidden /> Open / Download
        </a>
      </div>
    </>
  );
}

function QrTicket({ content }: { content: string }) {
  return (
    <div className="flex flex-col items-center gap-3">
      <QrCodeSvg value={content} size={280} ariaLabel="Ticket QR code" className="h-auto max-w-full" />
      <code className="max-h-24 max-w-full overflow-auto font-mono text-xs [overflow-wrap:anywhere] text-primary">{content}</code>
      <CopyButton text={content} label="Copy code" />
    </div>
  );
}

function LinkTicket({ url }: { url: string }) {
  const safe = safeUrl(url);
  return (
    <div className="flex flex-col items-center gap-4 rounded border border-subtle bg-canvas p-6">
      <span className="font-mono text-xs [overflow-wrap:anywhere] text-primary">{url}</span>
      <div className="flex flex-wrap items-center justify-center gap-2">
        {safe && (
          <a href={safe} target="_blank" rel="noopener noreferrer" className={primaryLink}>
            <ExternalLink className="size-3.5" aria-hidden /> Open ticket link
          </a>
        )}
        <CopyButton text={url} label="Copy link" />
      </div>
    </div>
  );
}

function Notice({ children }: { children: ReactNode }) {
  return <p className="rounded border border-subtle bg-canvas p-6 text-center text-xs text-muted">{children}</p>;
}

function CopyButton({ text, label }: { text: string; label: string }) {
  const toast = useToast();
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      toast({ kind: "error", message: "Could not copy to clipboard" });
    }
  };
  return <Button icon={copied ? Check : Copy} onClick={() => void copy()}>{copied ? "Copied" : label}</Button>;
}
