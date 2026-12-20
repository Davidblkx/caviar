import { useState } from "react";
import { Link } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { RefreshCw, Trash2 } from "lucide-react";
import { api, call, errorMessage } from "../../api/client.ts";
import { useWorkflows } from "../../api/queries.ts";
import type { DedupScopeSummary } from "../../api/types.ts";
import { Button, Card, EmptyState, ErrorBanner, Spinner } from "../../components/ui.tsx";
import { useToast } from "../../components/Toast.tsx";
import { formatDateTime } from "../../lib/format.ts";

/** Scope prefix of the reader's built-in deduplication; the workflow id follows. */
const PREFIX = "proton_reader:";

/** Emails each workflow's `proton_mail_reader` nodes remember (`skip_seen`). */
export default function SeenEmailsCard() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const workflows = useWorkflows();
  const scopes = useQuery({
    queryKey: ["dedup", "scopes", PREFIX],
    queryFn: () => call(api.GET("/api/v1/dedup/scopes", { params: { query: { prefix: PREFIX } } })),
  });
  const [clearing, setClearing] = useState<string | null>(null);

  const clear = async (s: DedupScopeSummary, name: string) => {
    if (!window.confirm(`Clear the seen emails of ${name}? Emails still within its lookback are processed again.`)) return;
    setClearing(s.scope);
    try {
      const res = await call(api.DELETE("/api/v1/dedup/{scope}", { params: { path: { scope: s.scope } } }));
      toast({ kind: "success", message: `Cleared ${res.deleted} cached email${res.deleted === 1 ? "" : "s"}` });
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
    } finally {
      setClearing(null);
      void queryClient.invalidateQueries({ queryKey: ["dedup"] });
    }
  };

  return (
    <Card
      title="Seen emails cache"
      actions={
        <Button size="sm" variant="ghost" icon={RefreshCw} busy={scopes.isFetching} onClick={() => void scopes.refetch()}>
          Refresh
        </Button>
      }
      bodyClassName=""
      className="max-w-3xl"
    >
      {scopes.error ? (
        <div className="p-4">
          <ErrorBanner error={scopes.error} onRetry={() => void scopes.refetch()} />
        </div>
      ) : !scopes.data ? (
        <Spinner />
      ) : scopes.data.length === 0 ? (
        <EmptyState>
          No workflows have cached seen emails yet. Enable <code className="font-mono">skip_seen</code> on a Proton Mail reader node to process each
          email once.
        </EmptyState>
      ) : (
        <table className="w-full text-[13px]">
          <thead className="border-b border-subtle text-left text-[11px] tracking-wide text-muted uppercase">
            <tr>
              <th className="px-4 py-2 font-medium">Workflow</th>
              <th className="px-2 py-2 font-medium">Cached</th>
              <th className="px-2 py-2 font-medium">Last seen</th>
              <th className="px-4 py-2" />
            </tr>
          </thead>
          <tbody>
            {scopes.data.map((s) => {
              const id = s.scope.slice(PREFIX.length);
              const workflow = workflows.data?.find((w) => w.id === id);
              const deleted = workflows.isSuccess && !workflow;
              return (
                <tr key={s.scope} className="border-b border-subtle last:border-0">
                  <td className="max-w-[280px] truncate px-4 py-2" title={id}>
                    {deleted ? (
                      <span className="text-muted">
                        Deleted workflow <span className="font-mono text-xs">{id.slice(0, 8)}…</span>
                      </span>
                    ) : (
                      <Link to={`/workflows/${id}`} className="text-bright hover:text-accent-blue hover:underline">
                        {workflow?.name ?? id}
                      </Link>
                    )}
                  </td>
                  <td className="px-2 py-2 whitespace-nowrap">
                    {s.count} email{s.count === 1 ? "" : "s"}
                  </td>
                  <td className="px-2 py-2 text-xs whitespace-nowrap text-muted">{formatDateTime(s.last_created_at)}</td>
                  <td className="px-4 py-2">
                    <div className="flex items-center justify-end gap-2">
                      <Link to={`/settings?tab=deduplication&scope=${encodeURIComponent(s.scope)}`} className="text-xs text-accent-blue hover:underline">
                        Inspect
                      </Link>
                      <Button
                        size="sm"
                        variant="ghost"
                        icon={Trash2}
                        busy={clearing === s.scope}
                        onClick={() => void clear(s, workflow ? `“${workflow.name}”` : "this workflow")}
                        className="hover:text-accent-red"
                      >
                        Clear cache
                      </Button>
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </Card>
  );
}
