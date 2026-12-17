import { useState, type ReactNode } from "react";
import { api, call } from "../../api/client.ts";
import { statusLabel } from "../../components/StatusBadge.tsx";
import { useToast } from "../../components/Toast.tsx";
import { Button, Modal, inputClass } from "../../components/ui.tsx";
import { UserSelect } from "./common.tsx";
import { MANUAL_STATUSES, plural, useFinanceAction, type Category, type FinanceUser, type Invoice, type ManualStatus } from "./financeData.ts";

/** Changes the ticked fields on every selected invoice; the others stay as they are. */
export default function BulkEditInvoicesModal({
  invoices,
  categories,
  users,
  onClose,
  onSuccess,
}: {
  invoices: Invoice[];
  categories: Category[];
  users: FinanceUser[];
  onClose: () => void;
  onSuccess: () => void;
}) {
  const [updateCategory, setUpdateCategory] = useState(false);
  const [categoryId, setCategoryId] = useState("");
  const [updateUser, setUpdateUser] = useState(false);
  const [userId, setUserId] = useState<string | null>(null);
  const [updateStatus, setUpdateStatus] = useState(false);
  const [status, setStatus] = useState<ManualStatus>("undefined");
  const [updateProvider, setUpdateProvider] = useState(false);
  const [provider, setProvider] = useState("");
  const { busy, run } = useFinanceAction();
  const toast = useToast();

  const paidCount = invoices.filter((i) => i.paid_cents > 0).length;
  const anyChecked = updateCategory || updateUser || updateStatus || updateProvider;
  const providerInvalid = updateProvider && provider.trim() === "";
  const label = plural(invoices.length, "invoice");

  const save = async () => {
    const res = await run("bulk-update", () =>
      call(
        api.POST("/api/v1/finance/invoices/bulk-update", {
          body: {
            invoice_ids: invoices.map((i) => i.id),
            ...(updateCategory ? { update_category: true, category_id: categoryId || null } : {}),
            ...(updateUser ? { update_user: true, user_id: userId } : {}),
            ...(updateStatus ? { status } : {}),
            ...(updateProvider ? { provider: provider.trim() } : {}),
          },
        }),
      ),
    );
    if (!res) return;
    toast({ kind: "success", message: `Updated ${plural(res.affected, "invoice")}` });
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
          <Button variant="primary" busy={busy === "bulk-update"} disabled={!anyChecked || providerInvalid} onClick={() => void save()}>
            Update {label}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <p className="text-xs text-muted">Tick the fields to change on every selected invoice.</p>
        <OptIn label="Category" checked={updateCategory} onChange={setUpdateCategory}>
          <select className={inputClass} value={categoryId} onChange={(e) => setCategoryId(e.target.value)} aria-label="New category">
            <option value="">(Clear category)</option>
            {categories.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
          </select>
        </OptIn>
        <OptIn label="For" checked={updateUser} onChange={setUpdateUser}>
          <UserSelect users={users} value={userId} onChange={setUserId} ariaLabel="New owner" />
        </OptIn>
        <OptIn
          label="Status"
          checked={updateStatus}
          onChange={setUpdateStatus}
          disabledReason={
            paidCount > 0
              ? `Disabled because ${paidCount} selected ${paidCount === 1 ? "invoice already has" : "invoices already have"} linked payments.`
              : undefined
          }
        >
          <select className={inputClass} value={status} onChange={(e) => setStatus(e.target.value as ManualStatus)} aria-label="New status">
            {MANUAL_STATUSES.map((s) => <option key={s} value={s}>{statusLabel(s)}</option>)}
          </select>
        </OptIn>
        <OptIn label="Provider" checked={updateProvider} onChange={setUpdateProvider}>
          <input className={inputClass} value={provider} onChange={(e) => setProvider(e.target.value)} placeholder="EDP Comercial" aria-label="New provider" />
          {providerInvalid && <span className="text-xs text-accent-red">Required</span>}
        </OptIn>
      </div>
    </Modal>
  );
}

/** A field that only applies once ticked. */
function OptIn({
  label,
  checked,
  onChange,
  disabledReason,
  children,
}: {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabledReason?: string;
  children: ReactNode;
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <label className={`flex items-center gap-2 text-[13px] ${disabledReason ? "cursor-not-allowed text-muted" : "cursor-pointer text-bright"}`}>
        <input
          type="checkbox"
          checked={checked}
          disabled={!!disabledReason}
          onChange={(e) => onChange(e.target.checked)}
          className="accent-[var(--accent-blue)]"
        />
        {label}
      </label>
      {disabledReason && <p className="pl-5 text-xs text-accent-amber">{disabledReason}</p>}
      {checked && !disabledReason && <div className="flex flex-col gap-1 pl-5">{children}</div>}
    </div>
  );
}
