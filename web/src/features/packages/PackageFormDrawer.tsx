import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api, call } from "../../api/client.ts";
import type { Package, PackageStatus } from "../../api/types.ts";
import Drawer from "../../components/Drawer.tsx";
import { formatMoney } from "../../components/MoneyText.tsx";
import { Button, Field, inputCls, inputClass, textareaClass } from "../../components/ui.tsx";
import { useDebounced } from "../../lib/hooks.ts";
import { formatDate, humanize } from "../../lib/format.ts";
import { UserSelect } from "../finance/common.tsx";
import { blankToNull, useFinanceUsers, type Invoice } from "../finance/financeData.ts";
import { STATUSES, safeUrl } from "./packageModel.ts";

export default function PackageFormDrawer({
  pkg,
  onClose,
  onSave,
  busy,
}: {
  pkg: Package | null;
  onClose: () => void;
  onSave: (body: import("../../api/schema").components["schemas"]["CreatePackageRequest"]) => Promise<boolean>;
  busy: boolean;
}) {
  const users = useFinanceUsers();
  const [f, setF] = useState({
    description: pkg?.description ?? "",
    provider: pkg?.provider ?? "",
    tracking_id: pkg?.tracking_id ?? "",
    url: pkg?.url ?? "",
    status: pkg?.status ?? ("ordered" as PackageStatus),
    expected_delivery: pkg?.expected_delivery ?? "",
    invoice_id: pkg?.invoice_id ?? null,
    user_id: pkg?.user_id ?? null,
    notes: pkg?.notes ?? "",
  });
  const [touched, setTouched] = useState(false);
  const set = (k: keyof typeof f) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement>) =>
    setF({ ...f, [k]: e.target.value });
  const errors = {
    description: f.description.trim() ? undefined : "Required",
    provider: f.provider.trim() ? undefined : "Required",
    url: f.url.trim() === "" || safeUrl(f.url.trim()) ? undefined : "Must start with http:// or https://",
  };
  const valid = Object.values(errors).every((e) => !e);

  const save = async () => {
    setTouched(true);
    if (!valid) return;
    const ok = await onSave({
      description: f.description.trim(),
      provider: f.provider.trim(),
      tracking_id: blankToNull(f.tracking_id),
      url: blankToNull(f.url),
      status: f.status,
      expected_delivery: f.expected_delivery || null,
      invoice_id: f.invoice_id,
      user_id: f.user_id,
      notes: blankToNull(f.notes),
      // The server stamps delivery time when the status becomes delivered.
      delivered_at: pkg?.delivered_at ?? null,
    });
    if (ok) onClose();
  };

  return (
    <Drawer
      title={pkg ? `Edit ${pkg.description}` : "Add package"}
      onClose={onClose}
      onSubmit={() => void save()}
      width="max-w-lg"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" busy={busy}>{pkg ? "Save" : "Add"}</Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label="Description" required error={touched ? errors.description : undefined}>
          <input className={inputClass} value={f.description} onChange={set("description")} placeholder="Desk lamp" />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Carrier / store" required error={touched ? errors.provider : undefined}>
            <input className={inputClass} value={f.provider} onChange={set("provider")} placeholder="CTT" />
          </Field>
          <Field label="Tracking id">
            <input className={inputCls("font-mono")} value={f.tracking_id} onChange={set("tracking_id")} />
          </Field>
        </div>
        <Field label="Tracking link" error={touched ? errors.url : undefined}>
          <input className={inputClass} type="url" value={f.url} onChange={set("url")} placeholder="https://" />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Status">
            <select className={inputClass} value={f.status} onChange={set("status")}>
              {STATUSES.map((s) => <option key={s} value={s}>{humanize(s)}</option>)}
            </select>
          </Field>
          <Field label="Expected delivery">
            <input type="date" className={inputClass} value={f.expected_delivery} onChange={set("expected_delivery")} />
          </Field>
        </div>
        <InvoicePicker value={f.invoice_id} onChange={(invoice_id) => setF({ ...f, invoice_id })} />
        <Field label="For">
          <UserSelect users={users.data ?? []} value={f.user_id} onChange={(user_id) => setF({ ...f, user_id })} />
        </Field>
        <Field label="Notes">
          <textarea className={`${textareaClass} h-16 font-sans text-[13px]`} value={f.notes} onChange={set("notes")} />
        </Field>
      </div>
    </Drawer>
  );
}

const invoiceLabel = (i: Invoice) =>
  `${i.provider} · ${formatMoney(i.amount_cents, i.currency)} · ${formatDate(i.invoice_date)}${i.reference ? ` · ${i.reference}` : ""}`;

/** Search recent invoices by provider and link one. */
function InvoicePicker({ value, onChange }: { value: string | null; onChange: (id: string | null) => void }) {
  const [search, setSearch] = useState("");
  const debounced = useDebounced(search.trim(), 300);
  const results = useQuery({
    queryKey: ["finance", "invoices", { provider: debounced, limit: 20 }],
    queryFn: () => call(api.GET("/api/v1/finance/invoices", { params: { query: { provider: debounced || undefined, limit: 20 } } })),
  });
  const current = useQuery({
    queryKey: ["finance", "invoice", value],
    queryFn: () => call(api.GET("/api/v1/finance/invoices/{id}", { params: { path: { id: value! } } })),
    enabled: !!value,
  });
  return (
    <fieldset className="flex flex-col gap-1.5">
      <legend className="mb-1 text-[13px] text-muted">Invoice</legend>
      {value ? (
        <div className="flex items-center gap-2 rounded border border-subtle px-2.5 py-1.5 text-[12px]">
          <span className="min-w-0 flex-1 truncate">{current.data ? invoiceLabel(current.data) : current.error ? "Deleted invoice" : "…"}</span>
          <button type="button" className="text-muted hover:text-accent-red" onClick={() => onChange(null)}>Unlink</button>
        </div>
      ) : (
        <>
          <input className={inputClass} placeholder="Search invoices by provider" value={search} onChange={(e) => setSearch(e.target.value)} aria-label="Search invoices" />
          <ul className="max-h-40 overflow-auto rounded border border-subtle">
            {(results.data ?? []).length === 0 ? (
              <li className="px-2.5 py-1.5 text-xs text-muted">{results.isLoading ? "Loading…" : "No invoices found."}</li>
            ) : (
              results.data!.map((i) => (
                <li key={i.id}>
                  <button type="button" onClick={() => onChange(i.id)} className="w-full truncate px-2.5 py-1.5 text-left text-[12px] hover:bg-hover">
                    {invoiceLabel(i)}
                  </button>
                </li>
              ))
            )}
          </ul>
        </>
      )}
    </fieldset>
  );
}
