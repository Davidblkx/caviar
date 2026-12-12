import { useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { useQueryClient } from "@tanstack/react-query";
import { Clock, Copy, Pencil, Play, Plus, Power, Trash2, Zap } from "lucide-react";
import { api, call, errorMessage } from "../../api/client.ts";
import { useWorkflows } from "../../api/queries.ts";
import type { Workflow, WorkflowInput, WorkflowSummary } from "../../api/types.ts";
import PageHeader from "../../components/PageHeader.tsx";
import StatusBadge from "../../components/StatusBadge.tsx";
import { Button, EmptyState, ErrorBanner, Spinner } from "../../components/ui.tsx";
import { useToast } from "../../components/Toast.tsx";
import { relativeTime } from "../../lib/format.ts";
import { useNow } from "../../lib/useNow.ts";
import ManualRunModal from "./components/ManualRunModal.tsx";

function inputOf(wf: Workflow): WorkflowInput {
  return {
    name: wf.name,
    description: wf.description,
    status: wf.status === "invalid" ? "inactive" : wf.status,
    cron: wf.cron ?? null,
    subscribed_events: wf.subscribed_events,
    input_type_id: wf.input_type_id ?? null,
    definition: wf.definition,
  };
}

async function fetchWorkflow(id: string): Promise<Workflow> {
  return call(api.GET("/api/v1/workflows/{id}", { params: { path: { id } } }));
}

export default function WorkflowList() {
  const workflows = useWorkflows();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const toast = useToast();
  const now = useNow();
  const [running, setRunning] = useState<WorkflowSummary | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const act = async (key: string, fn: () => Promise<void>) => {
    setBusy(key);
    try {
      await fn();
      await queryClient.invalidateQueries({ queryKey: ["workflows"] });
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
    } finally {
      setBusy(null);
    }
  };

  const create = () =>
    act("new", async () => {
      const wf = await call(
        api.POST("/api/v1/workflows", {
          body: {
            name: "Untitled workflow",
            description: "",
            status: "inactive",
            subscribed_events: [],
            definition: {
              nodes: {
                start: { id: "start", node_key: "start", input: {}, branches: {}, ui: { x: 0, y: 0 } },
              },
            },
          },
        }),
      );
      navigate(`/workflows/${wf.id}`);
    });

  const toggle = (w: WorkflowSummary) =>
    act(`toggle:${w.id}`, async () => {
      const wf = await fetchWorkflow(w.id);
      const status = wf.status === "active" ? "inactive" : "active";
      await call(api.PUT("/api/v1/workflows/{id}", { params: { path: { id: w.id } }, body: { ...inputOf(wf), status } }));
      toast({ kind: "success", message: `${wf.name} is now ${status}` });
    });

  const duplicate = (w: WorkflowSummary) =>
    act(`dup:${w.id}`, async () => {
      const wf = await fetchWorkflow(w.id);
      const copy = await call(
        api.POST("/api/v1/workflows", { body: { ...inputOf(wf), name: `Copy of ${wf.name}`, status: "inactive" } }),
      );
      toast({ kind: "success", message: `Created ${copy.name}`, link: { to: `/workflows/${copy.id}`, label: "Open" } });
    });

  const remove = (w: WorkflowSummary) => {
    if (!window.confirm(`Delete “${w.name}”? Running jobs keep their own copy.`)) return;
    void act(`del:${w.id}`, async () => {
      await call(api.DELETE("/api/v1/workflows/{id}", { params: { path: { id: w.id } } }));
    });
  };

  return (
    <>
      <PageHeader
        title="Workflows"
        actions={
          <Button variant="primary" icon={Plus} busy={busy === "new"} onClick={() => void create()}>
            New workflow
          </Button>
        }
      />
      <div className="p-6">
        {workflows.error ? (
          <ErrorBanner error={workflows.error} onRetry={() => void workflows.refetch()} />
        ) : !workflows.data ? (
          <Spinner />
        ) : workflows.data.length === 0 ? (
          <EmptyState>No workflows yet. Create one to start automating.</EmptyState>
        ) : (
          <div className="overflow-x-auto rounded-md border border-subtle bg-surface">
            <table className="w-full text-[13px]">
              <thead className="border-b border-subtle text-left text-[11px] tracking-wide text-muted uppercase">
                <tr>
                  <th className="px-4 py-2 font-medium">Workflow</th>
                  <th className="px-2 py-2 font-medium">Status</th>
                  <th className="px-2 py-2 font-medium">Triggers</th>
                  <th className="px-2 py-2 text-right font-medium">Nodes</th>
                  <th className="px-2 py-2 font-medium">Updated</th>
                  <th className="px-4 py-2 text-right font-medium">Actions</th>
                </tr>
              </thead>
              <tbody>
                {workflows.data.map((w) => {
                  const issues = w.validation_errors.length;
                  return (
                    <tr key={w.id} className="border-b border-subtle last:border-0 hover:bg-hover/50">
                      <td className="max-w-[360px] px-4 py-2.5">
                        <Link to={`/workflows/${w.id}`} className="block truncate font-medium text-bright hover:text-accent-blue">
                          {w.name}
                        </Link>
                        {w.description && <span className="block truncate text-xs text-muted">{w.description}</span>}
                      </td>
                      <td className="px-2 py-2.5">
                        <div className="flex items-center gap-1.5">
                          <StatusBadge status={w.status} />
                          {issues > 0 && (
                            <span className="text-[11px] text-accent-red" title="Validation issues">
                              {issues} issue{issues === 1 ? "" : "s"}
                            </span>
                          )}
                        </div>
                      </td>
                      <td className="px-2 py-2.5">
                        <div className="flex flex-wrap gap-1">
                          {w.cron && (
                            <span className="flex items-center gap-1 rounded border border-subtle bg-canvas px-1.5 font-mono text-[11px]" title="Cron schedule">
                              <Clock className="size-3 text-accent-purple" aria-hidden /> {w.cron}
                            </span>
                          )}
                          {w.subscribed_events.map((e) => (
                            <span key={e} className="flex items-center gap-1 rounded-full border border-subtle bg-canvas px-1.5 font-mono text-[11px]" title="Subscribed event">
                              <Zap className="size-3 text-accent-amber" aria-hidden /> {e}
                            </span>
                          ))}
                          {!w.cron && w.subscribed_events.length === 0 && <span className="text-xs text-muted">Manual</span>}
                        </div>
                      </td>
                      <td className="px-2 py-2.5 text-right font-mono text-xs tabular-nums">{w.node_count}</td>
                      <td className="px-2 py-2.5 text-xs whitespace-nowrap text-muted">{relativeTime(w.updated_at, now)}</td>
                      <td className="px-4 py-2.5">
                        <div className="flex justify-end gap-1">
                          <Button size="sm" variant="ghost" icon={Pencil} onClick={() => navigate(`/workflows/${w.id}`)} title="Open studio" aria-label={`Open ${w.name}`} />
                          <Button
                            size="sm"
                            variant="ghost"
                            icon={Play}
                            disabled={w.status !== "active"}
                            title={w.status === "active" ? "Run now" : "Only active workflows run"}
                            aria-label={`Run ${w.name}`}
                            onClick={() => setRunning(w)}
                          />
                          <Button
                            size="sm"
                            variant="ghost"
                            icon={Power}
                            busy={busy === `toggle:${w.id}`}
                            disabled={w.status !== "active" && issues > 0}
                            title={w.status === "active" ? "Deactivate" : issues > 0 ? "Fix the issues to activate" : "Activate"}
                            aria-label={`${w.status === "active" ? "Deactivate" : "Activate"} ${w.name}`}
                            onClick={() => void toggle(w)}
                          />
                          <Button size="sm" variant="ghost" icon={Copy} busy={busy === `dup:${w.id}`} title="Duplicate" aria-label={`Duplicate ${w.name}`} onClick={() => void duplicate(w)} />
                          <Button size="sm" variant="ghost" icon={Trash2} busy={busy === `del:${w.id}`} title="Delete" aria-label={`Delete ${w.name}`} className="hover:text-accent-red" onClick={() => remove(w)} />
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </div>
      {running && <ManualRunModal workflowId={running.id} workflowName={running.name} inputTypeId={running.input_type_id} onClose={() => setRunning(null)} />}
    </>
  );
}
