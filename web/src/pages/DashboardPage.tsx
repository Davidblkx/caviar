import { useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { AlertOctagon, Bell, Package as PackageIcon, MapPin, Receipt, Ticket, type LucideIcon } from "lucide-react";
import PageHeader from "../components/PageHeader.tsx";
import StatusBadge from "../components/StatusBadge.tsx";
import MoneyText from "../components/MoneyText.tsx";
import { Button, Card, EmptyState, ErrorBanner, ProgressBar, Spinner } from "../components/ui.tsx";
import { useFinanceSummary, useHistory, useJobs, usePackages, useTicketEvents } from "../api/queries.ts";
import type { HistoryEntry, JobSummary, Package, TicketEvent } from "../api/types.ts";
import { today as localToday } from "../features/finance/financeData.ts";
import { CountdownPill } from "../features/tickets/EventRow.tsx";
import TicketViewerModal from "../features/tickets/TicketViewerModal.tsx";
import { addDays, categoryLabel, formatEventSchedule, isImminent } from "../features/tickets/ticketMeta.ts";
import { useNow } from "../lib/useNow.ts";
import { durationBetween, formatDate, formatDuration, relativeTime, shortId } from "../lib/format.ts";

export default function DashboardPage() {
  const jobs = useJobs({ limit: 500 });
  const history = useHistory({ limit: 8 });
  const summary = useFinanceSummary();
  const packages = usePackages({ active_only: true, limit: 500 });

  const events = useTicketEvents({ upcoming_only: true, limit: 100 });
  const [viewing, setViewing] = useState<TicketEvent | null>(null);

  const activeJobs = jobs.data?.jobs ?? [];
  const failed = activeJobs.filter((j) => j.status === "failed").length;
  const activePackages = packages.data ?? [];
  const upcomingEvents = events.data ?? [];
  const today = localToday();
  const in30Days = addDays(30, today);
  const next30Events = upcomingEvents.filter((e) => e.event_date <= in30Days);

  return (
    <>
      <PageHeader title="Dashboard" />
      <div className="flex flex-col gap-4 p-6">
        <div className="grid grid-cols-2 gap-4 min-[1280px]:grid-cols-5">
          <AttentionCard
            to="/action-needed"
            icon={Bell}
            label="Waiting for you"
            value={jobs.data ? String(jobs.data.waiting_user_count) : "…"}
            tone={jobs.data && jobs.data.waiting_user_count > 0 ? "amber" : "muted"}
          />
          <AttentionCard
            to="/jobs?status=failed"
            icon={AlertOctagon}
            label="Failed jobs (DLQ)"
            value={jobs.data ? String(failed) : "…"}
            tone={failed > 0 ? "red" : "muted"}
          />
          <AttentionCard
            to="/finance"
            icon={Receipt}
            label={
              summary.data
                ? `${summary.data.unpaid_invoices_count} open · ${summary.data.overdue_invoices_count} overdue`
                : "Unpaid invoices"
            }
            value={
              summary.data ? (
                <MoneyText cents={summary.data.unpaid_invoices_total_cents} currency={summary.data.currency} />
              ) : (
                "…"
              )
            }
            tone={summary.data && summary.data.overdue_invoices_count > 0 ? "red" : "muted"}
          />
          <AttentionCard
            to="/packages"
            icon={PackageIcon}
            label="Active packages"
            value={packages.data ? String(activePackages.length) : "…"}
            tone="muted"
          />
          <AttentionCard
            to="/events"
            icon={Ticket}
            label="Events (next 30 days)"
            value={events.data ? String(next30Events.length) : "…"}
            tone={upcomingEvents.some((e) => isImminent(e, today)) ? "amber" : "muted"}
          />
        </div>

        <div className="grid grid-cols-1 gap-4 min-[1280px]:grid-cols-2 min-[1920px]:grid-cols-4">
          <FinanceSnapshot summary={summary} />
          <Card title="Recent jobs" actions={<Link to="/jobs" className="text-xs text-accent-blue hover:underline">All jobs</Link>} bodyClassName="">
            {jobs.error ? (
              <div className="p-4"><ErrorBanner error={jobs.error} onRetry={() => void jobs.refetch()} /></div>
            ) : jobs.isPending || history.isPending ? (
              <Spinner />
            ) : (
              <RecentJobs jobs={activeJobs} history={history.data ?? []} />
            )}
          </Card>
          <Card title="Active packages" actions={<Link to="/packages" className="text-xs text-accent-blue hover:underline">All packages</Link>} bodyClassName="">
            {packages.error ? (
              <div className="p-4"><ErrorBanner error={packages.error} /></div>
            ) : packages.isPending ? (
              <Spinner />
            ) : (
              <UpcomingPackages packages={activePackages} />
            )}
          </Card>
          <Card title="Upcoming events" actions={<Link to="/events" className="text-xs text-accent-blue hover:underline">All events</Link>} bodyClassName="">
            {events.error ? (
              <div className="p-4"><ErrorBanner error={events.error} onRetry={() => void events.refetch()} /></div>
            ) : events.isPending ? (
              <Spinner />
            ) : (
              <UpcomingEvents events={upcomingEvents} today={today} onOpenTickets={setViewing} />
            )}
          </Card>
        </div>
      </div>
      {viewing && <TicketViewerModal event={viewing} onClose={() => setViewing(null)} />}
    </>
  );
}

const TONE_TEXT = { amber: "text-accent-amber", red: "text-accent-red", muted: "text-bright" };

function AttentionCard({
  to,
  icon: Icon,
  label,
  value,
  tone,
}: {
  to: string;
  icon: LucideIcon;
  label: string;
  value: ReactNode;
  tone: keyof typeof TONE_TEXT;
}) {
  return (
    <Link
      to={to}
      className="flex items-center gap-3 rounded-md border border-subtle bg-surface p-4 transition-colors hover:border-strong hover:bg-elevated"
    >
      <Icon className={`size-5 shrink-0 ${tone === "muted" ? "text-muted" : TONE_TEXT[tone]}`} aria-hidden />
      <div className="min-w-0">
        <div className={`font-mono text-xl font-semibold tabular-nums ${TONE_TEXT[tone]}`}>{value}</div>
        <div className="truncate text-xs text-muted">{label}</div>
      </div>
    </Link>
  );
}

function FinanceSnapshot({ summary }: { summary: ReturnType<typeof useFinanceSummary> }) {
  const data = summary.data;
  return (
    <Card title={data ? `Finance · ${data.month}` : "Finance"}>
      {summary.error ? (
        <ErrorBanner error={summary.error} onRetry={() => void summary.refetch()} />
      ) : !data ? (
        <Spinner />
      ) : (
        <div className="flex flex-col gap-4">
          <div className="grid grid-cols-3 gap-2">
            <Figure label="Income" cents={data.income_cents} currency={data.currency} />
            <Figure label="Expenses" cents={data.expense_cents} currency={data.currency} />
            <Figure label="Net" cents={data.net_cents} currency={data.currency} signed />
          </div>
          {data.budgets.length === 0 ? (
            <p className="text-xs text-muted">No budgets yet.</p>
          ) : (
            <ul className="flex flex-col gap-3">
              {[...data.budgets]
                .sort((a, b) => b.percent_used - a.percent_used)
                .slice(0, 5)
                .map((b) => (
                  <li key={b.budget.id} className="flex flex-col gap-1">
                    <div className="flex items-baseline justify-between gap-2 text-xs">
                      <span className="truncate text-bright">{b.budget.name}</span>
                      <span className="shrink-0 text-muted">
                        <MoneyText cents={b.spent_cents} currency={b.budget.currency} /> /{" "}
                        <MoneyText cents={b.budget.amount_cents} currency={b.budget.currency} />
                      </span>
                    </div>
                    <ProgressBar percent={b.percent_used} />
                  </li>
                ))}
            </ul>
          )}
        </div>
      )}
    </Card>
  );
}

function Figure({ label, cents, currency, signed }: { label: string; cents: number; currency: string; signed?: boolean }) {
  return (
    <div className="rounded border border-subtle bg-canvas p-2.5">
      <div className="text-[11px] text-muted">{label}</div>
      <MoneyText cents={cents} currency={currency} signed={signed} className="text-[13px] font-semibold text-bright" />
    </div>
  );
}

type RecentRow =
  | { kind: "job"; at: string; job: JobSummary }
  | { kind: "history"; at: string; entry: HistoryEntry };

function RecentJobs({ jobs, history }: { jobs: JobSummary[]; history: HistoryEntry[] }) {
  const now = useNow();
  const rows: RecentRow[] = [
    ...jobs.map((job) => ({ kind: "job" as const, at: job.updated_at, job })),
    ...history.map((entry) => ({ kind: "history" as const, at: entry.finished_at, entry })),
  ]
    .sort((a, b) => b.at.localeCompare(a.at))
    .slice(0, 8);
  if (rows.length === 0) return <EmptyState>No jobs yet. Run a workflow to see it here.</EmptyState>;
  return (
    <table className="w-full text-[13px]">
      <tbody>
        {rows.map((row) => {
          const id = row.kind === "job" ? row.job.id : row.entry.id;
          const name = row.kind === "job" ? row.job.workflow_name : row.entry.workflow_name;
          const status = row.kind === "job" ? row.job.status : row.entry.status;
          const duration =
            row.kind === "job"
              ? durationBetween(row.job.created_at, now)
              : durationBetween(row.entry.started_at, row.entry.finished_at);
          return (
            <tr key={id} className="border-b border-subtle last:border-0 hover:bg-hover">
              <td className="w-full max-w-0 px-4 py-2">
                <Link to={row.kind === "job" ? `/jobs/${id}` : `/history/${id}`} className="block min-w-0">
                  <span className="block truncate text-bright">{name}</span>
                  <span className="font-mono text-[11px] text-muted">{shortId(id)}</span>
                </Link>
              </td>
              <td className="px-2 py-2"><StatusBadge status={status} /></td>
              <td className="px-2 py-2 text-right font-mono text-xs whitespace-nowrap text-muted tabular-nums">{formatDuration(duration)}</td>
              <td className="px-4 py-2 text-right text-xs whitespace-nowrap text-muted">{relativeTime(row.at, now)}</td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

function UpcomingPackages({ packages }: { packages: Package[] }) {
  const next = [...packages]
    .sort((a, b) => (a.expected_delivery ?? "9999").localeCompare(b.expected_delivery ?? "9999"))
    .slice(0, 5);
  if (next.length === 0) return <EmptyState>No packages on the way.</EmptyState>;
  return (
    <ul>
      {next.map((p) => (
        <li key={p.id} className="flex items-center gap-3 border-b border-subtle px-4 py-2 last:border-0">
          <div className="min-w-0 flex-1">
            <div className="truncate text-[13px] text-bright">{p.description}</div>
            <div className="truncate text-[11px] text-muted">
              {p.provider}
              {p.expected_delivery && ` · expected ${formatDate(p.expected_delivery)}`}
            </div>
          </div>
          <StatusBadge status={p.status} />
        </li>
      ))}
    </ul>
  );
}

/** The next few events, soonest first, with their tickets one click away. */
function UpcomingEvents({ events, today, onOpenTickets }: { events: TicketEvent[]; today: string; onOpenTickets: (event: TicketEvent) => void }) {
  if (events.length === 0) return <EmptyState>No upcoming events.</EmptyState>;
  return (
    <ul>
      {events.slice(0, 5).map((e) => (
        <li key={e.id} className="flex items-center gap-2 border-b border-subtle px-4 py-2 last:border-0">
          <div className="min-w-0 flex-1">
            <Link to={`/events?event=${e.id}`} className="block truncate text-[13px] text-bright hover:text-accent-blue">{e.title}</Link>
            <div className="truncate text-[11px] text-muted">{categoryLabel(e.category)} · {formatEventSchedule(e)}</div>
            {e.location && (
              <div className="flex items-center gap-1 text-[11px] text-muted">
                <MapPin className="size-3 shrink-0" aria-hidden /> <span className="truncate">{e.location}</span>
              </div>
            )}
          </div>
          <CountdownPill event={e} today={today} />
          {e.tickets.length > 0 && (
            <Button size="sm" variant="ghost" icon={Ticket} title="View tickets" aria-label={`View tickets for ${e.title}`} onClick={() => onOpenTickets(e)}>
              {e.tickets.length}
            </Button>
          )}
        </li>
      ))}
    </ul>
  );
}
