import { useNavigate } from "react-router-dom";
import type { HistoryEntry } from "../../api/types.ts";
import SubJobBadge from "./SubJobBadge.tsx";
import StatusBadge from "../../components/StatusBadge.tsx";
import { EmptyState } from "../../components/ui.tsx";
import { durationBetween, formatDateTime, formatDuration, shortId } from "../../lib/format.ts";

export default function HistoryTable({ entries }: { entries: HistoryEntry[] }) {
  const navigate = useNavigate();
  if (entries.length === 0) return <EmptyState>No finished jobs match.</EmptyState>;
  return (
    <div className="overflow-x-auto rounded-md border border-subtle bg-surface">
      <table className="w-full text-[13px]">
        <thead className="border-b border-subtle text-left text-[11px] tracking-wide text-muted uppercase">
          <tr>
            <th className="px-4 py-2 font-medium">Job</th>
            <th className="px-2 py-2 font-medium">Workflow</th>
            <th className="px-2 py-2 font-medium">Trigger</th>
            <th className="px-2 py-2 font-medium">Status</th>
            <th className="px-2 py-2 text-right font-medium">Duration</th>
            <th className="px-2 py-2 font-medium">Finished</th>
            <th className="px-4 py-2 font-medium">Error</th>
          </tr>
        </thead>
        <tbody>
          {entries.map((h) => (
            <tr key={h.id} onClick={() => navigate(`/history/${h.id}`)} className="cursor-pointer border-b border-subtle last:border-0 hover:bg-hover/50">
              <td className="px-4 py-2 font-mono text-xs text-accent-blue">{shortId(h.id)}</td>
              <td className="max-w-[220px] truncate px-2 py-2 text-bright">
                {h.parent_job_id && <SubJobBadge index={h.item_index} />}
                {h.workflow_name}
              </td>
              <td className="px-2 py-2 text-xs">
                {h.trigger_kind}
                {h.trigger_source && h.trigger_source !== h.trigger_kind && (
                  <span className="ml-1 font-mono text-muted">{h.trigger_source}</span>
                )}
              </td>
              <td className="px-2 py-2"><StatusBadge status={h.status} /></td>
              <td className="px-2 py-2 text-right font-mono text-xs tabular-nums">
                {formatDuration(durationBetween(h.started_at, h.finished_at))}
              </td>
              <td className="px-2 py-2 text-xs whitespace-nowrap text-muted">{formatDateTime(h.finished_at)}</td>
              <td className="max-w-[320px] truncate px-4 py-2 text-xs text-accent-red" title={h.last_error ?? undefined}>
                {h.last_error}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
