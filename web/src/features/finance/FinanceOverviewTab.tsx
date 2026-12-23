import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router-dom";
import { Pencil, Plus, Trash2, Wallet } from "lucide-react";
import { api, call } from "../../api/client.ts";
import type { BudgetStatus } from "../../api/types.ts";
import MoneyText from "../../components/MoneyText.tsx";
import StatusBadge from "../../components/StatusBadge.tsx";
import { Button, Card, EmptyState, ErrorBanner, ProgressBar, Spinner, inputCls } from "../../components/ui.tsx";
import { formatDate } from "../../lib/format.ts";
import BudgetModal from "./BudgetModal.tsx";
import ConsolidationDrawer from "./ConsolidationDrawer.tsx";
import { CategoryPill, Pill, UserLabel, confirmDelete } from "./common.tsx";
import {
  byId,
  ownerQuery,
  remainingCents,
  today,
  useCategories,
  useFinanceAction,
  useFinanceUsers,
  type Budget,
  type Category,
  type FinanceUser,
  type Invoice,
  type Owner,
} from "./financeData.ts";

function thisMonth(): string {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
}

/** Same thresholds as `ProgressBar`. */
function budgetTone(percent: number): "green" | "amber" | "red" {
  return percent >= 100 ? "red" : percent >= 75 ? "amber" : "green";
}

export default function FinanceOverviewTab({ owner }: { owner: Owner }) {
  const [month, setMonth] = useState(thisMonth);
  const summary = useQuery({
    queryKey: ["finance", "summary", month, owner],
    queryFn: () => call(api.GET("/api/v1/finance/summary", { params: { query: { month, ...ownerQuery(owner) } } })),
  });
  const users = useFinanceUsers();
  const categories = useCategories();
  const { busy, run } = useFinanceAction();
  const [editing, setEditing] = useState<Budget | "new" | null>(null);
  const [reconcilingId, setReconcilingId] = useState<string | null>(null);

  if (summary.error) return <ErrorBanner error={summary.error} onRetry={() => void summary.refetch()} />;
  if (!summary.data || !users.data || !categories.data) return <Spinner />;
  const s = summary.data;
  const isCurrentMonth = month === thisMonth();
  const userMap = byId(users.data);
  const categoryMap = byId(categories.data);

  const remove = (b: Budget) => {
    if (!confirmDelete(`budget "${b.name}"`)) return;
    void run(`delete:${b.id}`, () => call(api.DELETE("/api/v1/finance/budgets/{id}", { params: { path: { id: b.id } } })), "Budget deleted");
  };

  return (
    <div className="flex flex-col gap-6">
      <section className="flex flex-col gap-3">
        <div className="flex items-center gap-3">
          <h2 className="text-[13px] font-semibold text-bright">Month</h2>
          <input
            type="month"
            className={inputCls("w-44")}
            value={month}
            onChange={(e) => e.target.value && setMonth(e.target.value)}
            aria-label="Month"
          />
        </div>
        <div className="grid grid-cols-2 gap-3 min-[1280px]:grid-cols-4">
          <Kpi label="Income">
            <MoneyText cents={s.income_cents} currency={s.currency} className="text-accent-green" />
          </Kpi>
          <Kpi label="Expenses">
            <MoneyText cents={s.expense_cents} currency={s.currency} />
          </Kpi>
          <Kpi label="Net">
            <MoneyText cents={s.net_cents} currency={s.currency} signed />
          </Kpi>
          <Kpi
            label="Unpaid invoices"
            extra={
              <Link to="/finance?tab=invoices" className="flex items-center gap-1.5 text-[11px] text-muted hover:text-accent-blue">
                {s.unpaid_invoices_count} open
                {s.overdue_invoices_count > 0 && <Pill tone="red">{s.overdue_invoices_count} overdue</Pill>}
              </Link>
            }
          >
            <MoneyText cents={s.unpaid_invoices_total_cents} currency={s.currency} className={s.overdue_invoices_count ? "text-accent-red" : ""} />
          </Kpi>
        </div>
        <p className="text-[11px] text-muted">Income and expenses are ledger totals for the month; unpaid invoices are everything still open.</p>
      </section>

      <section className="flex flex-col gap-3">
        <div className="flex items-center justify-between gap-3">
          <h2 className="text-[13px] font-semibold text-bright">
            Upcoming payments{" "}
            <span className="font-normal text-muted">
              (next 30 days{s.upcoming_invoices.length > 0 && ` · ${s.upcoming_invoices.length}`})
            </span>
          </h2>
          <span className="flex items-center gap-3 text-[13px]">
            <MoneyText cents={s.upcoming_invoices_total_cents} currency={s.currency} className="font-semibold text-bright" />
            <Link to="/finance?tab=invoices" className="text-xs text-muted hover:text-accent-blue">View all</Link>
          </span>
        </div>
        {s.upcoming_invoices.length === 0 ? (
          <EmptyState>No invoices due in the next 30 days{owner !== "all" ? " for this filter" : ""}.</EmptyState>
        ) : (
          <UpcomingTable invoices={s.upcoming_invoices} users={userMap} categories={categoryMap} onPay={setReconcilingId} />
        )}
      </section>

      <section className="flex flex-col gap-3">
        <div className="flex items-center justify-between">
          <h2 className="text-[13px] font-semibold text-bright">
            Budgets <span className="font-normal text-muted">({isCurrentMonth ? "current period" : s.month})</span>
          </h2>
          <Button size="sm" variant="primary" icon={Plus} onClick={() => setEditing("new")}>
            New budget
          </Button>
        </div>
        {!isCurrentMonth && (
          <p className="text-[11px] text-muted">
            Monthly and yearly budgets for {s.month}. Daily and weekly budgets are shown on the current month.
          </p>
        )}
        {s.budgets.length === 0 ? (
          <EmptyState>
            {isCurrentMonth
              ? `No budgets${owner !== "all" ? " for this filter" : ""} yet.`
              : `No monthly or yearly budgets for ${s.month}${owner !== "all" ? " and this filter" : ""}.`}
          </EmptyState>
        ) : (
          <div className="grid grid-cols-1 gap-3 min-[1280px]:grid-cols-2 min-[1920px]:grid-cols-3 min-[2560px]:grid-cols-4">
            {s.budgets.map((b) => (
              <BudgetCard
                key={b.budget.id}
                status={b}
                users={userMap}
                categories={b.budget.category_ids.map((id) => categoryMap.get(id))}
                deleting={busy === `delete:${b.budget.id}`}
                onEdit={() => setEditing(b.budget)}
                onDelete={() => remove(b.budget)}
              />
            ))}
          </div>
        )}
      </section>
      {editing && (
        <BudgetModal
          budget={editing === "new" ? null : editing}
          currency={s.currency}
          users={users.data}
          categories={categories.data}
          onClose={() => setEditing(null)}
        />
      )}
      {reconcilingId && <ConsolidationDrawer invoiceIds={[reconcilingId]} onClose={() => setReconcilingId(null)} />}
    </div>
  );
}

/** Whole calendar days from today to `date` (`YYYY-MM-DD`), unaffected by DST. */
function daysUntil(date: string): number {
  return Math.round((Date.parse(date) - Date.parse(today())) / 86_400_000);
}

function DueHint({ date }: { date: string }) {
  const days = daysUntil(date);
  if (days <= 0) return <span className="text-accent-amber">Due today</span>;
  return <span className="text-muted">in {days}d</span>;
}

function UpcomingTable({
  invoices,
  users,
  categories,
  onPay,
}: {
  invoices: Invoice[];
  users: Map<string, FinanceUser>;
  categories: Map<string, Category>;
  onPay: (invoiceId: string) => void;
}) {
  return (
    <div className="overflow-x-auto rounded-md border border-subtle bg-surface">
      <table className="w-full text-[13px]">
        <thead className="border-b border-subtle text-left text-[11px] tracking-wide text-muted uppercase">
          <tr>
            <th className="px-4 py-2 font-medium">Provider</th>
            <th className="px-2 py-2 font-medium">Category</th>
            <th className="px-2 py-2 font-medium">User</th>
            <th className="px-2 py-2 font-medium">Due</th>
            <th className="px-2 py-2 font-medium">Status</th>
            <th className="px-2 py-2 text-right font-medium">Remaining</th>
            <th className="px-4 py-2 text-right font-medium">Actions</th>
          </tr>
        </thead>
        <tbody>
          {invoices.map((i) => (
            <tr key={i.id} className="border-b border-subtle last:border-0">
              <td className="max-w-[260px] px-4 py-2">
                <Link to={`/finance?tab=invoices&invoice=${i.id}`} className="block truncate font-medium text-bright hover:text-accent-blue">
                  {i.provider}
                </Link>
                {(i.reference || i.description) && <div className="truncate text-[11px] text-muted">{i.reference || i.description}</div>}
              </td>
              <td className="px-2 py-2"><CategoryPill category={i.category_id ? categories.get(i.category_id) : undefined} fallback="—" /></td>
              <td className="px-2 py-2 text-xs"><UserLabel users={users} id={i.user_id} /></td>
              <td className="px-2 py-2 text-xs whitespace-nowrap tabular-nums">
                {formatDate(i.due_date)} <DueHint date={i.due_date} />
              </td>
              <td className="px-2 py-2"><StatusBadge status={i.status} /></td>
              <td className="px-2 py-2 text-right">
                <MoneyText cents={remainingCents(i)} currency={i.currency} className="font-medium text-bright" />
                {i.paid_cents > 0 && (
                  <div className="text-[11px] text-muted">of <MoneyText cents={i.amount_cents} currency={i.currency} /></div>
                )}
              </td>
              <td className="px-4 py-2 text-right">
                <Button size="sm" variant="ghost" icon={Wallet} onClick={() => onPay(i.id)} aria-label={`Pay or reconcile ${i.provider}`}>
                  Pay
                </Button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Kpi({ label, children, extra }: { label: string; children: React.ReactNode; extra?: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-1 rounded-md border border-subtle bg-surface px-4 py-3">
      <span className="text-[11px] tracking-wide text-muted uppercase">{label}</span>
      <span className="text-xl font-semibold text-bright">{children}</span>
      {extra}
    </div>
  );
}

const TONE_TEXT = { green: "text-accent-green", amber: "text-accent-amber", red: "text-accent-red" };

function BudgetCard({
  status,
  users,
  categories,
  deleting,
  onEdit,
  onDelete,
}: {
  status: BudgetStatus;
  users: Map<string, FinanceUser>;
  categories: (Category | undefined)[];
  deleting: boolean;
  onEdit: () => void;
  onDelete: () => void;
}) {
  const b = status.budget;
  const tone = budgetTone(status.percent_used);
  return (
    <Card
      title={
        <span className="flex min-w-0 items-center gap-2">
          <span className="truncate">{b.name}</span>
          <Pill>{b.frequency[0]!.toUpperCase() + b.frequency.slice(1)}</Pill>
        </span>
      }
      actions={
        <span className="flex gap-0.5">
          <Button size="sm" variant="ghost" icon={Pencil} onClick={onEdit} aria-label={`Edit ${b.name}`} />
          <Button size="sm" variant="ghost" icon={Trash2} busy={deleting} onClick={onDelete} aria-label={`Delete ${b.name}`} className="hover:text-accent-red" />
        </span>
      }
    >
      <div className="flex flex-col gap-2.5">
        <div className="flex items-baseline justify-between gap-2">
          <span className="text-[13px]">
            <MoneyText cents={status.spent_cents} currency={b.currency} className="text-bright" />
            <span className="text-muted"> / </span>
            <MoneyText cents={b.amount_cents} currency={b.currency} />
          </span>
          <span className={`font-mono text-[13px] ${TONE_TEXT[tone]}`}>{Math.round(status.percent_used)}%</span>
        </div>
        <ProgressBar percent={status.percent_used} label={`${b.name}: ${Math.round(status.percent_used)}% used`} />
        <div className="flex items-center justify-between text-xs text-muted">
          <span>
            <MoneyText cents={status.remaining_cents} currency={b.currency} /> left
          </span>
          <span>
            {formatDate(status.period_start)} – {formatDate(status.period_end)}
          </span>
        </div>
        <div className="flex flex-wrap items-center gap-1.5 text-xs">
          <UserLabel users={users} id={b.user_id} />
          <span className="text-muted">·</span>
          {categories.length === 0 ? (
            <span className="text-muted">All categories</span>
          ) : (
            categories.map((c, i) => <CategoryPill key={c?.id ?? i} category={c} fallback="Deleted category" />)
          )}
        </div>
      </div>
    </Card>
  );
}
