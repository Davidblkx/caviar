import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { useSearchParams } from "react-router-dom";
import { Link2, Paperclip, Pencil, Plus, Tag, Trash2, Wallet } from "lucide-react";
import { api, call } from "../../api/client.ts";
import MoneyText from "../../components/MoneyText.tsx";
import { useToast } from "../../components/Toast.tsx";
import StatusBadge, { statusLabel } from "../../components/StatusBadge.tsx";
import { Button, EmptyState, ErrorBanner, Spinner, inputCls } from "../../components/ui.tsx";
import { useDebounced } from "../../lib/hooks.ts";
import { formatDate } from "../../lib/format.ts";
import BulkEditInvoicesModal from "./BulkEditInvoicesModal.tsx";
import ConsolidationDrawer from "./ConsolidationDrawer.tsx";
import CreateRulesModal from "./CreateRulesModal.tsx";
import FilesModal from "./FilesModal.tsx";
import InvoiceFormDrawer from "./InvoiceFormDrawer.tsx";
import { CategoryPill, UserLabel, confirmDelete } from "./common.tsx";
import {
  byId,
  isOpen,
  ownerQuery,
  plural,
  remainingCents,
  useCategories,
  useDefaultCurrency,
  useFinanceAction,
  useFinanceUsers,
  useInvoices,
  useProviderMappings,
  type Invoice,
  type InvoiceStatus,
  type Owner,
} from "./financeData.ts";

const STATUSES: InvoiceStatus[] = ["undefined", "unpaid", "partially_paid", "overdue", "paid", "cancelled"];
const PAGE = 100;

export default function InvoicesTab({ owner }: { owner: Owner }) {
  const [params, setParams] = useSearchParams();
  const status = (STATUSES as string[]).includes(params.get("status") ?? "") ? (params.get("status") as InvoiceStatus) : undefined;
  const [categoryId, setCategoryId] = useState("");
  const [provider, setProvider] = useState("");
  const [page, setPage] = useState(0);
  const debounced = useDebounced(provider.trim(), 300);
  const invoices = useInvoices({
    status,
    category_id: categoryId || undefined,
    provider: debounced || undefined,
    ...ownerQuery(owner),
    limit: PAGE,
    offset: page * PAGE,
  });
  const users = useFinanceUsers();
  const categories = useCategories();
  const mappings = useProviderMappings();
  const currency = useDefaultCurrency();
  const { busy, run } = useFinanceAction();
  const toast = useToast();
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [editing, setEditing] = useState<Invoice | "new" | null>(null);
  const [reconciling, setReconciling] = useState<string[] | null>(null);
  const [bulkEditing, setBulkEditing] = useState<Invoice[] | null>(null);
  const [creatingRulesFor, setCreatingRulesFor] = useState<Invoice[] | null>(null);
  const [viewing, setViewing] = useState<Invoice | null>(null);
  // `?invoice=<id>` (e.g. from a package) opens that invoice.
  const linkedId = params.get("invoice");
  const linked = useQuery({
    queryKey: ["finance", "invoice", linkedId],
    queryFn: () => call(api.GET("/api/v1/finance/invoices/{id}", { params: { path: { id: linkedId! } } })),
    enabled: !!linkedId,
  });
  const closeLinked = () => {
    const p = new URLSearchParams(params);
    p.delete("invoice");
    setParams(p, { replace: true });
  };

  const setStatus = (s: InvoiceStatus | undefined) => {
    const p = new URLSearchParams(params);
    if (s) p.set("status", s);
    else p.delete("status");
    setParams(p, { replace: true });
    setPage(0);
    setSelected(new Set());
  };

  const error = invoices.error ?? users.error ?? categories.error ?? mappings.error;
  const rows = invoices.data ?? [];
  // Only invoices still on screen can stay selected.
  const chosen = rows.filter((i) => selected.has(i.id));
  const chosenReconcilable = chosen.filter((i) => i.status !== "cancelled" && remainingCents(i) > 0);
  const toggle = (id: string) =>
    setSelected((s) => {
      const next = new Set(s);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  const deleteChosen = async () => {
    const linked = chosen.filter((i) => i.allocations.length > 0).length;
    if (!confirmDelete(`${plural(chosen.length, "selected invoice")}${linked > 0 ? ` (${linked} with linked payments)` : ""}`)) return;
    const res = await run("bulk-delete", () =>
      call(api.POST("/api/v1/finance/invoices/bulk-delete", { body: { invoice_ids: chosen.map((i) => i.id) } })),
    );
    if (!res) return;
    setSelected(new Set());
    toast({ kind: "success", message: `Deleted ${plural(res.affected, "invoice")}` });
  };
  const userMap = byId(users.data);
  const categoryMap = byId(categories.data);

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <div className="flex flex-wrap gap-1" role="group" aria-label="Filter by status">
          {[undefined, ...STATUSES].map((s) => (
            <button
              key={s ?? "all"}
              type="button"
              onClick={() => setStatus(s)}
              aria-pressed={status === s}
              className={`h-7 rounded-full border px-3 text-[12px] ${status === s ? "border-accent-blue bg-accent-blue/15 text-bright" : "border-subtle text-muted hover:text-bright"}`}
            >
              {s ? statusLabel(s) : "All"}
            </button>
          ))}
        </div>
        <select className={inputCls("w-44")} value={categoryId} onChange={(e) => { setCategoryId(e.target.value); setPage(0); setSelected(new Set()); }} aria-label="Filter by category">
          <option value="">All categories</option>
          {(categories.data ?? []).map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
        </select>
        <input className={inputCls("w-52")} placeholder="Search provider" value={provider} onChange={(e) => { setProvider(e.target.value); setPage(0); setSelected(new Set()); }} aria-label="Search provider" />
        <div className="ml-auto flex flex-wrap justify-end gap-2">
          {chosenReconcilable.length > 0 && (
            <Button icon={Link2} onClick={() => setReconciling(chosenReconcilable.map((i) => i.id))}>
              Reconcile selected ({chosenReconcilable.length})
            </Button>
          )}
          {chosen.length > 0 && (
            <>
              <Button icon={Tag} disabled={!mappings.data} onClick={() => setCreatingRulesFor(chosen)}>
                Create rules
              </Button>
              <Button icon={Pencil} disabled={!users.data || !categories.data} onClick={() => setBulkEditing(chosen)}>
                Bulk edit ({chosen.length})
              </Button>
              <Button icon={Trash2} busy={busy === "bulk-delete"} className="hover:text-accent-red" onClick={() => void deleteChosen()}>
                Delete selected ({chosen.length})
              </Button>
            </>
          )}
          <Button variant="primary" icon={Plus} onClick={() => setEditing("new")}>New invoice</Button>
        </div>
      </div>

      {error ? (
        <ErrorBanner error={error} />
      ) : !invoices.data || !users.data || !categories.data ? (
        <Spinner />
      ) : rows.length === 0 ? (
        <EmptyState>No invoices match.</EmptyState>
      ) : (
        <div className="overflow-x-auto rounded-md border border-subtle bg-surface">
          <table className="w-full text-[13px]">
            <thead className="border-b border-subtle text-left text-[11px] tracking-wide text-muted uppercase">
              <tr>
                <th className="w-8 px-3 py-2">
                  <input
                    type="checkbox"
                    aria-label="Select all invoices"
                    checked={rows.length > 0 && chosen.length === rows.length}
                    onChange={(e) => setSelected(new Set(e.target.checked ? rows.map((i) => i.id) : []))}
                    className="accent-[var(--accent-blue)]"
                  />
                </th>
                <th className="px-2 py-2 font-medium">Provider</th>
                <th className="px-2 py-2 font-medium">Category</th>
                <th className="px-2 py-2 font-medium">User</th>
                <th className="px-2 py-2 font-medium">Invoice date</th>
                <th className="px-2 py-2 font-medium">Due</th>
                <th className="px-2 py-2 text-right font-medium">Amount / paid</th>
                <th className="px-2 py-2 font-medium">Status</th>
                <th className="px-4 py-2 text-right font-medium">Actions</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((i) => {
                const overdue = i.status === "overdue";
                const pct = i.amount_cents > 0 ? Math.min(100, (i.paid_cents * 100) / i.amount_cents) : 100;
                return (
                  <tr key={i.id} className={`border-b border-subtle last:border-0 ${selected.has(i.id) ? "bg-accent-blue/5" : ""}`}>
                    <td className="px-3 py-2">
                      <input type="checkbox" checked={selected.has(i.id)} onChange={() => toggle(i.id)} aria-label={`Select ${i.provider}`} className="accent-[var(--accent-blue)]" />
                    </td>
                    <td className="max-w-[260px] px-2 py-2">
                      <div className="truncate text-bright">{i.provider}</div>
                      {(i.reference || i.description) && (
                        <div className="truncate text-[11px] text-muted">
                          {i.reference && <span className="font-mono">{i.reference}</span>}
                          {i.reference && i.description && " · "}
                          {i.description}
                        </div>
                      )}
                    </td>
                    <td className="px-2 py-2"><CategoryPill category={i.category_id ? categoryMap.get(i.category_id) : null} /></td>
                    <td className="px-2 py-2 text-xs"><UserLabel users={userMap} id={i.user_id} /></td>
                    <td className="px-2 py-2 text-xs whitespace-nowrap text-muted">{formatDate(i.invoice_date)}</td>
                    <td className={`px-2 py-2 text-xs whitespace-nowrap ${overdue ? "font-medium text-accent-red" : "text-muted"}`}>{formatDate(i.due_date)}</td>
                    <td className="px-2 py-2 text-right">
                      <MoneyText cents={i.amount_cents} currency={i.currency} className="text-bright" />
                      {i.paid_cents > 0 && i.status !== "paid" && (
                        <div className="mt-1 ml-auto flex w-24 items-center gap-1.5">
                          <div className="h-1 flex-1 overflow-hidden rounded-full bg-elevated" role="meter" aria-valuenow={Math.round(pct)} aria-valuemin={0} aria-valuemax={100} aria-label="Paid">
                            <div className="h-full bg-accent-green" style={{ width: `${pct}%` }} />
                          </div>
                          <MoneyText cents={i.paid_cents} currency={i.currency} className="text-[10px] text-muted" />
                        </div>
                      )}
                    </td>
                    <td className="px-2 py-2"><StatusBadge status={i.status} /></td>
                    <td className="px-4 py-2">
                      <div className="flex justify-end gap-0.5">
                        {isOpen(i) && (
                          <Button size="sm" icon={Wallet} onClick={() => setReconciling([i.id])}>Pay / reconcile</Button>
                        )}
                        {/* An invoice marked paid by hand can still get its bank debit linked. */}
                        {!isOpen(i) && (i.allocations.length > 0 || i.status === "paid") && (
                          <Button
                            size="sm"
                            variant="ghost"
                            icon={Link2}
                            onClick={() => setReconciling([i.id])}
                            aria-label={i.allocations.length > 0 ? `Payments of ${i.provider}` : `Link payment to ${i.provider}`}
                            title={i.allocations.length > 0 ? "Linked payments" : "Link ledger payment"}
                          />
                        )}
                        <Button
                          size="sm"
                          variant="ghost"
                          icon={Paperclip}
                          disabled={i.file_ids.length === 0}
                          onClick={() => setViewing(i)}
                          aria-label={`${i.file_ids.length} attachments`}
                          title={i.file_ids.length ? "View files" : "No files"}
                        >
                          {i.file_ids.length > 0 ? i.file_ids.length : null}
                        </Button>
                        <Button size="sm" variant="ghost" icon={Pencil} onClick={() => setEditing(i)} aria-label={`Edit ${i.provider}`} />
                        <Button
                          size="sm"
                          variant="ghost"
                          icon={Trash2}
                          busy={busy === i.id}
                          className="hover:text-accent-red"
                          aria-label={`Delete ${i.provider}`}
                          onClick={() =>
                            confirmDelete(`the ${i.provider} invoice${i.allocations.length ? " and its payment links" : ""}`) &&
                            void run(i.id, () => call(api.DELETE("/api/v1/finance/invoices/{id}", { params: { path: { id: i.id } } })), "Invoice deleted")
                          }
                        />
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {(page > 0 || rows.length === PAGE) && (
        <div className="flex items-center justify-end gap-2 text-xs text-muted">
          <Button size="sm" disabled={page === 0} onClick={() => { setPage(page - 1); setSelected(new Set()); }}>Newer</Button>
          <span>Page {page + 1}</span>
          <Button size="sm" disabled={rows.length < PAGE} onClick={() => { setPage(page + 1); setSelected(new Set()); }}>Older</Button>
        </div>
      )}
      {linkedId && linked.error && <ErrorBanner error={linked.error} />}
      {!editing && linkedId && linked.data && users.data && categories.data && (
        <InvoiceFormDrawer invoice={linked.data} users={users.data} categories={categories.data} currency={currency} onClose={closeLinked} />
      )}
      {editing && users.data && categories.data && (
        <InvoiceFormDrawer
          invoice={editing === "new" ? null : editing}
          users={users.data}
          categories={categories.data}
          currency={currency}
          onClose={() => setEditing(null)}
        />
      )}
      {reconciling && (
        <ConsolidationDrawer
          invoiceIds={reconciling}
          onClose={() => {
            setReconciling(null);
            setSelected(new Set());
          }}
        />
      )}
      {bulkEditing && users.data && categories.data && (
        <BulkEditInvoicesModal
          invoices={bulkEditing}
          categories={categories.data}
          users={users.data}
          onClose={() => setBulkEditing(null)}
          onSuccess={() => setSelected(new Set())}
        />
      )}
      {creatingRulesFor && categories.data && mappings.data && (
        <CreateRulesModal
          invoices={creatingRulesFor}
          categories={categories.data}
          existingMappings={mappings.data}
          onClose={() => setCreatingRulesFor(null)}
          onSuccess={() => setSelected(new Set())}
        />
      )}
      {viewing && <FilesModal title={`${viewing.provider} · files`} fileIds={viewing.file_ids} onClose={() => setViewing(null)} />}
    </div>
  );
}
