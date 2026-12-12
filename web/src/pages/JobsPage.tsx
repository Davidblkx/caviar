import { useSearchParams } from "react-router-dom";
import PageHeader from "../components/PageHeader.tsx";
import { statusLabel } from "../components/StatusBadge.tsx";
import { Button, ErrorBanner, Spinner, Tabs, inputCls } from "../components/ui.tsx";
import { useHistory, useJobs, useWorkflows } from "../api/queries.ts";
import type { HistoryStatus, JobStatus } from "../api/types.ts";
import ActiveJobsTable from "../features/jobs/ActiveJobsTable.tsx";
import HistoryTable from "../features/jobs/HistoryTable.tsx";
import { useNow } from "../lib/useNow.ts";

const JOB_STATUSES: JobStatus[] = ["ready", "running", "waiting_user", "waiting_retry", "waiting_time", "waiting_children", "failed"];
const HISTORY_STATUSES: HistoryStatus[] = ["completed", "failed", "cancelled"];
const PAGE = 50;

type Tab = "active" | "history";

/** Filters live in the URL so links like /jobs?status=failed work. */
export default function JobsPage() {
  const [params, setParams] = useSearchParams();
  const tab: Tab = params.get("tab") === "history" ? "history" : "active";
  const status = params.get("status") ?? undefined;
  const workflowId = params.get("workflow") ?? undefined;
  const page = Math.max(0, Number(params.get("page") ?? 0) || 0);
  const workflows = useWorkflows();

  const set = (patch: Record<string, string | undefined>) => {
    const next = new URLSearchParams(params);
    for (const [k, v] of Object.entries(patch)) {
      if (v === undefined || v === "") next.delete(k);
      else next.set(k, v);
    }
    setParams(next, { replace: true });
  };

  const statuses: string[] = tab === "active" ? JOB_STATUSES : HISTORY_STATUSES;
  return (
    <>
      <PageHeader title="Jobs & History" />
      <div className="flex flex-col gap-4 p-6">
        <Tabs
          tabs={[
            { id: "active", label: "Active & failed" },
            { id: "history", label: "History" },
          ]}
          value={tab}
          onChange={(t) => set({ tab: t === "history" ? "history" : undefined, status: undefined, page: undefined })}
        />
        <div className="flex flex-wrap items-center gap-2">
          <select
            className={inputCls("max-w-64")}
            value={workflowId ?? ""}
            onChange={(e) => set({ workflow: e.target.value || undefined, page: undefined })}
            aria-label="Filter by workflow"
          >
            <option value="">All workflows</option>
            {(workflows.data ?? []).map((w) => (
              <option key={w.id} value={w.id}>
                {w.name}
              </option>
            ))}
          </select>
          <div className="flex flex-wrap gap-1" role="group" aria-label="Filter by status">
            {[undefined, ...statuses].map((s) => (
              <button
                key={s ?? "all"}
                type="button"
                onClick={() => set({ status: s, page: undefined })}
                aria-pressed={status === s}
                className={`h-7 rounded-full border px-3 text-[12px] ${
                  status === s ? "border-accent-blue bg-accent-blue/15 text-bright" : "border-subtle text-muted hover:text-bright"
                }`}
              >
                {s ? statusLabel(s) : "All"}
              </button>
            ))}
          </div>
        </div>
        {tab === "active" ? (
          <ActiveTab status={status as JobStatus | undefined} workflowId={workflowId} />
        ) : (
          <HistoryTab
            status={status as HistoryStatus | undefined}
            workflowId={workflowId}
            page={page}
            onPage={(p) => set({ page: p ? String(p) : undefined })}
          />
        )}
      </div>
    </>
  );
}

function ActiveTab({ status, workflowId }: { status?: JobStatus; workflowId?: string }) {
  const jobs = useJobs({ status, workflow_id: workflowId, limit: 500 });
  const now = useNow(10_000);
  if (jobs.error) return <ErrorBanner error={jobs.error} onRetry={() => void jobs.refetch()} />;
  if (!jobs.data) return <Spinner />;
  return <ActiveJobsTable jobs={jobs.data.jobs} now={now} />;
}

function HistoryTab({
  status,
  workflowId,
  page,
  onPage,
}: {
  status?: HistoryStatus;
  workflowId?: string;
  page: number;
  onPage: (page: number) => void;
}) {
  const history = useHistory({ status, workflow_id: workflowId, limit: PAGE, offset: page * PAGE });
  if (history.error) return <ErrorBanner error={history.error} onRetry={() => void history.refetch()} />;
  if (!history.data) return <Spinner />;
  return (
    <div className="flex flex-col gap-3">
      <HistoryTable entries={history.data} />
      {(page > 0 || history.data.length === PAGE) && (
        <div className="flex items-center justify-end gap-2 text-xs text-muted">
          <Button size="sm" disabled={page === 0} onClick={() => onPage(page - 1)}>
            Newer
          </Button>
          <span>Page {page + 1}</span>
          <Button size="sm" disabled={history.data.length < PAGE} onClick={() => onPage(page + 1)}>
            Older
          </Button>
        </div>
      )}
    </div>
  );
}
