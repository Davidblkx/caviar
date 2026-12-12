// The child jobs of a job's `for_each` steps: progress plus one row per element.

import { Link } from "react-router-dom";
import type { components } from "../../api/schema";
import StatusBadge from "../../components/StatusBadge.tsx";
import { durationBetween, formatDuration } from "../../lib/format.ts";
import { useNow } from "../../lib/useNow.ts";

type ChildJob = components["schemas"]["ChildJobDto"];

const ENDED = new Set(["completed", "failed", "cancelled"]);

/** Children of the latest batch of each `for_each` node (older batches are retries). */
export function latestBatches(children: ChildJob[]): ChildJob[] {
  const latest = new Map<string, string>();
  for (const c of children) {
    const seen = latest.get(c.parent_node_id);
    if (!seen || c.batch_id > seen) latest.set(c.parent_node_id, c.batch_id);
  }
  return children.filter((c) => latest.get(c.parent_node_id) === c.batch_id);
}

export default function SubJobsPanel({ jobs: children }: { jobs: ChildJob[] }) {
  const now = useNow(5_000);
  const current = latestBatches(children);
  const older = children.length - current.length;
  const byNode = new Map<string, ChildJob[]>();
  for (const c of current) byNode.set(c.parent_node_id, [...(byNode.get(c.parent_node_id) ?? []), c]);

  return (
    <div className="flex flex-col gap-5">
      {[...byNode].map(([nodeId, rows]) => {
        const done = rows.filter((c) => c.status === "completed").length;
        const failed = rows.filter((c) => c.status === "failed" || c.status === "cancelled").length;
        const pct = (n: number) => `${(100 * n) / rows.length}%`;
        return (
          <section key={nodeId} className="flex flex-col gap-2">
            <h3 className="text-[11px] font-semibold tracking-wide text-muted uppercase">
              Sub-jobs of <code className="font-mono normal-case text-bright">{nodeId}</code>
            </h3>
            <div className="text-[12px] text-primary">
              {done} / {rows.length} completed · <span className={failed ? "text-accent-red" : ""}>{failed} failed</span>
            </div>
            <div className="flex h-1.5 overflow-hidden rounded-full bg-elevated" aria-hidden>
              <div className="bg-accent-green" style={{ width: pct(done) }} />
              <div className="bg-accent-red" style={{ width: pct(failed) }} />
            </div>
            <table className="w-full text-[12px]">
              <thead className="text-left text-[11px] text-muted">
                <tr>
                  <th className="py-1 pr-2 font-medium">#</th>
                  <th className="py-1 pr-2 font-medium">Workflow</th>
                  <th className="py-1 pr-2 font-medium">Status</th>
                  <th className="py-1 text-right font-medium">Duration</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((c) => (
                  <tr key={c.id} className="border-t border-subtle align-top">
                    <td className="py-1.5 pr-2 font-mono text-muted">{c.item_index + 1}</td>
                    <td className="max-w-[160px] py-1.5 pr-2">
                      <Link to={c.live ? `/jobs/${c.id}` : `/history/${c.id}`} className="block truncate text-accent-blue hover:underline">
                        {c.workflow_name}
                      </Link>
                      {c.last_error && (
                        <div className="truncate text-[11px] text-accent-red" title={c.last_error}>
                          {c.last_error}
                        </div>
                      )}
                    </td>
                    <td className="py-1.5 pr-2">
                      <StatusBadge status={c.status} />
                    </td>
                    <td className="py-1.5 text-right font-mono text-muted tabular-nums">
                      {formatDuration(durationBetween(c.started_at, c.finished_at ?? (ENDED.has(c.status) ? c.started_at : now)))}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
        );
      })}
      {older > 0 && (
        <p className="text-[11px] text-muted">
          {older} sub-job(s) from earlier attempts of a retried step are not shown.
        </p>
      )}
    </div>
  );
}
