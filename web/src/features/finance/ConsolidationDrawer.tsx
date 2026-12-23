import { useMemo, useState } from "react";
import { useQueries } from "@tanstack/react-query";
import { Link2, Search, Unlink } from "lucide-react";
import { api, call } from "../../api/client.ts";
import Drawer from "../../components/Drawer.tsx";
import MoneyText from "../../components/MoneyText.tsx";
import { Button, ErrorBanner, Field, Spinner, Tabs, inputClass, inputCls } from "../../components/ui.tsx";
import { useDebounced } from "../../lib/hooks.ts";
import { formatDate } from "../../lib/format.ts";
import { Pill } from "./common.tsx";
import {
  LEDGER_KIND_LABEL,
  blankToNull,
  isTransfer,
  remainingCents,
  today,
  useAccounts,
  useCreditCards,
  useFinanceAction,
  useLedger,
  type Invoice,
  type LedgerRow,
} from "./financeData.ts";
import { centsToDecimalInput, parseDecimalToCents } from "./moneyUtils.ts";

type Mode = "pay" | "match";

/**
 * Pay one invoice (creating its ledger row), or match one or more invoices against an
 * existing bank debit: 1:1, N:1 (one debit, several invoices) and, over several matches,
 * 1:N (installments). Existing links can be undone here too.
 */
export default function ConsolidationDrawer({ invoiceIds, onClose }: { invoiceIds: string[]; onClose: () => void }) {
  // Load each invoice so the drawer follows payments and unlinks as they happen.
  const queries = useQueries({
    queries: invoiceIds.map((id) => ({
      queryKey: ["finance", "invoice", id],
      queryFn: () => call(api.GET("/api/v1/finance/invoices/{id}", { params: { path: { id } } })),
    })),
  });
  const error = queries.find((q) => q.error)?.error;
  const invoices = queries.map((q) => q.data).filter((i): i is Invoice => i !== undefined);
  if (error || invoices.length < invoiceIds.length) {
    return (
      <Drawer title="Pay / reconcile" onClose={onClose} width="max-w-2xl">
        {error ? <ErrorBanner error={error} /> : <Spinner />}
      </Drawer>
    );
  }
  return <Consolidation invoices={invoices} onClose={onClose} />;
}

function Consolidation({ invoices, onClose }: { invoices: Invoice[]; onClose: () => void }) {
  const open = invoices.filter((i) => i.status !== "cancelled");
  const canPay = open.length === 1 && remainingCents(open[0]!) > 0;
  // An invoice marked paid by hand most likely has its bank debit in the ledger already.
  const [mode, setMode] = useState<Mode>(canPay && open[0]!.status !== "paid" ? "pay" : "match");
  const title = invoices.length === 1 ? `Pay / reconcile · ${invoices[0]!.provider}` : `Reconcile ${invoices.length} invoices`;
  const linked = invoices.filter((i) => i.allocations.length > 0);

  return (
    <Drawer title={title} onClose={onClose} width="max-w-2xl">
      <div className="flex flex-col gap-4">
        <InvoiceSummary invoices={invoices} />
        <Tabs
          tabs={[
            ...(canPay ? [{ id: "pay" as const, label: "Pay & create ledger entry" }] : []),
            { id: "match" as const, label: "Match existing ledger entry" },
          ]}
          value={mode}
          onChange={setMode}
        />
        {mode === "pay" && canPay ? (
          <PayForm invoice={open[0]!} onDone={onClose} />
        ) : open.length === 0 ? (
          <p className="text-xs text-muted">Cancelled invoices cannot be reconciled.</p>
        ) : (
          <MatchForm invoices={open} onDone={onClose} />
        )}
        {linked.length > 0 && <LinkedPayments invoices={linked} />}
      </div>
    </Drawer>
  );
}

function InvoiceSummary({ invoices }: { invoices: Invoice[] }) {
  return (
    <ul className="flex flex-col divide-y divide-[var(--border-subtle)] rounded border border-subtle text-[13px]">
      {invoices.map((i) => (
        <li key={i.id} className="flex items-center gap-3 px-3 py-2">
          <span className="min-w-0 flex-1 truncate text-bright">
            {i.provider}
            {i.reference && <span className="ml-2 font-mono text-xs text-muted">{i.reference}</span>}
          </span>
          <span className="text-xs text-muted">due {formatDate(i.due_date)}</span>
          <span className="text-right text-xs">
            <MoneyText cents={i.paid_cents} currency={i.currency} className="text-muted" /> /{" "}
            <MoneyText cents={i.amount_cents} currency={i.currency} className="text-bright" />
          </span>
        </li>
      ))}
    </ul>
  );
}

// ----------------------------------------------------------------- pay

function PayForm({ invoice, onDone }: { invoice: Invoice; onDone: () => void }) {
  const accounts = useAccounts();
  const cards = useCreditCards();
  const [accountId, setAccountId] = useState("");
  const [cardId, setCardId] = useState("");
  const [date, setDate] = useState(today());
  const [amount, setAmount] = useState(centsToDecimalInput(remainingCents(invoice)));
  const [description, setDescription] = useState("");
  const [kind, setKind] = useState<"expense" | "transfer_out">("expense");
  const [touched, setTouched] = useState(false);
  const { busy, run } = useFinanceAction();
  const cents = parseDecimalToCents(amount);
  const remaining = remainingCents(invoice);
  const errors = {
    account: accountId ? undefined : "Choose the account it was paid from",
    amount: cents === null || cents === 0 ? "Enter the amount paid" : undefined,
  };

  if (accounts.error) return <ErrorBanner error={accounts.error} />;
  if (!accounts.data || !cards.data) return <Spinner />;
  if (accounts.data.length === 0) return <p className="text-xs text-muted">Add a bank account first (Accounts & cards).</p>;

  const pay = async () => {
    setTouched(true);
    if (errors.account || errors.amount || cents === null) return;
    const ok = await run(
      "pay",
      () =>
        call(
          api.POST("/api/v1/finance/invoices/{id}/pay", {
            params: { path: { id: invoice.id } },
            body: { account_id: accountId, credit_card_id: cardId || null, date, amount_cents: cents, description: blankToNull(description), kind },
          }),
        ),
      cents < remaining ? "Partial payment recorded" : "Invoice paid",
    );
    if (ok) onDone();
  };

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <div className="flex gap-1" role="radiogroup" aria-label="Payment kind">
          {(["expense", "transfer_out"] as const).map((k) => (
            <button
              key={k}
              type="button"
              role="radio"
              aria-checked={kind === k}
              onClick={() => setKind(k)}
              className={`h-7 rounded border px-3 text-[12px] ${
                kind === k ? "border-accent-blue bg-accent-blue/15 text-bright" : "border-subtle text-muted hover:text-bright"
              }`}
            >
              {LEDGER_KIND_LABEL[k]}
            </button>
          ))}
        </div>
        {kind === "transfer_out" && (
          <span className="text-xs text-muted">Not counted in budgets or Overview expenses. Use it for credit card bills.</span>
        )}
      </div>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Paid from account" required error={touched ? errors.account : undefined}>
          <select className={inputClass} value={accountId} onChange={(e) => setAccountId(e.target.value)}>
            <option value="">Choose…</option>
            {accounts.data.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
          </select>
        </Field>
        <Field label="With card">
          <select className={inputClass} value={cardId} onChange={(e) => setCardId(e.target.value)}>
            <option value="">None</option>
            {cards.data.map((c) => <option key={c.id} value={c.id}>{c.name}{c.last4 ? ` ••${c.last4}` : ""}</option>)}
          </select>
        </Field>
        <Field label="Date"><input type="date" className={inputClass} value={date} onChange={(e) => setDate(e.target.value)} /></Field>
        <Field
          label={`Amount (${invoice.currency})`}
          required
          error={touched ? errors.amount : undefined}
          hint={cents !== null && cents < remaining ? "Partial payment" : cents !== null && cents > remaining ? "More than owed: the extra stays unallocated" : undefined}
        >
          <input className={inputCls("font-mono")} inputMode="decimal" value={amount} onChange={(e) => setAmount(e.target.value)} />
        </Field>
      </div>
      <Field label="Ledger description" hint={`Defaults to the provider (${invoice.provider})`}>
        <input className={inputClass} value={description} onChange={(e) => setDescription(e.target.value)} />
      </Field>
      <div>
        <Button variant="success" busy={busy === "pay"} onClick={() => void pay()}>Record payment</Button>
      </div>
    </div>
  );
}

// ----------------------------------------------------------------- match

function MatchForm({ invoices, onDone }: { invoices: Invoice[]; onDone: () => void }) {
  const [search, setSearch] = useState("");
  const debounced = useDebounced(search.trim(), 300);
  // One query per kind that can pay, so that income does not use up the limit.
  const expenses = useLedger({ kind: "expense", search: debounced || undefined, limit: 200 });
  const transfers = useLedger({ kind: "transfer_out", search: debounced || undefined, limit: 200 });
  const ledgerError = expenses.error ?? transfers.error;
  const candidates =
    expenses.data && transfers.data
      ? [...expenses.data, ...transfers.data].sort((a, b) => b.date.localeCompare(a.date))
      : undefined;
  const [rowId, setRowId] = useState<string | null>(null);
  // Allocation per invoice, as typed. Defaults to what is still owed.
  const [amounts, setAmounts] = useState<Record<string, string>>(() =>
    Object.fromEntries(invoices.map((i) => [i.id, centsToDecimalInput(remainingCents(i))])),
  );
  const { busy, run } = useFinanceAction();

  // Re-linking a pair replaces its allocation, so a row's capacity for these invoices
  // includes what it already gives them.
  const ids = useMemo(() => new Set(invoices.map((i) => i.id)), [invoices]);
  const existing = (row: LedgerRow) =>
    invoices.reduce((sum, i) => sum + (i.allocations.find((a) => a.ledger_row_id === row.id)?.allocated_cents ?? 0), 0);
  const capacity = (row: LedgerRow) => row.amount_cents - row.allocated_cents + existing(row);
  const rows = (candidates ?? []).filter((r) => capacity(r) > 0 || r.linked_invoice_ids.some((id) => ids.has(id)));
  const row = rows.find((r) => r.id === rowId) ?? null;

  const parsed = invoices.map((i) => {
    const cents = parseDecimalToCents(amounts[i.id] ?? "");
    const current = row ? (i.allocations.find((a) => a.ledger_row_id === row.id)?.allocated_cents ?? 0) : 0;
    const max = remainingCents(i) + current;
    const error = cents === null || cents === 0 ? "Enter an amount" : cents > max ? `At most ${centsToDecimalInput(max)}` : undefined;
    return { invoice: i, cents: cents ?? 0, error };
  });
  const total = parsed.reduce((s, p) => s + p.cents, 0);
  const cap = row ? capacity(row) : 0;
  const over = row !== null && total > cap;
  const valid = row !== null && !over && parsed.every((p) => !p.error);
  const currency = invoices[0]!.currency;

  const submit = async () => {
    if (!valid || !row) return;
    const ok = await run(
      "match",
      () =>
        call(
          api.POST("/api/v1/finance/invoices/reconcile", {
            body: { links: parsed.map((p) => ({ invoice_id: p.invoice.id, ledger_row_id: row.id, allocated_cents: p.cents })) },
          }),
        ),
      invoices.length > 1 ? `Matched ${invoices.length} invoices` : "Invoice matched",
    );
    if (ok) onDone();
  };

  return (
    <div className="flex flex-col gap-3">
      <section>
        <h3 className="mb-1 text-[11px] font-semibold tracking-wide text-muted uppercase">Allocate</h3>
        <ul className="flex flex-col gap-1.5">
          {parsed.map((p) => (
            <li key={p.invoice.id} className="flex items-start gap-2 text-[13px]">
              <span className="min-w-0 flex-1 truncate pt-1.5">{p.invoice.provider}</span>
              <div className="w-36">
                <input
                  className={inputCls(`font-mono ${p.error ? "border-accent-red" : ""}`)}
                  inputMode="decimal"
                  value={amounts[p.invoice.id] ?? ""}
                  onChange={(e) => setAmounts({ ...amounts, [p.invoice.id]: e.target.value })}
                  aria-label={`Amount for ${p.invoice.provider}`}
                />
                {p.error && <span className="text-[11px] text-accent-red">{p.error}</span>}
              </div>
            </li>
          ))}
        </ul>
      </section>

      <section className="flex flex-col gap-2">
        <h3 className="text-[11px] font-semibold tracking-wide text-muted uppercase">Ledger entry (expenses and outgoing transfers with room left)</h3>
        <div className="relative">
          <Search className="absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted" aria-hidden />
          <input className={inputCls("pl-8")} placeholder="Search description or merchant" value={search} onChange={(e) => setSearch(e.target.value)} aria-label="Search ledger" />
        </div>
        {ledgerError ? (
          <ErrorBanner error={ledgerError} />
        ) : !candidates ? (
          <Spinner />
        ) : rows.length === 0 ? (
          <p className="text-xs text-muted">No expenses or outgoing transfers with an unallocated amount{debounced ? " match" : ""}.</p>
        ) : (
          <ul className="flex max-h-72 flex-col overflow-auto rounded border border-subtle" role="radiogroup" aria-label="Ledger entry">
            {rows.map((r) => (
              <li key={r.id}>
                <label className={`flex cursor-pointer items-center gap-3 border-b border-subtle px-3 py-2 text-[12px] last:border-0 ${r.id === rowId ? "bg-accent-blue/10" : "hover:bg-hover"}`}>
                  <input type="radio" name="ledger-row" checked={r.id === rowId} onChange={() => setRowId(r.id)} className="accent-[var(--accent-blue)]" />
                  <span className="w-24 shrink-0 whitespace-nowrap tabular-nums text-muted">{formatDate(r.date)}</span>
                  <span className="min-w-0 flex-1 truncate text-bright">
                    {r.description}
                    {r.merchant && <span className="ml-1 text-muted">· {r.merchant}</span>}
                  </span>
                  {isTransfer(r.kind) && <Pill>{LEDGER_KIND_LABEL[r.kind]}</Pill>}
                  <MoneyText cents={r.amount_cents} currency={r.currency} />
                  <span className="w-28 text-right text-muted">
                    <MoneyText cents={capacity(r)} currency={r.currency} /> free
                  </span>
                </label>
              </li>
            ))}
          </ul>
        )}
      </section>

      <div className={`flex items-center justify-between rounded border px-3 py-2 text-[13px] ${over ? "border-accent-red/60 text-accent-red" : "border-subtle"}`}>
        <span>
          Allocating <MoneyText cents={total} currency={currency} className="text-bright" />
          {row && (
            <>
              {" "}of <MoneyText cents={cap} currency={row.currency} /> free on this entry
            </>
          )}
        </span>
        {over && <span>Exceeds the entry by <MoneyText cents={total - cap} currency={currency} /></span>}
      </div>
      <div>
        <Button variant="primary" icon={Link2} busy={busy === "match"} disabled={!valid} onClick={() => void submit()}>
          Match
        </Button>
      </div>
    </div>
  );
}

// ----------------------------------------------------------------- linked

function LinkedPayments({ invoices }: { invoices: Invoice[] }) {
  const { busy, run } = useFinanceAction();
  return (
    <section className="flex flex-col gap-2 border-t border-subtle pt-3">
      <h3 className="text-[11px] font-semibold tracking-wide text-muted uppercase">Linked payments</h3>
      <ul className="flex flex-col divide-y divide-[var(--border-subtle)] rounded border border-subtle">
        {invoices.flatMap((i) =>
          i.allocations.map((a) => {
            const key = `${i.id}:${a.ledger_row_id}`;
            return (
              <li key={key} className="flex items-center gap-3 px-3 py-2 text-[12px]">
                {invoices.length > 1 && <span className="w-28 truncate text-muted">{i.provider}</span>}
                <span className="w-24 shrink-0 whitespace-nowrap tabular-nums text-muted">{formatDate(a.date)}</span>
                <span className="min-w-0 flex-1 truncate">{a.description}</span>
                <MoneyText cents={a.allocated_cents} currency={i.currency} />
                <Button
                  size="sm"
                  variant="ghost"
                  icon={Unlink}
                  busy={busy === key}
                  className="hover:text-accent-red"
                  onClick={() =>
                    window.confirm("Unlink this payment? The ledger entry stays; the invoice goes back to partially paid, or to Undefined once nothing is linked.") &&
                    void run(
                      key,
                      () =>
                        call(
                          api.DELETE("/api/v1/finance/reconciliations/{invoice_id}/{ledger_row_id}", {
                            params: { path: { invoice_id: i.id, ledger_row_id: a.ledger_row_id } },
                          }),
                        ),
                      "Payment unlinked",
                    )
                  }
                >
                  Unlink
                </Button>
              </li>
            );
          }),
        )}
      </ul>
    </section>
  );
}
