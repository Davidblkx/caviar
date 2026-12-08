import { useState } from "react";
import { api, call } from "../../api/client.ts";
import { Button, Field, Modal, inputClass, inputCls } from "../../components/ui.tsx";
import { UserSelect } from "./common.tsx";
import { useFinanceAction, type Budget, type BudgetFrequency, type Category, type FinanceUser } from "./financeData.ts";
import { centsToDecimalInput, parseDecimalToCents } from "./moneyUtils.ts";

const FREQUENCIES: BudgetFrequency[] = ["daily", "weekly", "monthly", "yearly"];

export default function BudgetModal({
  budget,
  currency,
  users,
  categories,
  onClose,
}: {
  budget: Budget | null;
  currency: string;
  users: FinanceUser[];
  categories: Category[];
  onClose: () => void;
}) {
  const [name, setName] = useState(budget?.name ?? "");
  const [amount, setAmount] = useState(budget ? centsToDecimalInput(budget.amount_cents) : "");
  const [frequency, setFrequency] = useState<BudgetFrequency>(budget?.frequency ?? "monthly");
  const [userId, setUserId] = useState<string | null>(budget?.user_id ?? null);
  const [categoryIds, setCategoryIds] = useState<string[]>(budget?.category_ids ?? []);
  const [touched, setTouched] = useState(false);
  const { busy, run } = useFinanceAction();

  const cents = parseDecimalToCents(amount);
  const errors = {
    name: name.trim() ? undefined : "Required",
    amount: cents === null ? "Enter an amount like 250 or 250,00" : cents === 0 ? "Must be above zero" : undefined,
  };
  const valid = !errors.name && !errors.amount;

  const save = async () => {
    setTouched(true);
    if (!valid || cents === null) return;
    const body = {
      name: name.trim(),
      amount_cents: cents,
      currency: budget?.currency ?? currency,
      frequency,
      user_id: userId,
      category_ids: categoryIds,
    };
    const ok = await run(
      "save",
      () =>
        budget
          ? call(api.PUT("/api/v1/finance/budgets/{id}", { params: { path: { id: budget.id } }, body }))
          : call(api.POST("/api/v1/finance/budgets", { body })),
      budget ? "Budget updated" : "Budget created",
    );
    if (ok) onClose();
  };

  return (
    <Modal
      title={budget ? `Edit ${budget.name}` : "New budget"}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={busy === "save"} onClick={() => void save()}>
            {budget ? "Save" : "Create"}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <Field label="Name" required error={touched ? errors.name : undefined}>
          <input className={inputClass} value={name} onChange={(e) => setName(e.target.value)} placeholder="Groceries" />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label={`Limit (${budget?.currency ?? currency})`} required error={touched ? errors.amount : undefined}>
            <input className={inputCls("font-mono")} inputMode="decimal" value={amount} onChange={(e) => setAmount(e.target.value)} placeholder="300,00" />
          </Field>
          <Field label="Every">
            <select className={inputClass} value={frequency} onChange={(e) => setFrequency(e.target.value as BudgetFrequency)}>
              {FREQUENCIES.map((f) => (
                <option key={f} value={f}>
                  {f[0]!.toUpperCase() + f.slice(1)}
                </option>
              ))}
            </select>
          </Field>
        </div>
        <Field label="For" hint="Shared budgets count everyone's spending">
          <UserSelect users={users} value={userId} onChange={setUserId} />
        </Field>
        <fieldset>
          <legend className="mb-1 text-[13px] text-muted">Categories (none = all spending)</legend>
          {categories.length === 0 ? (
            <p className="text-xs text-muted">No categories yet.</p>
          ) : (
            <div className="grid max-h-48 grid-cols-2 gap-1 overflow-auto rounded border border-subtle p-2">
              {categories.map((c) => (
                <label key={c.id} className="flex items-center gap-2 text-[13px]">
                  <input
                    type="checkbox"
                    checked={categoryIds.includes(c.id)}
                    onChange={(e) =>
                      setCategoryIds((ids) => (e.target.checked ? [...ids, c.id] : ids.filter((i) => i !== c.id)))
                    }
                    className="accent-[var(--accent-blue)]"
                  />
                  <span className="size-2 rounded-full border border-strong" style={{ backgroundColor: c.color ?? "transparent" }} aria-hidden />
                  <span className="truncate">{c.name}</span>
                </label>
              ))}
            </div>
          )}
        </fieldset>
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}
