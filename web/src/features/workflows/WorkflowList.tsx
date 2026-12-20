import { useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { useQueryClient } from "@tanstack/react-query";
import { Clock, Copy, Folder, FolderInput, FolderPlus, Pencil, Play, Plus, Power, Search, Trash2, X, Zap } from "lucide-react";
import { api, call, errorMessage } from "../../api/client.ts";
import { useWorkflowFolders, useWorkflows } from "../../api/queries.ts";
import type { Workflow, WorkflowFolder, WorkflowInput, WorkflowSummary } from "../../api/types.ts";
import { FolderBadge, FolderCrumbs, folderContents, useFolderDrag, type DragEntry } from "../../components/FolderExplorer.tsx";
import { FolderFormModal, MoveToFolderModal } from "../../components/FolderModals.tsx";
import PageHeader from "../../components/PageHeader.tsx";
import StatusBadge from "../../components/StatusBadge.tsx";
import { Button, EmptyState, ErrorBanner, Spinner, inputCls } from "../../components/ui.tsx";
import { useToast } from "../../components/Toast.tsx";
import { folderBreadcrumbs, folderPathLabel } from "../../lib/folderUtils.ts";
import { relativeTime } from "../../lib/format.ts";
import { useNow } from "../../lib/useNow.ts";
import ManualRunModal from "./components/ManualRunModal.tsx";
import { uniqueWorkflowName } from "./folderUtils.ts";

/** A row that can be moved to another folder. */
type Item = DragEntry & ({ kind: "item"; workflow: WorkflowSummary } | { kind: "folder"; folder: WorkflowFolder });

const workflowItem = (workflow: WorkflowSummary): Item => ({ kind: "item", id: workflow.id, parentId: workflow.folder_id ?? null, workflow });
const folderItem = (folder: WorkflowFolder): Item => ({ kind: "folder", id: folder.id, parentId: folder.parent_id ?? null, folder });

const DRAG_TYPE = "application/x-caviar-workflow-item";

const itemName = (item: Item) => (item.kind === "item" ? item.workflow.name : item.folder.name);

const folderUrl = (folderId: string | null) => (folderId ? `/workflows?folder=${folderId}` : "/workflows");

function inputOf(wf: Workflow): WorkflowInput {
  return {
    name: wf.name,
    description: wf.description,
    status: wf.status === "invalid" ? "inactive" : wf.status,
    cron: wf.cron ?? null,
    subscribed_events: wf.subscribed_events,
    input_type_id: wf.input_type_id ?? null,
    folder_id: wf.folder_id ?? null,
    definition: wf.definition,
  };
}

async function fetchWorkflow(id: string): Promise<Workflow> {
  return call(api.GET("/api/v1/workflows/{id}", { params: { path: { id } } }));
}

export default function WorkflowList() {
  const workflows = useWorkflows();
  const folders = useWorkflowFolders();
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const toast = useToast();
  const now = useNow();
  const [running, setRunning] = useState<WorkflowSummary | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [editingFolder, setEditingFolder] = useState<WorkflowFolder | "new" | null>(null);
  const [moving, setMoving] = useState<Item | null>(null);

  const allFolders = folders.data ?? [];
  const allWorkflows = workflows.data ?? [];
  const folderMap = new Map(allFolders.map((f) => [f.id, f]));
  // A folder deleted meanwhile shows the root.
  const requested = params.get("folder");
  const currentId = requested && folderMap.has(requested) ? requested : null;
  const crumbs = folderBreadcrumbs(currentId, folderMap);

  const q = query.trim().toLowerCase();
  const searching = q !== "";
  const shownFolders = allFolders.filter((f) => (searching ? f.name.toLowerCase().includes(q) : (f.parent_id ?? null) === currentId));
  const shownWorkflows = allWorkflows.filter((w) =>
    searching ? `${w.name} ${w.description}`.toLowerCase().includes(q) : (w.folder_id ?? null) === currentId,
  );

  /** Runs one change and refreshes the list. Resolves to whether it worked. */
  const act = async (key: string, fn: () => Promise<void>): Promise<boolean> => {
    setBusy(key);
    try {
      await fn();
      return true;
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
      return false;
    } finally {
      // Drop cached workflow detail snapshots so opening Studio fetches the updated folder/status
      // instead of mounting with stale cached data. Those open in a Studio tab are refetched.
      queryClient.removeQueries({ queryKey: ["workflows"], type: "inactive", predicate: (q) => q.queryKey.length > 1 });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["workflows"] }),
        queryClient.invalidateQueries({ queryKey: ["workflow-folders"] }),
      ]);
      setBusy(null);
    }
  };

  const uniqueName = (base: string) => uniqueWorkflowName(base, allWorkflows.map((w) => w.name));

  const create = () =>
    act("new", async () => {
      const wf = await call(
        api.POST("/api/v1/workflows", {
          body: {
            name: uniqueName("Untitled workflow"),
            description: "",
            folder_id: currentId,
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
      const copy = await call(api.POST("/api/v1/workflows/{id}/duplicate", { params: { path: { id: w.id } }, body: {} }));
      toast({ kind: "success", message: `Created ${copy.name}`, link: { to: `/workflows/${copy.id}`, label: "Open" } });
    });

  const remove = (w: WorkflowSummary) => {
    if (!window.confirm(`Delete “${w.name}”? Types local to it are deleted too. Running jobs keep their own copy of the graph.`)) return;
    void act(`del:${w.id}`, async () => {
      await call(api.DELETE("/api/v1/workflows/{id}", { params: { path: { id: w.id } } }));
    });
  };

  const saveFolder = (name: string, parent_id: string | null) =>
    act("folder", async () => {
      const body = { name, parent_id };
      if (editingFolder && editingFolder !== "new") {
        await call(api.PUT("/api/v1/workflow-folders/{id}", { params: { path: { id: editingFolder.id } }, body }));
      } else {
        await call(api.POST("/api/v1/workflow-folders", { body }));
      }
    });

  const removeFolder = (f: WorkflowFolder) => {
    const parent = folderPathLabel(f.parent_id ?? null, folderMap);
    if (!window.confirm(`Delete folder “${f.name}”? Workflows and subfolders inside will be moved to ${parent}.`)) return;
    void act(`folder:${f.id}`, async () => {
      await call(api.DELETE("/api/v1/workflow-folders/{id}", { params: { path: { id: f.id } } }));
    });
  };

  const move = (item: Item, target: string | null) =>
    act("move", async () => {
      if (item.kind === "item") {
        await call(
          api.PATCH("/api/v1/workflows/{id}/folder", { params: { path: { id: item.workflow.id } }, body: { folder_id: target } }),
        );
      } else {
        await call(
          api.PUT("/api/v1/workflow-folders/{id}", {
            params: { path: { id: item.folder.id } },
            body: { name: item.folder.name, parent_id: target },
          }),
        );
      }
      const what = item.kind === "folder" ? "folder " : "";
      toast({ kind: "success", message: `Moved ${what}“${itemName(item)}” to ${folderPathLabel(target, folderMap)}` });
    });

  // ---------------------------------------------------------------- drag and drop

  const drag = useFolderDrag<Item>(DRAG_TYPE, allFolders, (item, target) => void move(item, target));

  const error = workflows.error ?? folders.error;
  const retry = () => void Promise.all([workflows.refetch(), folders.refetch()]);

  return (
    <>
      <PageHeader
        title="Workflows"
        actions={
          <>
            <Button icon={FolderPlus} disabled={!folders.data} onClick={() => setEditingFolder("new")}>
              New folder
            </Button>
            <Button variant="primary" icon={Plus} busy={busy === "new"} disabled={!workflows.data || !folders.data} onClick={() => void create()}>
              New workflow
            </Button>
          </>
        }
      />
      <div className="flex flex-col gap-3 p-6">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <FolderCrumbs rootLabel="Workflows" path={crumbs} urlOf={folderUrl} onNavigate={() => setQuery("")} drag={drag} />
          <div className="relative">
            <Search className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted" aria-hidden />
            <input
              className={inputCls("w-64 px-7")}
              placeholder="Search all workflows"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              aria-label="Search workflows and folders"
            />
            {query && (
              <button type="button" onClick={() => setQuery("")} aria-label="Clear search" className="absolute top-1/2 right-2 -translate-y-1/2 text-muted hover:text-bright">
                <X className="size-3.5" />
              </button>
            )}
          </div>
        </div>
        {error ? (
          <ErrorBanner error={error} onRetry={retry} />
        ) : !workflows.data || !folders.data ? (
          <Spinner />
        ) : shownFolders.length + shownWorkflows.length === 0 ? (
          <EmptyState>
            {searching ? (
              "No workflow or folder matches."
            ) : currentId ? (
              <>
                This folder is empty.
                <span className="mt-3 flex justify-center gap-2">
                  <Button size="sm" icon={FolderPlus} onClick={() => setEditingFolder("new")}>
                    Add subfolder
                  </Button>
                  <Button size="sm" icon={Plus} busy={busy === "new"} onClick={() => void create()}>
                    Add workflow
                  </Button>
                </span>
              </>
            ) : (
              "No workflows yet. Create one to start automating."
            )}
          </EmptyState>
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
                {shownFolders.map((f) => (
                  <tr
                    key={f.id}
                    className={`border-b border-subtle last:border-0 hover:bg-hover/50 ${drag.dropClass(f.id)}`}
                    {...drag.dragProps(folderItem(f))}
                    {...drag.dropProps(f.id)}
                  >
                    <td className="max-w-[360px] px-4 py-2.5">
                      <Link
                        to={folderUrl(f.id)}
                        draggable={false}
                        onClick={() => setQuery("")}
                        className="flex min-w-0 items-center gap-2 font-medium text-bright hover:text-accent-blue"
                      >
                        <Folder className="size-4 shrink-0 text-accent-amber" aria-hidden />
                        <span className="truncate">{f.name}</span>
                      </Link>
                      {searching && <FolderBadge to={folderUrl(f.parent_id ?? null)} label={folderPathLabel(f.parent_id ?? null, folderMap)} onOpen={() => setQuery("")} />}
                    </td>
                    <td colSpan={4} className="px-2 py-2.5 text-xs text-muted">
                      {folderContents(
                        allFolders.filter((c) => c.parent_id === f.id).length,
                        allWorkflows.filter((w) => w.folder_id === f.id).length,
                        "workflow",
                      )}
                    </td>
                    <td className="px-4 py-2.5">
                      <div className="flex justify-end gap-1">
                        <Button size="sm" variant="ghost" icon={Pencil} title="Rename" aria-label={`Rename folder ${f.name}`} onClick={() => setEditingFolder(f)} />
                        <Button size="sm" variant="ghost" icon={FolderInput} title="Move to folder" aria-label={`Move folder ${f.name}`} onClick={() => setMoving(folderItem(f))} />
                        <Button size="sm" variant="ghost" icon={Trash2} busy={busy === `folder:${f.id}`} title="Delete" aria-label={`Delete folder ${f.name}`} className="hover:text-accent-red" onClick={() => removeFolder(f)} />
                      </div>
                    </td>
                  </tr>
                ))}
                {shownWorkflows.map((w) => {
                  const issues = w.validation_errors.length;
                  return (
                    <tr key={w.id} className="border-b border-subtle last:border-0 hover:bg-hover/50" {...drag.dragProps(workflowItem(w))}>
                      <td className="max-w-[360px] px-4 py-2.5">
                        <Link to={`/workflows/${w.id}`} draggable={false} className="block truncate font-medium text-bright hover:text-accent-blue">
                          {w.name}
                        </Link>
                        {w.description && <span className="block truncate text-xs text-muted">{w.description}</span>}
                        {searching && <FolderBadge to={folderUrl(w.folder_id ?? null)} label={folderPathLabel(w.folder_id ?? null, folderMap)} onOpen={() => setQuery("")} />}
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
                          <Button size="sm" variant="ghost" icon={FolderInput} title="Move to folder" aria-label={`Move ${w.name}`} onClick={() => setMoving(workflowItem(w))} />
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
      {editingFolder && (
        <FolderFormModal
          folder={editingFolder === "new" ? null : editingFolder}
          parentId={editingFolder === "new" ? currentId : (editingFolder.parent_id ?? null)}
          folders={allFolders}
          onClose={() => setEditingFolder(null)}
          onSubmit={saveFolder}
        />
      )}
      {moving && (
        <MoveToFolderModal
          title={`Move “${itemName(moving)}”`}
          currentFolderId={moving.parentId}
          excludeFolderId={moving.kind === "folder" ? moving.id : undefined}
          folders={allFolders}
          onClose={() => setMoving(null)}
          onMove={(target) => move(moving, target)}
        />
      )}
      {running && <ManualRunModal workflowId={running.id} workflowName={running.name} inputTypeId={running.input_type_id} onClose={() => setRunning(null)} />}
    </>
  );
}
