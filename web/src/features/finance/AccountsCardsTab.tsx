import { useState } from "react";
import { CreditCard as CardIcon, Landmark, Pencil, Plus, Trash2 } from "lucide-react";
import { api, call } from "../../api/client.ts";
import Drawer from "../../components/Drawer.tsx";
import { Button, Card, EmptyState, ErrorBanner, Field, Spinner, inputClass, inputCls } from "../../components/ui.tsx";
import { formatDateTime } from "../../lib/format.ts";
import { Pill, UserLabel, UserSelect, confirmDelete } from "./common.tsx";
import {
  blankToNull,
  byId,
  useAccounts,
  useCreditCards,
  useFinanceAction,
  useFinanceUsers,
  type Account,
  type CreditCard,
  type FinanceUser,
} from "./financeData.ts";

export default function AccountsCardsTab() {
  const accounts = useAccounts();
  const cards = useCreditCards();
  const users = useFinanceUsers();
  const { busy, run } = useFinanceAction();
  const [account, setAccount] = useState<Account | "new" | null>(null);
  const [card, setCard] = useState<CreditCard | "new" | null>(null);

  const error = accounts.error ?? cards.error ?? users.error;
  if (error) return <ErrorBanner error={error} />;
  if (!accounts.data || !cards.data || !users.data) return <Spinner />;
  const userMap = byId(users.data);
  const accountMap = byId(accounts.data);

  return (
    <div className="grid grid-cols-1 gap-4 min-[1280px]:grid-cols-2">
      <Card
        title={<span className="flex items-center gap-2"><Landmark className="size-4 text-muted" aria-hidden /> Bank accounts</span>}
        actions={<Button size="sm" variant="primary" icon={Plus} onClick={() => setAccount("new")}>Add account</Button>}
        bodyClassName=""
      >
        {accounts.data.length === 0 ? (
          <EmptyState>No accounts yet. Ledger entries need one.</EmptyState>
        ) : (
          <ul className="divide-y divide-[var(--border-subtle)]">
            {accounts.data.map((a) => (
              <li key={a.id} className="flex items-center gap-3 px-4 py-2.5">
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2 text-[13px] text-bright">
                    <span className="truncate">{a.name}</span>
                    <Pill>{a.currency}</Pill>
                  </div>
                  <div className="flex flex-wrap gap-x-3 text-xs text-muted">
                    {a.bank && <span>{a.bank}</span>}
                    {a.iban && <span className="font-mono">{a.iban}</span>}
                    <UserLabel users={userMap} id={a.user_id} />
                    {a.last_sync && <span>synced {formatDateTime(a.last_sync)}</span>}
                  </div>
                </div>
                <Button size="sm" variant="ghost" icon={Pencil} onClick={() => setAccount(a)} aria-label={`Edit ${a.name}`} />
                <Button
                  size="sm"
                  variant="ghost"
                  icon={Trash2}
                  busy={busy === `account:${a.id}`}
                  className="hover:text-accent-red"
                  aria-label={`Delete ${a.name}`}
                  onClick={() =>
                    confirmDelete(`account "${a.name}"`) &&
                    void run(`account:${a.id}`, () => call(api.DELETE("/api/v1/finance/accounts/{id}", { params: { path: { id: a.id } } })), "Account deleted")
                  }
                />
              </li>
            ))}
          </ul>
        )}
      </Card>

      <Card
        title={<span className="flex items-center gap-2"><CardIcon className="size-4 text-muted" aria-hidden /> Credit cards</span>}
        actions={<Button size="sm" variant="primary" icon={Plus} onClick={() => setCard("new")}>Add card</Button>}
        bodyClassName=""
      >
        {cards.data.length === 0 ? (
          <EmptyState>No credit cards.</EmptyState>
        ) : (
          <ul className="divide-y divide-[var(--border-subtle)]">
            {cards.data.map((c) => (
              <li key={c.id} className="flex items-center gap-3 px-4 py-2.5">
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2 text-[13px] text-bright">
                    <span className="truncate">{c.name}</span>
                    {c.last4 && <span className="font-mono text-xs text-muted">•••• {c.last4}</span>}
                    <Pill tone={c.physical ? "muted" : "purple"}>{c.physical ? "Physical" : "Virtual"}</Pill>
                  </div>
                  <div className="flex flex-wrap gap-x-3 text-xs text-muted">
                    {c.provider && <span>{c.provider}</span>}
                    {c.valid_until && <span>valid until {c.valid_until}</span>}
                    {c.account_id && <span>settles to {accountMap.get(c.account_id)?.name ?? "deleted account"}</span>}
                    <UserLabel users={userMap} id={c.user_id} />
                  </div>
                </div>
                <Button size="sm" variant="ghost" icon={Pencil} onClick={() => setCard(c)} aria-label={`Edit ${c.name}`} />
                <Button
                  size="sm"
                  variant="ghost"
                  icon={Trash2}
                  busy={busy === `card:${c.id}`}
                  className="hover:text-accent-red"
                  aria-label={`Delete ${c.name}`}
                  onClick={() =>
                    confirmDelete(`card "${c.name}"`) &&
                    void run(`card:${c.id}`, () => call(api.DELETE("/api/v1/finance/credit-cards/{id}", { params: { path: { id: c.id } } })), "Card deleted")
                  }
                />
              </li>
            ))}
          </ul>
        )}
      </Card>
      {account && <AccountDrawer account={account === "new" ? null : account} users={users.data} onClose={() => setAccount(null)} />}
      {card && <CardDrawer card={card === "new" ? null : card} users={users.data} accounts={accounts.data} onClose={() => setCard(null)} />}
    </div>
  );
}

function AccountDrawer({ account, users, onClose }: { account: Account | null; users: FinanceUser[]; onClose: () => void }) {
  const [f, setF] = useState({
    name: account?.name ?? "",
    bank: account?.bank ?? "",
    currency: account?.currency ?? "EUR",
    user_id: account?.user_id ?? null,
    iban: account?.iban ?? "",
    bic: account?.bic ?? "",
    swift: account?.swift ?? "",
    account_number: account?.account_number ?? "",
  });
  const [touched, setTouched] = useState(false);
  const { busy, run } = useFinanceAction();
  const set = (k: keyof typeof f) => (e: React.ChangeEvent<HTMLInputElement>) => setF({ ...f, [k]: e.target.value });
  const currencyOk = /^[A-Za-z]{3}$/.test(f.currency.trim());
  const valid = f.name.trim() !== "" && currencyOk;

  const save = async () => {
    setTouched(true);
    if (!valid) return;
    const body = {
      name: f.name.trim(),
      bank: f.bank.trim(),
      currency: f.currency.trim().toUpperCase(),
      user_id: f.user_id,
      iban: blankToNull(f.iban.replace(/\s+/g, " ")),
      bic: blankToNull(f.bic),
      swift: blankToNull(f.swift),
      account_number: blankToNull(f.account_number),
      last_sync: account?.last_sync ?? null,
    };
    const ok = await run(
      "save",
      () =>
        account
          ? call(api.PUT("/api/v1/finance/accounts/{id}", { params: { path: { id: account.id } }, body }))
          : call(api.POST("/api/v1/finance/accounts", { body })),
      account ? "Account updated" : "Account created",
    );
    if (ok) onClose();
  };

  return (
    <Drawer
      title={account ? `Edit ${account.name}` : "New bank account"}
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" busy={busy === "save"}>{account ? "Save" : "Create"}</Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label="Name" required error={touched && !f.name.trim() ? "Required" : undefined}>
          <input className={inputClass} value={f.name} onChange={set("name")} placeholder="Main checking" />
        </Field>
        <div className="grid grid-cols-[1fr_110px] gap-3">
          <Field label="Bank"><input className={inputClass} value={f.bank} onChange={set("bank")} /></Field>
          <Field label="Currency" required error={touched && !currencyOk ? "3 letters" : undefined}>
            <input className={inputCls("font-mono uppercase")} maxLength={3} value={f.currency} onChange={set("currency")} />
          </Field>
        </div>
        <Field label="Owner"><UserSelect users={users} value={f.user_id} onChange={(user_id) => setF({ ...f, user_id })} /></Field>
        <Field label="IBAN"><input className={inputCls("font-mono")} value={f.iban} onChange={set("iban")} /></Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="BIC"><input className={inputCls("font-mono")} value={f.bic} onChange={set("bic")} /></Field>
          <Field label="SWIFT"><input className={inputCls("font-mono")} value={f.swift} onChange={set("swift")} /></Field>
        </div>
        <Field label="Account number"><input className={inputCls("font-mono")} value={f.account_number} onChange={set("account_number")} /></Field>
        {account && (
          <p className="text-xs text-muted">Last sync: {account.last_sync ? formatDateTime(account.last_sync) : "never"}</p>
        )}
      </div>
    </Drawer>
  );
}

function CardDrawer({
  card,
  users,
  accounts,
  onClose,
}: {
  card: CreditCard | null;
  users: FinanceUser[];
  accounts: Account[];
  onClose: () => void;
}) {
  const [f, setF] = useState({
    name: card?.name ?? "",
    provider: card?.provider ?? "",
    last4: card?.last4 ?? "",
    valid_until: card?.valid_until ?? "",
    physical: card?.physical ?? true,
    user_id: card?.user_id ?? null,
    account_id: card?.account_id ?? null,
  });
  const [touched, setTouched] = useState(false);
  const { busy, run } = useFinanceAction();
  const last4Ok = f.last4 === "" || /^\d{4}$/.test(f.last4);
  const expiryOk = f.valid_until.trim() === "" || /^(0[1-9]|1[0-2])\/\d{2}$/.test(f.valid_until.trim());
  const valid = f.name.trim() !== "" && last4Ok && expiryOk;

  const save = async () => {
    setTouched(true);
    if (!valid) return;
    const body = {
      name: f.name.trim(),
      provider: f.provider.trim(),
      last4: blankToNull(f.last4),
      valid_until: blankToNull(f.valid_until),
      physical: f.physical,
      user_id: f.user_id,
      account_id: f.account_id,
    };
    const ok = await run(
      "save",
      () =>
        card
          ? call(api.PUT("/api/v1/finance/credit-cards/{id}", { params: { path: { id: card.id } }, body }))
          : call(api.POST("/api/v1/finance/credit-cards", { body })),
      card ? "Card updated" : "Card created",
    );
    if (ok) onClose();
  };

  return (
    <Drawer
      title={card ? `Edit ${card.name}` : "New credit card"}
      onClose={onClose}
      onSubmit={() => void save()}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" busy={busy === "save"}>{card ? "Save" : "Create"}</Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label="Name" required error={touched && !f.name.trim() ? "Required" : undefined}>
          <input className={inputClass} value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} placeholder="Travel card" />
        </Field>
        <Field label="Provider"><input className={inputClass} value={f.provider} onChange={(e) => setF({ ...f, provider: e.target.value })} /></Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Last 4 digits" error={touched && !last4Ok ? "4 digits" : undefined}>
            <input className={inputCls("font-mono")} inputMode="numeric" maxLength={4} value={f.last4} onChange={(e) => setF({ ...f, last4: e.target.value })} />
          </Field>
          <Field label="Valid until" error={touched && !expiryOk ? "MM/YY" : undefined}>
            <input className={inputCls("font-mono")} placeholder="MM/YY" maxLength={5} value={f.valid_until} onChange={(e) => setF({ ...f, valid_until: e.target.value })} />
          </Field>
        </div>
        <label className="flex items-center gap-2 text-[13px]">
          <input type="checkbox" checked={f.physical} onChange={(e) => setF({ ...f, physical: e.target.checked })} className="size-4 accent-[var(--accent-blue)]" />
          Physical card
        </label>
        <Field label="Holder"><UserSelect users={users} value={f.user_id} onChange={(user_id) => setF({ ...f, user_id })} /></Field>
        <Field label="Settlement account" hint="The bank account the card's statement is paid from">
          <select className={inputClass} value={f.account_id ?? ""} onChange={(e) => setF({ ...f, account_id: e.target.value || null })}>
            <option value="">None</option>
            {accounts.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
          </select>
        </Field>
      </div>
    </Drawer>
  );
}
