import { useState } from "react";
import { FileUp, Link2, Pencil, Plus, Search, Trash2 } from "lucide-react";
import { api, call } from "../../api/client.ts";
import { useToast } from "../../components/Toast.tsx";
import { useWorkflows } from "../../api/queries.ts";
import MoneyText from "../../components/MoneyText.tsx";
import { Button, EmptyState, ErrorBanner, Spinner, inputCls } from "../../components/ui.tsx";
import ManualRunModal from "../workflows/components/ManualRunModal.tsx";
import { useDebounced } from "../../lib/hooks.ts";
import { formatDate } from "../../lib/format.ts";
import BulkEditLedgerModal from "./BulkEditLedgerModal.tsx";
import LedgerFormDrawer from "./LedgerFormDrawer.tsx";
import { CategoryPill, Pill, UserLabel, confirmDelete } from "./common.tsx";
import {
  LEDGER_KIND_LABEL,
  byId,
  isIncoming,
  isTransfer,
  ownerQuery,
  plural,
  useAccounts,
  useCategories,
  useCreditCards,
  useFinanceAction,
  useFinanceUsers,
  useLedger,
  type LedgerKind,
  type LedgerRow,
  type Owner,
} from "./financeData.ts";

const PAGE = 200;
/** UI preference only: which workflow imports bank CSVs. */
const CSV_WORKFLOW_KEY = "caviar.finance.csv_workflow_id";

const AMOUNT_COLOR: Record<LedgerKind, string> = {
  expense: "text-bright",
  income: "text-accent-green",
  transfer_out: "text-muted",
  transfer_in: "text-muted",
};

export default function LedgerTab({ owner }: { owner: Owner }) {
  const [filter, setFilter] = useState({ from: "", to: "", account_id: "", credit_card_id: "", category_id: "", kind: "" as LedgerKind | "" });
  const [search, setSearch] = useState("");
  const [page, setPage] = useState(0);
  const debounced = useDebounced(search.trim(), 300);
  const ledger = useLedger({
    from: filter.from || undefined,
    to: filter.to || undefined,
    account_id: filter.account_id || undefined,
    credit_card_id: filter.credit_card_id || undefined,
    category_id: filter.category_id || undefined,
    kind: filter.kind || undefined,
    search: debounced || undefined,
    ...ownerQuery(owner),
    limit: PAGE,
    offset: page * PAGE,
  });
  const accounts = useAccounts();
  const cards = useCreditCards();
  const categories = useCategories();
  const users = useFinanceUsers();
  const { busy, run } = useFinanceAction();
  const [editing, setEditing] = useState<LedgerRow | "new" | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [bulkEditing, setBulkEditing] = useState<LedgerRow[] | null>(null);
  const toast = useToast();
  const goTo = (page: number) => {
    setPage(page);
    setSelected(new Set());
  };
  const update = (patch: Partial<typeof filter>) => {
    setFilter({ ...filter, ...patch });
    goTo(0);
  };
  const toggle = (id: string) =>
    setSelected((s) => {
      const next = new Set(s);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  const error = ledger.error ?? accounts.error ?? cards.error ?? categories.error ?? users.error;
  const ready = ledger.data && accounts.data && cards.data && categories.data && users.data;
  const rows = ledger.data ?? [];
  // Only rows still on screen can stay selected.
  const chosen = rows.filter((r) => selected.has(r.id));
  const deleteChosen = async () => {
    const paying = chosen.filter((r) => r.linked_invoice_ids.length > 0).length;
    const note = paying > 0 ? ` (${paying} linked to invoices, which lose that payment)` : "";
    if (!confirmDelete(`${plural(chosen.length, "selected ledger row")}${note}`)) return;
    const res = await run("bulk-delete", () =>
      call(api.POST("/api/v1/finance/ledger/bulk-delete", { body: { ledger_row_ids: chosen.map((r) => r.id) } })),
    );
    if (!res) return;
    toast({ kind: "success", message: `Deleted ${plural(res.affected, "ledger row")}` });
    setSelected(new Set());
  };
  const accountMap = byId(accounts.data);
  const cardMap = byId(cards.data);
  const categoryMap = byId(categories.data);
  const userMap = byId(users.data);
  const currencies = new Set(rows.map((r) => r.currency));
  const currency = rows[0]?.currency ?? "EUR";
  const income = rows.filter((r) => r.kind === "income").reduce((s, r) => s + r.amount_cents, 0);
  const expense = rows.filter((r) => r.kind === "expense").reduce((s, r) => s + r.amount_cents, 0);

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end gap-2">
        <label className="flex flex-col gap-0.5 text-[11px] text-muted">
          From
          <input type="date" className={inputCls("w-36")} value={filter.from} onChange={(e) => update({ from: e.target.value })} />
        </label>
        <label className="flex flex-col gap-0.5 text-[11px] text-muted">
          To
          <input type="date" className={inputCls("w-36")} value={filter.to} onChange={(e) => update({ to: e.target.value })} />
        </label>
        <select className={inputCls("w-36")} value={filter.kind} onChange={(e) => update({ kind: e.target.value as LedgerKind | "" })} aria-label="Kind">
          <option value="">All kinds</option>
          <option value="expense">Expenses</option>
          <option value="income">Income</option>
          <option value="transfer_out">Transfer out</option>
          <option value="transfer_in">Transfer in</option>
        </select>
        <select className={inputCls("w-40")} value={filter.account_id} onChange={(e) => update({ account_id: e.target.value })} aria-label="Account">
          <option value="">All accounts</option>
          {(accounts.data ?? []).map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
        </select>
        <select className={inputCls("w-40")} value={filter.credit_card_id} onChange={(e) => update({ credit_card_id: e.target.value })} aria-label="Card">
          <option value="">Any card</option>
          {(cards.data ?? []).map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
        </select>
        <select className={inputCls("w-40")} value={filter.category_id} onChange={(e) => update({ category_id: e.target.value })} aria-label="Category">
          <option value="">All categories</option>
          {(categories.data ?? []).map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
        </select>
        <div className="relative">
          <Search className="absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted" aria-hidden />
          <input className={inputCls("w-56 pl-8")} placeholder="Description or merchant" value={search} onChange={(e) => { setSearch(e.target.value); goTo(0); }} aria-label="Search ledger" />
        </div>
        <div className="ml-auto flex flex-wrap justify-end gap-2">
          {ready && chosen.length > 0 && (
            <>
              <Button icon={Pencil} onClick={() => setBulkEditing(chosen)}>Bulk edit ({chosen.length})</Button>
              <Button icon={Trash2} busy={busy === "bulk-delete"} className="hover:text-accent-red" onClick={() => void deleteChosen()}>
                Delete selected ({chosen.length})
              </Button>
            </>
          )}
          <CsvImportButton />
          <Button variant="primary" icon={Plus} disabled={!accounts.data?.length} title={accounts.data?.length ? undefined : "Add a bank account first"} onClick={() => setEditing("new")}>
            Add entry
          </Button>
        </div>
      </div>

      {error ? (
        <ErrorBanner error={error} />
      ) : !ready ? (
        <Spinner />
      ) : rows.length === 0 ? (
        <EmptyState>No ledger entries match.</EmptyState>
      ) : (
        <div className="overflow-x-auto rounded-md border border-subtle bg-surface">
          <table className="w-full text-[13px]">
            <thead className="border-b border-subtle text-left text-[11px] tracking-wide text-muted uppercase">
              <tr>
                <th className="w-8 px-3 py-2">
                  <input
                    type="checkbox"
                    aria-label="Select all ledger rows"
                    checked={chosen.length === rows.length}
                    onChange={(e) => setSelected(new Set(e.target.checked ? rows.map((r) => r.id) : []))}
                    className="accent-[var(--accent-blue)]"
                  />
                </th>
                <th className="px-2 py-2 font-medium">Date</th>
                <th className="px-2 py-2 font-medium">Description</th>
                <th className="px-2 py-2 font-medium">Account</th>
                <th className="px-2 py-2 font-medium">Category</th>
                <th className="px-2 py-2 font-medium">User</th>
                <th className="px-2 py-2 text-right font-medium">Amount</th>
                <th className="px-2 py-2 font-medium" />
                <th className="px-4 py-2" />
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => {
                const card = r.credit_card_id ? cardMap.get(r.credit_card_id) : undefined;
                return (
                  <tr key={r.id} className={`border-b border-subtle last:border-0 ${selected.has(r.id) ? "bg-accent-blue/5" : ""}`}>
                    <td className="px-3 py-2">
                      <input type="checkbox" checked={selected.has(r.id)} onChange={() => toggle(r.id)} aria-label={`Select ${r.description || r.merchant || r.date}`} className="accent-[var(--accent-blue)]" />
                    </td>
                    <td className="px-2 py-2 text-xs whitespace-nowrap text-muted">{formatDate(r.date)}</td>
                    <td className="max-w-[320px] px-2 py-2">
                      <div className="truncate text-bright" title={r.description}>{r.description || <span className="text-muted">—</span>}</div>
                      {r.merchant && <div className="truncate text-[11px] text-muted">{r.merchant}</div>}
                    </td>
                    <td className="px-2 py-2 text-xs">
                      {accountMap.get(r.account_id)?.name ?? "Deleted account"}
                      {card && <span className="ml-1.5"><Pill tone="purple">{card.name}{card.last4 ? ` ••${card.last4}` : ""}</Pill></span>}
                    </td>
                    <td className="px-2 py-2"><CategoryPill category={r.category_id ? categoryMap.get(r.category_id) : null} /></td>
                    <td className="px-2 py-2 text-xs"><UserLabel users={userMap} id={r.user_id} /></td>
                    <td className="px-2 py-2 text-right whitespace-nowrap">
                      <MoneyText cents={isIncoming(r.kind) ? r.amount_cents : -r.amount_cents} currency={r.currency} className={AMOUNT_COLOR[r.kind]} />
                    </td>
                    <td className="px-2 py-2">
                      <div className="flex flex-wrap gap-1">
                        {isTransfer(r.kind) && <Pill>{LEDGER_KIND_LABEL[r.kind]}</Pill>}
                        {r.linked_invoice_ids.length > 0 && (
                          <Pill tone={r.allocated_cents >= r.amount_cents ? "green" : "blue"}>
                            <Link2 className="mr-1 size-3" aria-hidden />
                            {r.linked_invoice_ids.length} invoice{r.linked_invoice_ids.length === 1 ? "" : "s"}
                          </Pill>
                        )}
                        {r.excluded_from_budget && <Pill tone="amber">No budget</Pill>}
                      </div>
                    </td>
                    <td className="px-4 py-2">
                      <div className="flex justify-end gap-0.5">
                        <Button size="sm" variant="ghost" icon={Pencil} onClick={() => setEditing(r)} aria-label={`Edit ${r.description}`} />
                        <Button
                          size="sm"
                          variant="ghost"
                          icon={Trash2}
                          busy={busy === r.id}
                          className="hover:text-accent-red"
                          aria-label={`Delete ${r.description}`}
                          onClick={() =>
                            confirmDelete(r.linked_invoice_ids.length ? "this entry (its invoices lose that payment)" : "this entry") &&
                            void run(r.id, () => call(api.DELETE("/api/v1/finance/ledger/{id}", { params: { path: { id: r.id } } })), "Entry deleted")
                          }
                        />
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
            <tfoot className="border-t border-strong bg-elevated text-[13px]">
              <tr>
                <td colSpan={9} className="px-4 py-2">
                  {currencies.size > 1 ? (
                    <span className="text-xs text-muted">Totals hidden: the entries shown use several currencies.</span>
                  ) : (
                    <div className="flex flex-wrap items-center justify-end gap-x-6 gap-y-1">
                      <span className="mr-auto text-xs text-muted">
                        {rows.length} entr{rows.length === 1 ? "y" : "ies"}{rows.length === PAGE ? " on this page" : ""}
                        {rows.some((r) => isTransfer(r.kind)) && " · transfers excluded from totals"}
                      </span>
                      <span>Income <MoneyText cents={income} currency={currency} className="text-accent-green" /></span>
                      <span>Expenses <MoneyText cents={expense} currency={currency} /></span>
                      <span>Net <MoneyText cents={income - expense} currency={currency} signed /></span>
                    </div>
                  )}
                </td>
              </tr>
            </tfoot>
          </table>
        </div>
      )}
      {(page > 0 || rows.length === PAGE) && (
        <div className="flex items-center justify-end gap-2 text-xs text-muted">
          <Button size="sm" disabled={page === 0} onClick={() => goTo(page - 1)}>Newer</Button>
          <span>Page {page + 1}</span>
          <Button size="sm" disabled={rows.length < PAGE} onClick={() => goTo(page + 1)}>Older</Button>
        </div>
      )}
      {bulkEditing && accounts.data && cards.data && categories.data && users.data && (
        <BulkEditLedgerModal
          rows={bulkEditing}
          accounts={accounts.data}
          cards={cards.data}
          categories={categories.data}
          users={users.data}
          onClose={() => setBulkEditing(null)}
          onSuccess={() => setSelected(new Set())}
        />
      )}
      {editing && accounts.data && cards.data && categories.data && users.data && (
        <LedgerFormDrawer
          row={editing === "new" ? null : editing}
          accounts={accounts.data}
          cards={cards.data}
          categories={categories.data}
          users={users.data}
          onClose={() => setEditing(null)}
        />
      )}
    </div>
  );
}

/** Pick an active workflow once (remembered locally), then upload a bank CSV to it. */
function CsvImportButton() {
  const workflows = useWorkflows();
  const active = (workflows.data ?? []).filter((w) => w.status === "active");
  const [workflowId, setWorkflowId] = useState(() => localStorage.getItem(CSV_WORKFLOW_KEY) ?? "");
  const [open, setOpen] = useState(false);
  const chosen = active.find((w) => w.id === workflowId);
  const choose = (id: string) => {
    setWorkflowId(id);
    if (id) localStorage.setItem(CSV_WORKFLOW_KEY, id);
    else localStorage.removeItem(CSV_WORKFLOW_KEY);
  };
  return (
    <div className="flex items-center">
      <select
        className={inputCls("w-48 rounded-r-none")}
        value={chosen ? chosen.id : ""}
        onChange={(e) => choose(e.target.value)}
        aria-label="Bank CSV import workflow"
        title="Workflow that imports a bank CSV"
      >
        <option value="">Import workflow…</option>
        {active.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}
      </select>
      <Button icon={FileUp} disabled={!chosen} onClick={() => setOpen(true)} className="rounded-l-none border-l-0">
        Import CSV
      </Button>
      {open && chosen && <ManualRunModal workflowId={chosen.id} workflowName={chosen.name} inputTypeId={chosen.input_type_id} onClose={() => setOpen(false)} />}
    </div>
  );
}
