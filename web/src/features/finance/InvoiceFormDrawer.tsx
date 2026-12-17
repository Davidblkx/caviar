import { useState } from "react";
import { FileText, X } from "lucide-react";
import { api, call, postForm, filesForm } from "../../api/client.ts";
import Drawer from "../../components/Drawer.tsx";
import FileDropZone from "../../components/FileDropZone.tsx";
import { statusLabel } from "../../components/StatusBadge.tsx";
import { useToast } from "../../components/Toast.tsx";
import { Button, Field, inputCls, inputClass, textareaClass } from "../../components/ui.tsx";
import { formatBytes } from "../../lib/format.ts";
import { UserSelect } from "./common.tsx";
import {
  blankToNull,
  normalizeProvider,
  saveProviderRule,
  today,
  useFileMeta,
  useFinanceAction,
  useProviderMappings,
  type Category,
  type FinanceUser,
  type Invoice,
  type InvoiceStatus,
  type MatchMode,
  type StoredFile,
} from "./financeData.ts";
import { centsToDecimalInput, parseDecimalToCents } from "./moneyUtils.ts";

const ACCEPT = [".pdf", ".png", ".jpg", ".jpeg", ".webp", ".txt", ".csv"];

/** Statuses a person sets by hand; the others follow from payments and the due date. */
const MANUAL_STATUSES = ["undefined", "unpaid", "cancelled"] as const satisfies readonly InvoiceStatus[];
type ManualStatus = (typeof MANUAL_STATUSES)[number];

/** The manual status behind a stored one (an overdue invoice was set to Not Paid). */
function manualStatus(status: InvoiceStatus | undefined): ManualStatus {
  if (status === "cancelled") return "cancelled";
  if (status === "unpaid" || status === "overdue") return "unpaid";
  return "undefined";
}

export default function InvoiceFormDrawer({
  invoice,
  users,
  categories,
  currency,
  onClose,
}: {
  invoice: Invoice | null;
  users: FinanceUser[];
  categories: Category[];
  currency: string;
  onClose: () => void;
}) {
  const [f, setF] = useState({
    provider: invoice?.provider ?? "",
    reference: invoice?.reference ?? "",
    description: invoice?.description ?? "",
    amount: invoice ? centsToDecimalInput(invoice.amount_cents) : "",
    currency: invoice?.currency ?? currency,
    invoice_date: invoice?.invoice_date ?? today(),
    due_date: invoice?.due_date ?? "",
    category_id: invoice?.category_id ?? null,
    user_id: invoice?.user_id ?? null,
    status: manualStatus(invoice?.status),
  });
  const [fileIds, setFileIds] = useState<string[]>(invoice?.file_ids ?? []);
  const [newFiles, setNewFiles] = useState<File[]>([]);
  const [touched, setTouched] = useState(false);
  const [saveRule, setSaveRule] = useState(false);
  const [ruleMode, setRuleMode] = useState<MatchMode | null>(null);
  const mappings = useProviderMappings();
  const toast = useToast();
  const { busy, run } = useFinanceAction();
  const set = (k: keyof typeof f) => (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) =>
    setF({ ...f, [k]: e.target.value });

  const cents = parseDecimalToCents(f.amount);
  const errors = {
    provider: f.provider.trim() ? undefined : "Required",
    amount: cents === null ? "Enter an amount like 42,10" : undefined,
    currency: /^[A-Za-z]{3}$/.test(f.currency.trim()) ? undefined : "3 letters",
    invoice_date: f.invoice_date ? undefined : "Required",
    due_date: !f.due_date ? "Required" : f.due_date < f.invoice_date ? "Before the invoice date" : undefined,
  };
  const valid = Object.values(errors).every((e) => !e);
  const paidSomething = (invoice?.paid_cents ?? 0) > 0;

  const ruleProvider = normalizeProvider(f.provider);
  const rule = mappings.data?.find((m) => m.provider_pattern === ruleProvider);
  const canSaveRule = !!mappings.data && ruleProvider !== "" && f.category_id !== null;
  const ruleExists = canSaveRule && rule?.category_id === f.category_id;
  const mode = ruleMode ?? rule?.match_mode ?? "contains";

  const save = async () => {
    setTouched(true);
    if (!valid || cents === null) return;
    const ruleCategory = saveRule && canSaveRule && !ruleExists ? f.category_id : null;
    const saved = invoice ? "Invoice updated" : "Invoice created";
    const ok = await run(
      "save",
      async () => {
        // Upload new attachments first so the invoice references stored files.
        const uploaded = newFiles.length
          ? await postForm<StoredFile[]>("/api/v1/files", filesForm(newFiles))
          : [];
        const body = {
          provider: f.provider.trim(),
          reference: blankToNull(f.reference),
          description: blankToNull(f.description),
          amount_cents: cents,
          currency: f.currency.trim().toUpperCase(),
          invoice_date: f.invoice_date,
          due_date: f.due_date,
          category_id: f.category_id,
          user_id: f.user_id,
          // Linked payments decide the status; it can only be set while none is linked.
          ...(paidSomething ? {} : { status: f.status }),
          file_ids: [...fileIds, ...uploaded.map((u) => u.id)],
        };
        return invoice
          ? call(api.PUT("/api/v1/finance/invoices/{id}", { params: { path: { id: invoice.id } }, body }))
          : call(api.POST("/api/v1/finance/invoices", { body }));
      },
      ruleCategory ? undefined : saved,
    );
    if (!ok) return;
    if (ruleCategory) {
      // The invoice is stored by now: a failing rule must not invite saving it twice.
      const ruleOk = await run("save", () => saveProviderRule(rule, ruleProvider, mode, ruleCategory));
      toast({ kind: "success", message: ruleOk ? `${saved} & rule saved` : saved });
    }
    onClose();
  };

  return (
    <Drawer
      title={invoice ? `Edit invoice · ${invoice.provider}` : "New invoice"}
      onClose={onClose}
      onSubmit={() => void save()}
      width="max-w-lg"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" busy={busy === "save"}>{invoice ? "Save" : "Create"}</Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label="Provider" required error={touched ? errors.provider : undefined}>
          <input className={inputClass} value={f.provider} onChange={set("provider")} placeholder="EDP Comercial" />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Reference"><input className={inputCls("font-mono")} value={f.reference} onChange={set("reference")} /></Field>
          <div className="grid grid-cols-[1fr_72px] gap-2">
            <Field label="Amount" required error={touched ? errors.amount : undefined}>
              <input className={inputCls("font-mono")} inputMode="decimal" value={f.amount} onChange={set("amount")} placeholder="42,10" />
            </Field>
            <Field label="Cur." error={touched ? errors.currency : undefined}>
              <input className={inputCls("font-mono uppercase")} maxLength={3} value={f.currency} onChange={set("currency")} aria-label="Currency" />
            </Field>
          </div>
        </div>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Invoice date" required error={touched ? errors.invoice_date : undefined}>
            <input type="date" className={inputClass} value={f.invoice_date} onChange={set("invoice_date")} />
          </Field>
          <Field label="Due date" required error={touched ? errors.due_date : undefined}>
            <input type="date" className={inputClass} value={f.due_date} onChange={set("due_date")} />
          </Field>
        </div>
        <Field label="Description">
          <textarea className={`${textareaClass} h-16 font-sans text-[13px]`} value={f.description} onChange={set("description")} />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Category" hint="Leave blank to auto-assign via provider rules">
            <select className={inputClass} value={f.category_id ?? ""} onChange={(e) => setF({ ...f, category_id: e.target.value || null })}>
              <option value="">Auto</option>
              {categories.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
            </select>
          </Field>
          <Field label="For"><UserSelect users={users} value={f.user_id} onChange={(user_id) => setF({ ...f, user_id })} /></Field>
        </div>
        {ruleExists ? (
          <p className="text-xs text-muted">Provider rule already maps “{ruleProvider}” to this category.</p>
        ) : (
          canSaveRule && (
            <div className="flex min-h-8 flex-wrap items-center gap-2 text-[13px]">
              <label className="flex min-w-0 cursor-pointer items-center gap-2">
                <input type="checkbox" checked={saveRule} onChange={(e) => setSaveRule(e.target.checked)} className="accent-[var(--accent-blue)]" />
                <span className="min-w-0 [overflow-wrap:anywhere]">
                  {rule ? "Update provider rule for" : "Also save provider rule for"} <code className="font-mono text-bright">{ruleProvider}</code>
                </span>
              </label>
              {saveRule && (
                <select className={inputCls("w-28")} value={mode} onChange={(e) => setRuleMode(e.target.value as MatchMode)} aria-label="Rule match mode">
                  <option value="contains">contains</option>
                  <option value="exact">exact</option>
                </select>
              )}
            </div>
          )
        )}
        <Field
          label="Status"
          hint="Paid and partially paid follow from linked ledger statements; Overdue applies to Not Paid invoices past due date."
        >
          {paidSomething ? (
            <select className={inputClass} disabled value="">
              <option value="">{statusLabel(invoice?.status ?? "paid")} (unlink its payments to change)</option>
            </select>
          ) : (
            <select className={inputClass} value={f.status} onChange={(e) => setF({ ...f, status: e.target.value as ManualStatus })}>
              {MANUAL_STATUSES.map((s) => <option key={s} value={s}>{statusLabel(s)}</option>)}
            </select>
          )}
        </Field>
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1 text-[13px] text-muted">Attachments</legend>
          {fileIds.length > 0 && (
            <ul className="flex flex-col gap-1">
              {fileIds.map((id) => (
                <AttachedFile key={id} id={id} onRemove={() => setFileIds((ids) => ids.filter((x) => x !== id))} />
              ))}
            </ul>
          )}
          <FileDropZone files={newFiles} onChange={setNewFiles} accept={ACCEPT} multiple />
        </fieldset>
      </div>
    </Drawer>
  );
}

function AttachedFile({ id, onRemove }: { id: string; onRemove: () => void }) {
  const meta = useFileMeta(id);
  return (
    <li className="flex items-center gap-2 rounded border border-subtle px-2 py-1 text-[12px]">
      <FileText className="size-3.5 text-muted" aria-hidden />
      <span className="min-w-0 flex-1 truncate">{meta.data?.original_filename ?? "…"}</span>
      {meta.data && <span className="font-mono text-[10px] text-muted">{formatBytes(meta.data.size_bytes)}</span>}
      <button type="button" onClick={onRemove} className="text-muted hover:text-accent-red" aria-label="Detach file" title="Detach (the file stays stored)">
        <X className="size-3.5" />
      </button>
    </li>
  );
}
