import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api, call } from "../../api/client.ts";
import { formatMoney } from "../../components/MoneyText.tsx";
import { inputClass } from "../../components/ui.tsx";
import { useDebounced } from "../../lib/hooks.ts";
import { formatDate } from "../../lib/format.ts";
import type { Invoice } from "./financeData.ts";

const invoiceLabel = (i: Invoice) =>
  `${i.provider} · ${formatMoney(i.amount_cents, i.currency)} · ${formatDate(i.invoice_date)}${i.reference ? ` · ${i.reference}` : ""}`;

/** Search recent invoices by provider and link one. */
export default function InvoicePicker({ value, onChange }: { value: string | null; onChange: (id: string | null) => void }) {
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
