import { useState } from "react";
import { useSearchParams } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Plus, Search } from "lucide-react";
import { api, call, errorMessage } from "../api/client.ts";
import type { Package, PackageStatus } from "../api/types.ts";
import PageHeader from "../components/PageHeader.tsx";
import { useToast } from "../components/Toast.tsx";
import { Button, EmptyState, ErrorBanner, Spinner, Tabs, inputCls } from "../components/ui.tsx";
import { useDebounced } from "../lib/hooks.ts";
import { humanize } from "../lib/format.ts";
import { byId, ownerQuery, today, useFinanceUsers, useOwner } from "../features/finance/financeData.ts";
import PackageCardOrRow from "../features/packages/PackageCardOrRow.tsx";
import PackageFormDrawer from "../features/packages/PackageFormDrawer.tsx";

type View = "active" | "all";
const PAGE = 100;

export default function PackagesPage() {
  const [params, setParams] = useSearchParams();
  const view: View = params.get("view") === "all" ? "all" : "active";
  const [owner, setOwner] = useOwner();
  const [search, setSearch] = useState("");
  const [page, setPage] = useState(0);
  const debounced = useDebounced(search.trim(), 300);
  const users = useFinanceUsers();
  const filter = { active_only: view === "active", search: debounced || undefined, ...ownerQuery(owner), limit: PAGE, offset: page * PAGE };
  const packages = useQuery({
    queryKey: ["packages", "list", filter],
    queryFn: () => call(api.GET("/api/v1/packages", { params: { query: filter } })),
  });
  const queryClient = useQueryClient();
  const toast = useToast();
  const [busy, setBusy] = useState<string | null>(null);
  const [editing, setEditing] = useState<Package | "new" | null>(null);

  const act = async (key: string, send: () => Promise<unknown>, success: string) => {
    setBusy(key);
    try {
      await send();
      toast({ kind: "success", message: success });
      return true;
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
      return false;
    } finally {
      setBusy(null);
      void queryClient.invalidateQueries({ queryKey: ["packages"] });
    }
  };
  const setStatus = (p: Package, status: PackageStatus) =>
    void act(
      status === "delivered" ? `delivered:${p.id}` : `status:${p.id}`,
      () => call(api.POST("/api/v1/packages/{id}/status", { params: { path: { id: p.id } }, body: { status } })),
      `${p.description}: ${humanize(status).toLowerCase()}`,
    );
  const setView = (v: View) => {
    const next = new URLSearchParams(params);
    if (v === "all") next.set("view", "all");
    else next.delete("view");
    setParams(next, { replace: true });
    setPage(0);
  };

  const rows = packages.data ?? [];
  const userMap = byId(users.data);
  const now = today();
  return (
    <>
      <PageHeader
        title="Packages"
        actions={
          <select className={inputCls("w-44")} value={owner} onChange={(e) => setOwner(e.target.value)} aria-label="Household filter">
            <option value="all">Everyone</option>
            <option value="shared">Shared only</option>
            {(users.data ?? []).map((u) => <option key={u.id} value={u.id}>{u.name}</option>)}
          </select>
        }
      />
      <div className="flex flex-col gap-4 p-6">
        <div className="flex flex-wrap items-end gap-3">
          <Tabs tabs={[{ id: "active" as const, label: "Active deliveries" }, { id: "all" as const, label: "All / history" }]} value={view} onChange={setView} />
          <div className="relative">
            <Search className="absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted" aria-hidden />
            <input
              className={inputCls("w-72 pl-8")}
              placeholder="Description, carrier or tracking id"
              value={search}
              onChange={(e) => { setSearch(e.target.value); setPage(0); }}
              aria-label="Search packages"
            />
          </div>
          <Button variant="primary" icon={Plus} className="ml-auto" onClick={() => setEditing("new")}>Add package</Button>
        </div>
        {packages.error ? (
          <ErrorBanner error={packages.error} onRetry={() => void packages.refetch()} />
        ) : !packages.data ? (
          <Spinner />
        ) : rows.length === 0 ? (
          <EmptyState>{view === "active" ? "Nothing on its way." : "No packages match."}</EmptyState>
        ) : (
          <ul className="grid grid-cols-1 gap-2 min-[2560px]:grid-cols-2">
            {rows.map((p) => (
              <PackageCardOrRow
                key={p.id}
                pkg={p}
                users={userMap}
                today={now}
                busy={busy}
                onStatus={(s) => setStatus(p, s)}
                onEdit={() => setEditing(p)}
                onDelete={() =>
                  window.confirm(`Delete "${p.description}"?`) &&
                  void act(`delete:${p.id}`, () => call(api.DELETE("/api/v1/packages/{id}", { params: { path: { id: p.id } } })), "Package deleted")
                }
              />
            ))}
          </ul>
        )}
        {(page > 0 || rows.length === PAGE) && (
          <div className="flex items-center justify-end gap-2 text-xs text-muted">
            <Button size="sm" disabled={page === 0} onClick={() => setPage(page - 1)}>Newer</Button>
            <span>Page {page + 1}</span>
            <Button size="sm" disabled={rows.length < PAGE} onClick={() => setPage(page + 1)}>Older</Button>
          </div>
        )}
      </div>
      {editing && (
        <PackageFormDrawer
          pkg={editing === "new" ? null : editing}
          busy={busy === "save"}
          onClose={() => setEditing(null)}
          onSave={(body) =>
            act(
              "save",
              () =>
                editing === "new"
                  ? call(api.POST("/api/v1/packages", { body }))
                  : call(api.PUT("/api/v1/packages/{id}", { params: { path: { id: editing.id } }, body })),
              editing === "new" ? "Package added" : "Package updated",
            )
          }
        />
      )}
    </>
  );
}
