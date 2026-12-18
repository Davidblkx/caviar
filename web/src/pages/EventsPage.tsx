import { useState } from "react";
import { useSearchParams } from "react-router-dom";
import { useQueryClient } from "@tanstack/react-query";
import { Plus, Search } from "lucide-react";
import { api, call, errorMessage } from "../api/client.ts";
import { useTicketEvent, useTicketEvents } from "../api/queries.ts";
import type { EventCategory, TicketEvent, TicketEventStatus } from "../api/types.ts";
import PageHeader from "../components/PageHeader.tsx";
import { useToast } from "../components/Toast.tsx";
import { Button, EmptyState, ErrorBanner, Modal, Spinner, Tabs, inputCls } from "../components/ui.tsx";
import { useDebounced } from "../lib/hooks.ts";
import { confirmDelete } from "../features/finance/common.tsx";
import { byId, ownerQuery, today, useFinanceUsers, useOwner } from "../features/finance/financeData.ts";
import EventFormDrawer from "../features/tickets/EventFormDrawer.tsx";
import EventRow from "../features/tickets/EventRow.tsx";
import TicketViewerModal from "../features/tickets/TicketViewerModal.tsx";
import { EVENT_CATEGORIES, EVENT_STATUSES } from "../features/tickets/ticketMeta.ts";

type View = "upcoming" | "all";
const PAGE = 100;

export default function EventsPage() {
  const [params, setParams] = useSearchParams();
  const view: View = params.get("view") === "all" ? "all" : "upcoming";
  const [owner, setOwner] = useOwner();
  const [category, setCategory] = useState<EventCategory | "">("");
  const [status, setStatus] = useState<TicketEventStatus | "">("");
  const [search, setSearch] = useState("");
  const [page, setPage] = useState(0);
  const debounced = useDebounced(search.trim(), 300);
  const users = useFinanceUsers();
  const events = useTicketEvents({
    upcoming_only: view === "upcoming",
    status: (view === "all" && status) || undefined,
    category: category || undefined,
    search: debounced || undefined,
    ...ownerQuery(owner),
    limit: PAGE,
    offset: page * PAGE,
  });
  const rows = events.data ?? [];

  // `?event=<id>` shows that event's tickets, even when the filters hide it.
  const viewingId = params.get("event");
  const listed = rows.find((e) => e.id === viewingId);
  const fetched = useTicketEvent(listed ? null : viewingId);
  const viewing = viewingId ? (listed ?? fetched.data) : undefined;

  const queryClient = useQueryClient();
  const toast = useToast();
  const [busy, setBusy] = useState<string | null>(null);
  const [editing, setEditing] = useState<TicketEvent | "new" | null>(null);

  const setParam = (key: string, value: string | null) => {
    const next = new URLSearchParams(params);
    if (value) next.set(key, value);
    else next.delete(key);
    setParams(next, { replace: true });
  };
  const closeViewer = () => setParam("event", null);
  const act = async (key: string, send: () => Promise<unknown>, success: string) => {
    setBusy(key);
    try {
      await send();
      toast({ kind: "success", message: success });
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
    } finally {
      setBusy(null);
      void queryClient.invalidateQueries({ queryKey: ["tickets"] });
    }
  };

  const filtered = !!debounced || !!category || owner !== "all" || (view === "all" && !!status);
  const userMap = byId(users.data);
  const now = today();
  return (
    <>
      <PageHeader
        title="Events"
        actions={
          <select className={inputCls("w-44")} value={owner} onChange={(e) => { setOwner(e.target.value); setPage(0); }} aria-label="Household filter">
            <option value="all">Everyone</option>
            <option value="shared">Shared only</option>
            {(users.data ?? []).map((u) => <option key={u.id} value={u.id}>{u.name}</option>)}
          </select>
        }
      />
      <div className="flex flex-col gap-4 p-6">
        <div className="flex flex-wrap items-end gap-3">
          <Tabs
            tabs={[{ id: "upcoming" as const, label: "Upcoming" }, { id: "all" as const, label: "All / history" }]}
            value={view}
            onChange={(v) => { setParam("view", v === "all" ? "all" : null); setPage(0); }}
          />
          <div className="relative">
            <Search className="absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted" aria-hidden />
            <input
              className={inputCls("w-64 pl-8")}
              placeholder="Title, location or notes"
              value={search}
              onChange={(e) => { setSearch(e.target.value); setPage(0); }}
              aria-label="Search events"
            />
          </div>
          <select className={inputCls("w-40")} value={category} onChange={(e) => { setCategory(e.target.value as EventCategory | ""); setPage(0); }} aria-label="Category filter">
            <option value="">All categories</option>
            {EVENT_CATEGORIES.map((c) => <option key={c.value} value={c.value}>{c.label}</option>)}
          </select>
          {view === "all" && (
            <select className={inputCls("w-36")} value={status} onChange={(e) => { setStatus(e.target.value as TicketEventStatus | ""); setPage(0); }} aria-label="Status filter">
              <option value="">Any status</option>
              {EVENT_STATUSES.map((s) => <option key={s.value} value={s.value}>{s.label}</option>)}
            </select>
          )}
          <Button variant="primary" icon={Plus} className="ml-auto" onClick={() => setEditing("new")}>New event</Button>
        </div>
        {events.error ? (
          <ErrorBanner error={events.error} onRetry={() => void events.refetch()} />
        ) : !events.data ? (
          <Spinner />
        ) : rows.length === 0 ? (
          <EmptyState>{filtered ? "No events match." : view === "upcoming" ? "No upcoming events." : "No events yet."}</EmptyState>
        ) : (
          <ul className="grid grid-cols-1 gap-2 min-[2560px]:grid-cols-2">
            {rows.map((e) => (
              <EventRow
                key={e.id}
                event={e}
                users={userMap}
                today={now}
                busy={busy}
                onOpen={() => (e.tickets.length > 0 ? setParam("event", e.id) : setEditing(e))}
                onTickets={() => setParam("event", e.id)}
                onAttended={() =>
                  void act(
                    `attended:${e.id}`,
                    () => call(api.POST("/api/v1/tickets/events/{id}/status", { params: { path: { id: e.id } }, body: { status: "attended" } })),
                    `${e.title}: attended`,
                  )
                }
                onEdit={() => setEditing(e)}
                onDelete={() =>
                  confirmDelete(`"${e.title}" and its tickets`) &&
                  void act(`delete:${e.id}`, () => call(api.DELETE("/api/v1/tickets/events/{id}", { params: { path: { id: e.id } } })), "Event deleted")
                }
              />
            ))}
          </ul>
        )}
        {(page > 0 || rows.length === PAGE) && (
          <div className="flex items-center justify-end gap-2 text-xs text-muted">
            <Button size="sm" disabled={page === 0} onClick={() => setPage(page - 1)}>Previous</Button>
            <span>Page {page + 1}</span>
            <Button size="sm" disabled={rows.length < PAGE} onClick={() => setPage(page + 1)}>Next</Button>
          </div>
        )}
      </div>
      {viewing ? (
        <TicketViewerModal
          event={viewing}
          onClose={closeViewer}
          onEdit={() => {
            setEditing(viewing);
            closeViewer();
          }}
        />
      ) : (
        viewingId && fetched.error && (
          <Modal title="Event" onClose={closeViewer}><ErrorBanner error={fetched.error} /></Modal>
        )
      )}
      {editing && <EventFormDrawer event={editing === "new" ? null : editing} onClose={() => setEditing(null)} />}
    </>
  );
}
