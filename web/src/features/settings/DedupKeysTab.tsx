import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Trash2 } from "lucide-react";
import { api, call, errorMessage } from "../../api/client.ts";
import type { DedupEntry } from "../../api/types.ts";
import { Button, Card, EmptyState, ErrorBanner, JsonView, Spinner, inputCls } from "../../components/ui.tsx";
import { useToast } from "../../components/Toast.tsx";
import { useDebounced } from "../../lib/hooks.ts";
import { formatDateTime } from "../../lib/format.ts";

const PAGE = 100;

/** Keys remembered by `deduplicate` and `proton_mail_reader` nodes; deleting one lets that item be processed again. */
export default function DedupKeysTab({ initialScope = "" }: { initialScope?: string }) {
  const [scope, setScope] = useState(initialScope);
  const debounced = useDebounced(scope.trim(), 300);
  const [page, setPage] = useState(0);
  const [open, setOpen] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [clearing, setClearing] = useState(false);
  const queryClient = useQueryClient();
  const toast = useToast();
  const keys = useQuery({
    queryKey: ["dedup", debounced, page],
    queryFn: () =>
      call(api.GET("/api/v1/dedup", { params: { query: { scope: debounced || undefined, limit: PAGE, offset: page * PAGE } } })),
  });

  const remove = async (e: DedupEntry) => {
    if (!window.confirm(`Forget "${e.key}" in ${e.scope}? The next matching item is processed again.`)) return;
    const id = `${e.scope}\u0000${e.key}`;
    setDeleting(id);
    try {
      await call(api.DELETE("/api/v1/dedup/{scope}/{key}", { params: { path: { scope: e.scope, key: e.key } } }));
      toast({ kind: "success", message: "Key removed" });
    } catch (err) {
      toast({ kind: "error", message: errorMessage(err) });
    } finally {
      setDeleting(null);
      void queryClient.invalidateQueries({ queryKey: ["dedup"] });
    }
  };

  const clearScope = async () => {
    if (!window.confirm(`Clear all deduplication keys in scope "${debounced}"? Matching items will be processed again.`)) return;
    setClearing(true);
    try {
      const res = await call(api.DELETE("/api/v1/dedup/{scope}", { params: { path: { scope: debounced } } }));
      toast({ kind: "success", message: `Cleared ${res.deleted} key${res.deleted === 1 ? "" : "s"}` });
      setPage(0);
    } catch (err) {
      toast({ kind: "error", message: errorMessage(err) });
    } finally {
      setClearing(false);
      void queryClient.invalidateQueries({ queryKey: ["dedup"] });
    }
  };
  // Only for the scope whose keys are listed, not one still being typed.
  const canClear = debounced !== "" && debounced === scope.trim() && !!keys.data && keys.data.length > 0;

  return (
    <Card
      title="Deduplication keys"
      actions={
        <>
          {canClear && (
            <Button size="sm" variant="ghost" icon={Trash2} busy={clearing} onClick={() => void clearScope()} className="hover:text-accent-red">
              Clear scope
            </Button>
          )}
          <input
            className={inputCls("h-7 w-56")}
            placeholder="Filter by scope"
            aria-label="Filter by scope"
            value={scope}
            onChange={(e) => {
              setScope(e.target.value);
              setPage(0);
            }}
          />
        </>
      }
      bodyClassName=""
      className="max-w-5xl"
    >
      {keys.error ? (
        <div className="p-4"><ErrorBanner error={keys.error} onRetry={() => void keys.refetch()} /></div>
      ) : !keys.data ? (
        <Spinner />
      ) : keys.data.length === 0 ? (
        <EmptyState>{debounced ? "No keys in this scope." : "No deduplication keys remembered."}</EmptyState>
      ) : (
        <>
          <table className="w-full text-[13px]">
            <thead className="border-b border-subtle text-left text-[11px] tracking-wide text-muted uppercase">
              <tr>
                <th className="px-4 py-2 font-medium">Scope</th>
                <th className="px-2 py-2 font-medium">Key</th>
                <th className="px-2 py-2 font-medium">Created</th>
                <th className="px-2 py-2 font-medium">Expires</th>
                <th className="px-4 py-2" />
              </tr>
            </thead>
            <tbody>
              {keys.data.map((e) => {
                const id = `${e.scope}\u0000${e.key}`;
                const hasMeta = e.metadata !== undefined && e.metadata !== null;
                return (
                  <tr key={id} className="border-b border-subtle align-top last:border-0">
                    <td className="px-4 py-2 font-mono text-xs">{e.scope}</td>
                    <td className="max-w-[420px] px-2 py-2">
                      <span className="block truncate font-mono text-xs text-bright" title={e.key}>{e.key}</span>
                      {hasMeta && (
                        <button type="button" onClick={() => setOpen(open === id ? null : id)} className="text-[11px] text-muted hover:text-accent-blue">
                          {open === id ? "hide metadata" : "metadata"}
                        </button>
                      )}
                      {open === id && <JsonView value={e.metadata} className="mt-1 max-h-48" />}
                    </td>
                    <td className="px-2 py-2 text-xs whitespace-nowrap text-muted">{formatDateTime(e.created_at)}</td>
                    <td className="px-2 py-2 text-xs whitespace-nowrap text-muted">{e.expires_at ? formatDateTime(e.expires_at) : "never"}</td>
                    <td className="px-4 py-2 text-right">
                      <Button size="sm" variant="ghost" icon={Trash2} busy={deleting === id} onClick={() => void remove(e)} aria-label={`Delete ${e.key}`} className="hover:text-accent-red">
                        Delete
                      </Button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          {(page > 0 || keys.data.length === PAGE) && (
            <div className="flex items-center justify-end gap-2 border-t border-subtle px-4 py-2 text-xs text-muted">
              <Button size="sm" disabled={page === 0} onClick={() => setPage(page - 1)}>Previous</Button>
              <span>Page {page + 1}</span>
              <Button size="sm" disabled={keys.data.length < PAGE} onClick={() => setPage(page + 1)}>Next</Button>
            </div>
          )}
        </>
      )}
    </Card>
  );
}
