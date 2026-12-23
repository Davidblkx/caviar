import { useState } from "react";
import { api, call } from "../../api/client.ts";
import { useToast } from "../../components/Toast.tsx";
import { Button, Modal, inputClass } from "../../components/ui.tsx";
import { OptIn, UserSelect } from "./common.tsx";
import {
  LEDGER_KINDS,
  LEDGER_KIND_LABEL,
  isIncoming,
  plural,
  useFinanceAction,
  type Account,
  type Category,
  type CreditCard,
  type FinanceUser,
  type LedgerKind,
  type LedgerRow,
} from "./financeData.ts";

/** Changes the ticked fields on every selected ledger row; the others stay as they are. */
export default function BulkEditLedgerModal({
  rows,
  accounts,
  cards,
  categories,
  users,
  onClose,
  onSuccess,
}: {
  rows: LedgerRow[];
  accounts: Account[];
  cards: CreditCard[];
  categories: Category[];
  users: FinanceUser[];
  onClose: () => void;
  onSuccess: () => void;
}) {
  const [updateKind, setUpdateKind] = useState(false);
  const [kind, setKind] = useState<LedgerKind>("expense");
  const [updateCategory, setUpdateCategory] = useState(false);
  const [categoryId, setCategoryId] = useState("");
  const [updateUser, setUpdateUser] = useState(false);
  const [userId, setUserId] = useState<string | null>(null);
  const [updateAccount, setUpdateAccount] = useState(false);
  const [accountId, setAccountId] = useState("");
  const [updateCard, setUpdateCard] = useState(false);
  const [cardId, setCardId] = useState("");
  const [updateExcluded, setUpdateExcluded] = useState(false);
  const [excluded, setExcluded] = useState(true);
  const { busy, run } = useFinanceAction();
  const toast = useToast();

  const payingCount = rows.filter((r) => r.allocated_cents > 0).length;
  const anyChecked = updateKind || updateCategory || updateUser || updateAccount || updateCard || updateExcluded;
  const accountMissing = updateAccount && !accountId;
  const label = plural(rows.length, "ledger row");

  const save = async () => {
    const res = await run("bulk-update", () =>
      call(
        api.POST("/api/v1/finance/ledger/bulk-update", {
          body: {
            ledger_row_ids: rows.map((r) => r.id),
            ...(updateKind ? { kind } : {}),
            ...(updateCategory ? { update_category: true, category_id: categoryId || null } : {}),
            ...(updateUser ? { update_user: true, user_id: userId } : {}),
            ...(updateAccount ? { account_id: accountId } : {}),
            ...(updateCard ? { update_credit_card: true, credit_card_id: cardId || null } : {}),
            ...(updateExcluded ? { excluded_from_budget: excluded } : {}),
          },
        }),
      ),
    );
    if (!res) return;
    toast({ kind: "success", message: `Updated ${plural(res.affected, "ledger row")}` });
    onSuccess();
    onClose();
  };

  return (
    <Modal
      title={`Bulk edit ${label}`}
      onClose={onClose}
      width="max-w-md"
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={busy === "bulk-update"} disabled={!anyChecked || accountMissing} onClick={() => void save()}>
            Update {label}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <p className="text-xs text-muted">Tick the fields to change on every selected row.</p>
        <OptIn label="Kind" checked={updateKind} onChange={setUpdateKind}>
          <select className={inputClass} value={kind} onChange={(e) => setKind(e.target.value as LedgerKind)} aria-label="New kind">
            {LEDGER_KINDS.map((k) => (
              <option key={k} value={k} disabled={payingCount > 0 && isIncoming(k)}>{LEDGER_KIND_LABEL[k]}</option>
            ))}
          </select>
          {payingCount > 0 && (
            <span className="text-xs text-accent-amber">
              Income and Transfer in are disabled because {payingCount} selected {payingCount === 1 ? "row pays" : "rows pay"} invoices.
            </span>
          )}
        </OptIn>
        <OptIn label="Category" checked={updateCategory} onChange={setUpdateCategory}>
          <select className={inputClass} value={categoryId} onChange={(e) => setCategoryId(e.target.value)} aria-label="New category">
            <option value="">(Clear category)</option>
            {categories.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
          </select>
        </OptIn>
        <OptIn label="For" checked={updateUser} onChange={setUpdateUser}>
          <UserSelect users={users} value={userId} onChange={setUserId} ariaLabel="New owner" />
        </OptIn>
        <OptIn label="Account" checked={updateAccount} onChange={setUpdateAccount}>
          <select className={inputClass} value={accountId} onChange={(e) => setAccountId(e.target.value)} aria-label="New account">
            <option value="">Choose…</option>
            {accounts.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
          </select>
        </OptIn>
        <OptIn label="Card" checked={updateCard} onChange={setUpdateCard}>
          <select className={inputClass} value={cardId} onChange={(e) => setCardId(e.target.value)} aria-label="New card">
            <option value="">(Clear card)</option>
            {cards.map((c) => <option key={c.id} value={c.id}>{c.name}{c.last4 ? ` ••${c.last4}` : ""}</option>)}
          </select>
        </OptIn>
        <OptIn label="Exclude from budgets" checked={updateExcluded} onChange={setUpdateExcluded}>
          <select className={inputClass} value={excluded ? "yes" : "no"} onChange={(e) => setExcluded(e.target.value === "yes")} aria-label="Exclude from budgets">
            <option value="yes">Yes</option>
            <option value="no">No</option>
          </select>
        </OptIn>
      </div>
    </Modal>
  );
}
