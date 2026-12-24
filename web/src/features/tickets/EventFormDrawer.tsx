import { useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { ArrowDown, ArrowUp, FileText, Trash2 } from "lucide-react";
import { api, call, errorMessage, filesForm, postForm } from "../../api/client.ts";
import type { CreateTicketEventRequest, EventCategory, TicketEvent, TicketEventStatus, TicketKind } from "../../api/types.ts";
import Drawer from "../../components/Drawer.tsx";
import FileDropZone from "../../components/FileDropZone.tsx";
import { useToast } from "../../components/Toast.tsx";
import { Button, Field, inputClass, textareaClass } from "../../components/ui.tsx";
import InvoicePicker from "../finance/InvoicePicker.tsx";
import { Pill, UserSelect } from "../finance/common.tsx";
import { blankToNull, useFinanceUsers, type StoredFile } from "../finance/financeData.ts";
import { safeUrl } from "../packages/packageModel.ts";
import QrCodeSvg from "../../components/QrCodeSvg.tsx";
import { EVENT_CATEGORIES, EVENT_STATUSES, TICKET_KINDS } from "./ticketMeta.ts";

const ACCEPT = [".pdf", ".png", ".jpg", ".jpeg", ".webp", ".gif"];
const URL_ERROR = "Must start with http:// or https://";

interface TicketDraft {
  key: number;
  kind: TicketKind;
  label: string;
  seat: string;
  file_id: string | null;
  file_name: string | null;
  /** Picked but not uploaded yet. */
  file: File | null;
  qr_content: string;
  url: string;
}

function ticketError(t: TicketDraft): string | undefined {
  if (t.kind === "file") return t.file || t.file_id ? undefined : "Choose a file";
  if (t.kind === "qr") return t.qr_content.trim() ? undefined : "Required";
  return safeUrl(t.url.trim()) ? undefined : URL_ERROR;
}

/** Creates or edits an event and its tickets. */
export default function EventFormDrawer({ event, onClose }: { event: TicketEvent | null; onClose: () => void }) {
  const users = useFinanceUsers();
  const queryClient = useQueryClient();
  const toast = useToast();
  const [f, setF] = useState({
    title: event?.title ?? "",
    category: event?.category ?? ("concert" as EventCategory),
    status: event?.status ?? ("upcoming" as TicketEventStatus),
    event_date: event?.event_date ?? "",
    start_time: event?.start_time ?? "",
    end_date: event?.end_date ?? "",
    end_time: event?.end_time ?? "",
    location: event?.location ?? "",
    url: event?.url ?? "",
    user_id: event?.user_id ?? null,
    invoice_id: event?.invoice_id ?? null,
    notes: event?.notes ?? "",
  });
  const nextKey = useRef(event?.tickets.length ?? 0);
  const [tickets, setTickets] = useState<TicketDraft[]>(() =>
    (event?.tickets ?? []).map((t, key) => ({
      key,
      kind: t.kind,
      label: t.label,
      seat: t.seat ?? "",
      file_id: t.file_id ?? null,
      file_name: t.file_name ?? null,
      file: null,
      qr_content: t.qr_content ?? "",
      url: t.url ?? "",
    })),
  );
  const [touched, setTouched] = useState(false);
  const [busy, setBusy] = useState(false);

  const set = (k: keyof typeof f) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement>) =>
    setF({ ...f, [k]: e.target.value });
  const sameDay = !f.end_date || f.end_date === f.event_date;
  const errors = {
    title: f.title.trim() ? undefined : "Required",
    event_date: f.event_date ? undefined : "Required",
    end_date: f.end_date && f.end_date < f.event_date ? "Before the event date" : undefined,
    end_time: sameDay && f.start_time && f.end_time && f.end_time < f.start_time ? "Before the start; set an end date if it ends the next day" : undefined,
    url: !f.url.trim() || safeUrl(f.url.trim()) ? undefined : URL_ERROR,
  };
  const valid = Object.values(errors).every((e) => !e) && tickets.every((t) => !ticketError(t));
  const shown = (error: string | undefined) => (touched ? error : undefined);

  const addTicket = (kind: TicketKind) =>
    setTickets([
      ...tickets,
      { key: nextKey.current++, kind, label: "", seat: "", file_id: null, file_name: null, file: null, qr_content: "", url: "" },
    ]);
  const change = (key: number, patch: Partial<TicketDraft>) =>
    setTickets((all) => all.map((t) => (t.key === key ? { ...t, ...patch } : t)));
  const move = (from: number, by: -1 | 1) => {
    const next = [...tickets];
    const [moved] = next.splice(from, 1);
    next.splice(from + by, 0, moved!);
    setTickets(next);
  };

  /** Uploads the picked files. They are remembered, so retrying a failed save reuses them. */
  const upload = async (): Promise<TicketDraft[]> => {
    const pending = tickets.filter((t) => t.kind === "file" && t.file);
    if (pending.length === 0) return tickets;
    const stored = await postForm<StoredFile[]>("/api/v1/files", filesForm(pending.map((t) => t.file!)));
    const byKey = new Map(pending.map((t, i) => [t.key, stored[i]!]));
    const uploaded = tickets.map((t) => {
      const file = byKey.get(t.key);
      return file ? { ...t, file: null, file_id: file.id, file_name: file.original_filename } : t;
    });
    setTickets(uploaded);
    return uploaded;
  };

  const save = async () => {
    setTouched(true);
    if (!valid || busy) return;
    setBusy(true);
    try {
      const ready = await upload();
      const body: CreateTicketEventRequest = {
        title: f.title.trim(),
        category: f.category,
        status: f.status,
        event_date: f.event_date,
        start_time: f.start_time || null,
        end_date: f.end_date || null,
        end_time: f.end_time || null,
        location: blankToNull(f.location),
        url: blankToNull(f.url),
        user_id: f.user_id,
        invoice_id: f.invoice_id,
        notes: blankToNull(f.notes),
        tickets: ready.map((t) => ({
          kind: t.kind,
          label: t.label.trim(),
          seat: blankToNull(t.seat),
          file_id: t.kind === "file" ? t.file_id : null,
          qr_content: t.kind === "qr" ? t.qr_content.trim() : null,
          url: t.kind === "link" ? t.url.trim() : null,
        })),
      };
      await (event
        ? call(api.PUT("/api/v1/tickets/events/{id}", { params: { path: { id: event.id } }, body }))
        : call(api.POST("/api/v1/tickets/events", { body })));
      toast({ kind: "success", message: event ? "Event updated" : "Event added" });
      void queryClient.invalidateQueries({ queryKey: ["tickets"] });
      onClose();
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
      setBusy(false);
    }
  };

  return (
    <Drawer
      title={event ? `Edit ${event.title}` : "New event"}
      onClose={onClose}
      onSubmit={() => void save()}
      width="max-w-2xl"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" busy={busy}>{event ? "Save" : "Add"}</Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label="Title" required error={shown(errors.title)}>
          <input className={inputClass} value={f.title} onChange={set("title")} placeholder="Summer festival" />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Category">
            <select className={inputClass} value={f.category} onChange={set("category")}>
              {EVENT_CATEGORIES.map((c) => <option key={c.value} value={c.value}>{c.label}</option>)}
            </select>
          </Field>
          <Field label="Status">
            <select className={inputClass} value={f.status} onChange={set("status")}>
              {EVENT_STATUSES.map((s) => <option key={s.value} value={s.value}>{s.label}</option>)}
            </select>
          </Field>
          <Field label="Date" required error={shown(errors.event_date)}>
            <input type="date" className={inputClass} value={f.event_date} onChange={set("event_date")} />
          </Field>
          <Field label="Starts at">
            <input type="time" className={inputClass} value={f.start_time} onChange={set("start_time")} />
          </Field>
          <Field label="End date" error={shown(errors.end_date)}>
            <input type="date" className={inputClass} min={f.event_date || undefined} value={f.end_date} onChange={set("end_date")} />
          </Field>
          <Field label="Ends at" error={shown(errors.end_time)}>
            <input type="time" className={inputClass} value={f.end_time} onChange={set("end_time")} />
          </Field>
        </div>
        <Field label="Location">
          <input className={inputClass} value={f.location} onChange={set("location")} placeholder="Venue, city" />
        </Field>
        <Field label="Event page" error={shown(errors.url)}>
          <input type="url" className={inputClass} value={f.url} onChange={set("url")} placeholder="https://" />
        </Field>

        <section className="flex flex-col gap-2" aria-label="Tickets">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="mr-auto text-[13px] text-muted">Tickets</h3>
            <Button size="sm" icon={TICKET_KINDS.file.icon} onClick={() => addTicket("file")}>File ticket</Button>
            <Button size="sm" icon={TICKET_KINDS.qr.icon} onClick={() => addTicket("qr")}>QR code</Button>
            <Button size="sm" icon={TICKET_KINDS.link.icon} onClick={() => addTicket("link")}>Link</Button>
          </div>
          {tickets.length === 0 && <p className="rounded border border-dashed border-subtle p-3 text-center text-xs text-muted">No tickets yet.</p>}
          {tickets.map((t, i) => (
            <TicketEditor
              key={t.key}
              ticket={t}
              number={i + 1}
              error={shown(ticketError(t))}
              onChange={(patch) => change(t.key, patch)}
              onUp={i > 0 ? () => move(i, -1) : undefined}
              onDown={i < tickets.length - 1 ? () => move(i, 1) : undefined}
              onRemove={() => setTickets(tickets.filter((o) => o.key !== t.key))}
            />
          ))}
        </section>

        <Field label="For">
          <UserSelect users={users.data ?? []} value={f.user_id} onChange={(user_id) => setF({ ...f, user_id })} />
        </Field>
        <InvoicePicker value={f.invoice_id} onChange={(invoice_id) => setF({ ...f, invoice_id })} />
        <Field label="Notes">
          <textarea className={`${textareaClass} h-16 font-sans text-[13px]`} value={f.notes} onChange={set("notes")} />
        </Field>
      </div>
    </Drawer>
  );
}

function TicketEditor({
  ticket: t,
  number,
  error,
  onChange,
  onUp,
  onDown,
  onRemove,
}: {
  ticket: TicketDraft;
  number: number;
  error?: string;
  onChange: (patch: Partial<TicketDraft>) => void;
  onUp?: () => void;
  onDown?: () => void;
  onRemove: () => void;
}) {
  return (
    <div className="flex flex-col gap-2 rounded border border-subtle bg-canvas p-3">
      <div className="flex items-center gap-1">
        <Pill tone="blue">{TICKET_KINDS[t.kind].label}</Pill>
        <span className="flex-1" />
        <Button size="sm" variant="ghost" icon={ArrowUp} disabled={!onUp} onClick={onUp} aria-label={`Move ticket ${number} up`} />
        <Button size="sm" variant="ghost" icon={ArrowDown} disabled={!onDown} onClick={onDown} aria-label={`Move ticket ${number} down`} />
        <Button size="sm" variant="ghost" icon={Trash2} onClick={onRemove} className="hover:text-accent-red" aria-label={`Remove ticket ${number}`} />
      </div>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Label">
          <input className={inputClass} value={t.label} onChange={(e) => onChange({ label: e.target.value })} placeholder="Floor standing" />
        </Field>
        <Field label="Seat">
          <input className={inputClass} value={t.seat} onChange={(e) => onChange({ seat: e.target.value })} placeholder="Row A · Seat 12" />
        </Field>
      </div>
      {t.kind === "file" &&
        (t.file_id ? (
          <div className="flex items-center gap-2 rounded border border-subtle px-2.5 py-1.5 text-[12px]">
            <FileText className="size-3.5 shrink-0 text-muted" aria-hidden />
            <span className="min-w-0 flex-1 truncate text-bright">{t.file_name ?? "Attached file"}</span>
            <button type="button" className="text-muted hover:text-accent-blue" onClick={() => onChange({ file_id: null, file_name: null })}>Replace</button>
          </div>
        ) : (
          <div className="flex flex-col gap-1">
            <FileDropZone files={t.file ? [t.file] : []} onChange={(files) => onChange({ file: files[0] ?? null })} accept={ACCEPT} multiple={false} />
            {error && <span className="text-xs text-accent-red">{error}</span>}
          </div>
        ))}
      {t.kind === "qr" && (
        <div className="flex items-start gap-3">
          <div className="min-w-0 flex-1">
            <Field label="Code content" required error={error} hint="The exact text the venue's code contains">
              <textarea className={`${textareaClass} h-16`} value={t.qr_content} onChange={(e) => onChange({ qr_content: e.target.value })} />
            </Field>
          </div>
          {t.qr_content.trim() && <QrCodeSvg value={t.qr_content.trim()} size={104} ariaLabel="Ticket QR code" />}
        </div>
      )}
      {t.kind === "link" && (
        <Field label="Ticket link" required error={error}>
          <input type="url" className={inputClass} value={t.url} onChange={(e) => onChange({ url: e.target.value })} placeholder="https://" />
        </Field>
      )}
    </div>
  );
}
