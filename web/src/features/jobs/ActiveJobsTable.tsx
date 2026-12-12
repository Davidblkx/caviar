import { Link, useNavigate } from "react-router-dom";
import { Ban, RotateCcw, RefreshCw, Archive, Bell } from "lucide-react";
import type { JobSummary } from "../../api/types.ts";
import SubJobBadge from "./SubJobBadge.tsx";
import StatusBadge from "../../components/StatusBadge.tsx";
import { Button, EmptyState } from "../../components/ui.tsx";
import { relativeTime, shortId } from "../../lib/format.ts";
import { useJobActions } from "./jobActions.ts";

const CANCELLABLE = new Set(["ready", "waiting_retry", "waiting_time", "waiting_user", "waiting_children"]);

export default function ActiveJobsTable({ jobs, now }: { jobs: JobSummary[]; now: number }) {
  const navigate = useNavigate();
  const { busy, retry, cancel, dismiss } = useJobActions();
  if (jobs.length === 0) return <EmptyState>No active or failed jobs.</EmptyState>;
  return (
    <div className="overflow-x-auto rounded-md border border-subtle bg-surface">
      <table className="w-full text-[13px]">
        <thead className="border-b border-subtle text-left text-[11px] tracking-wide text-muted uppercase">
          <tr>
            <th className="px-4 py-2 font-medium">Job</th>
            <th className="px-2 py-2 font-medium">Workflow</th>
            <th className="px-2 py-2 font-medium">Trigger</th>
            <th className="px-2 py-2 font-medium">Node</th>
            <th className="px-2 py-2 font-medium">Status</th>
            <th className="px-2 py-2 font-medium">Attempts / next</th>
            <th className="px-2 py-2 font-medium">Updated</th>
            <th className="px-4 py-2 text-right font-medium">Actions</th>
          </tr>
        </thead>
        <tbody>
          {jobs.map((j) => (
            <tr
              key={j.id}
              onClick={() => navigate(`/jobs/${j.id}`)}
              className="cursor-pointer border-b border-subtle last:border-0 hover:bg-hover/50"
            >
              <td className="px-4 py-2 font-mono text-xs">
                <Link to={`/jobs/${j.id}`} onClick={(e) => e.stopPropagation()} className="text-accent-blue hover:underline">
                  {shortId(j.id)}
                </Link>
              </td>
              <td className="max-w-[220px] truncate px-2 py-2 text-bright">
                {j.parent_job_id && <SubJobBadge index={j.item_index} />}
                {j.workflow_name}
              </td>
              <td className="px-2 py-2 text-xs">
                <span className="text-primary">{j.trigger_kind}</span>
                {j.trigger_source && j.trigger_source !== j.trigger_kind && (
                  <span className="ml-1 font-mono text-muted">{j.trigger_source}</span>
                )}
              </td>
              <td className="px-2 py-2 font-mono text-xs">{j.current_node_id}</td>
              <td className="px-2 py-2">
                <StatusBadge status={j.status} />
                {j.last_error && (
                  <div className="mt-0.5 max-w-[260px] truncate text-[11px] text-accent-red" title={j.last_error}>
                    {j.last_error}
                  </div>
                )}
              </td>
              <td className="px-2 py-2 font-mono text-xs text-muted">
                {j.attempt}
                {j.next_run_at && <span> · {relativeTime(j.next_run_at, now)}</span>}
              </td>
              <td className="px-2 py-2 text-xs whitespace-nowrap text-muted">{relativeTime(j.updated_at, now)}</td>
              <td className="px-4 py-2" onClick={(e) => e.stopPropagation()}>
                <div className="flex justify-end gap-1">
                  {j.status === "waiting_user" && (
                    <Button size="sm" icon={Bell} onClick={() => navigate("/action-needed")}>
                      Resolve
                    </Button>
                  )}
                  {j.status === "failed" && (
                    <>
                      <Button size="sm" icon={RotateCcw} busy={busy === `step:${j.id}`} onClick={() => void retry(j.id, "step")} title="Re-run the failed node on the job's original workflow">
                        Retry step
                      </Button>
                      <Button size="sm" icon={RefreshCw} busy={busy === `latest:${j.id}`} onClick={() => void retry(j.id, "latest")} title="Restart from the entry node on the workflow's current version">
                        Restart latest
                      </Button>
                      <Button size="sm" variant="ghost" icon={Archive} busy={busy === `dismiss:${j.id}`} onClick={() => void dismiss(j.id)} title="Move to history as failed">
                        Dismiss
                      </Button>
                    </>
                  )}
                  {CANCELLABLE.has(j.status) && (
                    <Button size="sm" variant="ghost" icon={Ban} busy={busy === `cancel:${j.id}`} onClick={() => void cancel(j.id)} className="hover:text-accent-red">
                      Cancel
                    </Button>
                  )}
                </div>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
