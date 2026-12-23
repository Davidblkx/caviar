import { useState } from "react";
import { api, call } from "../../api/client.ts";
import Drawer from "../../components/Drawer.tsx";
import { Button, Field, inputCls, inputClass, textareaClass } from "../../components/ui.tsx";
import { UserSelect } from "./common.tsx";
import {
  LEDGER_KINDS,
  LEDGER_KIND_LABEL,
  blankToNull,
  isIncoming,
  isTransfer,
  today,
  useFinanceAction,
  type Account,
  type Category,
  type CreditCard,
  type FinanceUser,
  type LedgerKind,
  type LedgerRow,
} from "./financeData.ts";
import { centsToDecimalInput, parseDecimalToCents } from "./moneyUtils.ts";

export default function LedgerFormDrawer({
  row,
  accounts,
  cards,
  categories,
  users,
  onClose,
}: {
  row: LedgerRow | null;
  accounts: Account[];
  cards: CreditCard[];
  categories: Category[];
  users: FinanceUser[];
  onClose: () => void;
}) {
  const [f, setF] = useState({
    kind: row?.kind ?? ("expense" as LedgerKind),
    amount: row ? centsToDecimalInput(row.amount_cents) : "",
    date: row?.date ?? today(),
    account_id: row?.account_id ?? accounts[0]?.id ?? "",
    credit_card_id: row?.credit_card_id ?? "",
    description: row?.description ?? "",
    merchant: row?.merchant ?? "",
    category_id: row?.category_id ?? "",
    user_id: row?.user_id ?? null,
    excluded_from_budget: row?.excluded_from_budget ?? false,
    notes: row?.notes ?? "",
  });
  const [touched, setTouched] = useState(false);
  const { busy, run } = useFinanceAction();
  const set = (k: keyof typeof f) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement>) =>
    setF({ ...f, [k]: e.target.value });
  const account = accounts.find((a) => a.id === f.account_id);
  const cents = parseDecimalToCents(f.amount);
  const errors = {
    amount:
      cents === null || cents === 0
        ? "Enter a positive amount (the kind sets the direction)"
        : row && cents < row.allocated_cents
          ? `Already ${centsToDecimalInput(row.allocated_cents)} allocated to invoices`
          : undefined,
    date: f.date ? undefined : "Required",
    account: f.account_id ? undefined : "Required",
  };
  const valid = Object.values(errors).every((e) => !e);

  const save = async () => {
    setTouched(true);
    if (!valid || cents === null) return;
    const body = {
      kind: f.kind,
      amount_cents: cents,
      currency: account?.currency ?? row?.currency ?? "EUR",
      date: f.date,
      account_id: f.account_id,
      credit_card_id: f.credit_card_id || null,
      description: f.description.trim(),
      merchant: blankToNull(f.merchant),
      category_id: f.category_id || null,
      user_id: f.user_id,
      excluded_from_budget: f.excluded_from_budget,
      notes: blankToNull(f.notes),
      // Keep the bank-import identity so re-imports still recognise the row.
      external_fingerprint: row?.external_fingerprint ?? null,
    };
    const ok = await run(
      "save",
      () =>
        row
          ? call(api.PUT("/api/v1/finance/ledger/{id}", { params: { path: { id: row.id } }, body }))
          : call(api.POST("/api/v1/finance/ledger", { body })),
      row ? "Entry updated" : "Entry added",
    );
    if (ok) onClose();
  };

  return (
    <Drawer
      title={row ? "Edit ledger entry" : "New ledger entry"}
      onClose={onClose}
      onSubmit={() => void save()}
      width="max-w-lg"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" busy={busy === "save"}>{row ? "Save" : "Add"}</Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <div className="grid grid-cols-2 gap-1" role="radiogroup" aria-label="Kind">
          {LEDGER_KINDS.map((k) => (
            <button
              key={k}
              type="button"
              role="radio"
              aria-checked={f.kind === k}
              disabled={!!row && row.allocated_cents > 0 && isIncoming(k)}
              onClick={() => setF({ ...f, kind: k })}
              className={`h-8 rounded border text-[13px] disabled:opacity-40 ${
                f.kind === k
                  ? k === "income"
                    ? "border-accent-green bg-accent-green/15 text-accent-green"
                    : "border-accent-blue bg-accent-blue/15 text-bright"
                  : "border-subtle text-muted hover:text-bright"
              }`}
            >
              {LEDGER_KIND_LABEL[k]}
            </button>
          ))}
        </div>
        <div className="grid grid-cols-2 gap-3">
          <Field label={`Amount${account ? ` (${account.currency})` : ""}`} required error={touched ? errors.amount : undefined}>
            <input className={inputCls("font-mono")} inputMode="decimal" value={f.amount} onChange={set("amount")} placeholder="12,50" />
          </Field>
          <Field label="Date" required error={touched ? errors.date : undefined}>
            <input type="date" className={inputClass} value={f.date} onChange={set("date")} />
          </Field>
          <Field label="Account" required error={touched ? errors.account : undefined}>
            <select className={inputClass} value={f.account_id} onChange={set("account_id")}>
              <option value="">Choose…</option>
              {accounts.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
            </select>
          </Field>
          <Field label="Card">
            <select className={inputClass} value={f.credit_card_id} onChange={set("credit_card_id")}>
              <option value="">None</option>
              {cards.map((c) => <option key={c.id} value={c.id}>{c.name}{c.last4 ? ` ••${c.last4}` : ""}</option>)}
            </select>
          </Field>
        </div>
        <Field label="Description"><input className={inputClass} value={f.description} onChange={set("description")} placeholder="As on the bank statement" /></Field>
        <Field label="Merchant"><input className={inputClass} value={f.merchant} onChange={set("merchant")} /></Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Category" hint="Blank: from provider rules (merchant, then description)">
            <select className={inputClass} value={f.category_id} onChange={set("category_id")}>
              <option value="">Auto</option>
              {categories.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
            </select>
          </Field>
          <Field label="For"><UserSelect users={users} value={f.user_id} onChange={(user_id) => setF({ ...f, user_id })} /></Field>
        </div>
        <label className="flex items-center gap-2 text-[13px]">
          <input type="checkbox" checked={f.excluded_from_budget} onChange={(e) => setF({ ...f, excluded_from_budget: e.target.checked })} className="size-4 accent-[var(--accent-blue)]" />
          Exclude from budgets
          <span className="text-xs text-muted">{isTransfer(f.kind) ? "(transfers never count in budgets)" : "(refunds, one-offs)"}</span>
        </label>
        <Field label="Notes">
          <textarea className={`${textareaClass} h-16 font-sans text-[13px]`} value={f.notes} onChange={set("notes")} />
        </Field>
      </div>
    </Drawer>
  );
}
