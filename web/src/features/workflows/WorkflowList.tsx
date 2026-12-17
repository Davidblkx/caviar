import { useState, type DragEvent, type ReactNode } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { useQueryClient } from "@tanstack/react-query";
import { ChevronRight, Clock, Copy, Folder, FolderInput, FolderPlus, Pencil, Play, Plus, Power, Search, Trash2, X, Zap } from "lucide-react";
import { api, call, errorMessage } from "../../api/client.ts";
import { useWorkflowFolders, useWorkflows } from "../../api/queries.ts";
import type { Workflow, WorkflowFolder, WorkflowInput, WorkflowSummary } from "../../api/types.ts";
import PageHeader from "../../components/PageHeader.tsx";
import StatusBadge from "../../components/StatusBadge.tsx";
import { Button, EmptyState, ErrorBanner, Spinner, inputCls } from "../../components/ui.tsx";
import { useToast } from "../../components/Toast.tsx";
import { relativeTime } from "../../lib/format.ts";
import { useNow } from "../../lib/useNow.ts";
import { FolderFormModal, MoveToFolderModal } from "./components/FolderModals.tsx";
import ManualRunModal from "./components/ManualRunModal.tsx";
import { folderBreadcrumbs, folderDescendantIds, folderPathLabel, uniqueWorkflowName } from "./folderUtils.ts";

/** A row that can be moved to another folder. */
type Item = { kind: "workflow"; workflow: WorkflowSummary } | { kind: "folder"; folder: WorkflowFolder };

const DRAG_TYPE = "application/x-caviar-workflow-item";

const itemName = (item: Item) => (item.kind === "workflow" ? item.workflow.name : item.folder.name);
const itemParent = (item: Item) => (item.kind === "workflow" ? item.workflow.folder_id : item.folder.parent_id) ?? null;

const folderUrl = (folderId: string | null) => (folderId ? `/workflows?folder=${folderId}` : "/workflows");

const count = (n: number, noun: string) => `${n} ${noun}${n === 1 ? "" : "s"}`;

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
  const [dragged, setDragged] = useState<Item | null>(null);
  // The hovered drop target; `undefined` when there is none (`null` is the root).
  const [dropTarget, setDropTarget] = useState<string | null | undefined>(undefined);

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
      // instead of mounting with stale cached data.
      queryClient.removeQueries({ queryKey: ["workflows"], predicate: (q) => q.queryKey.length > 1 });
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
      const wf = await fetchWorkflow(w.id);
      const copy = await call(
        api.POST("/api/v1/workflows", { body: { ...inputOf(wf), name: uniqueName(`Copy of ${wf.name}`), status: "inactive" } }),
      );
      toast({ kind: "success", message: `Created ${copy.name}`, link: { to: `/workflows/${copy.id}`, label: "Open" } });
    });

  const remove = (w: WorkflowSummary) => {
    if (!window.confirm(`Delete “${w.name}”? Running jobs keep their own copy.`)) return;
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
      if (item.kind === "workflow") {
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

  const canDrop = (target: string | null): boolean => {
    if (!dragged || itemParent(dragged) === target) return false;
    return dragged.kind === "workflow" || target === null || !folderDescendantIds(dragged.folder.id, allFolders).has(target);
  };

  const dragProps = (item: Item) => ({
    draggable: true,
    onDragStart: (e: DragEvent) => {
      e.dataTransfer.setData(DRAG_TYPE, itemName(item));
      e.dataTransfer.effectAllowed = "move";
      setDragged(item);
    },
    onDragEnd: () => {
      setDragged(null);
      setDropTarget(undefined);
    },
  });

  const dropProps = (target: string | null) => ({
    onDragOver: (e: DragEvent) => {
      if (!canDrop(target)) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "move";
      setDropTarget(target);
    },
    onDragLeave: (e: DragEvent) => {
      if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
        setDropTarget((cur) => (cur === target ? undefined : cur));
      }
    },
    onDrop: (e: DragEvent) => {
      if (!dragged || !canDrop(target)) return;
      e.preventDefault();
      const item = dragged;
      setDragged(null);
      setDropTarget(undefined);
      void move(item, target);
    },
  });
  const dropClass = (target: string | null) => (dropTarget === target ? "bg-accent-blue/10 ring-1 ring-accent-blue ring-inset" : "");

  const crumb = (id: string | null, label: string) => {
    const here = id === currentId;
    return (
      <Link
        to={folderUrl(id)}
        draggable={false}
        onClick={() => setQuery("")}
        aria-current={here ? "page" : undefined}
        className={`max-w-56 truncate rounded px-1.5 py-1 ${here ? "font-medium text-bright" : "text-muted hover:text-accent-blue"} ${dropClass(id)}`}
        {...dropProps(id)}
      >
        {label}
      </Link>
    );
  };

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
          <nav aria-label="Folder path" className="flex min-w-0 flex-wrap items-center text-[13px]">
            {crumb(null, "Workflows")}
            {crumbs.map((f) => (
              <span key={f.id} className="flex min-w-0 items-center">
                <ChevronRight className="size-3.5 shrink-0 text-muted" aria-hidden />
                {crumb(f.id, f.name)}
              </span>
            ))}
          </nav>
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
                    className={`border-b border-subtle last:border-0 hover:bg-hover/50 ${dropClass(f.id)}`}
                    {...dragProps({ kind: "folder", folder: f })}
                    {...dropProps(f.id)}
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
                      {searching && <FolderBadge folderId={f.parent_id ?? null} label={folderPathLabel(f.parent_id ?? null, folderMap)} onOpen={() => setQuery("")} />}
                    </td>
                    <td colSpan={4} className="px-2 py-2.5 text-xs text-muted">
                      {folderContents(
                        allFolders.filter((c) => c.parent_id === f.id).length,
                        allWorkflows.filter((w) => w.folder_id === f.id).length,
                      )}
                    </td>
                    <td className="px-4 py-2.5">
                      <div className="flex justify-end gap-1">
                        <Button size="sm" variant="ghost" icon={Pencil} title="Rename" aria-label={`Rename folder ${f.name}`} onClick={() => setEditingFolder(f)} />
                        <Button size="sm" variant="ghost" icon={FolderInput} title="Move to folder" aria-label={`Move folder ${f.name}`} onClick={() => setMoving({ kind: "folder", folder: f })} />
                        <Button size="sm" variant="ghost" icon={Trash2} busy={busy === `folder:${f.id}`} title="Delete" aria-label={`Delete folder ${f.name}`} className="hover:text-accent-red" onClick={() => removeFolder(f)} />
                      </div>
                    </td>
                  </tr>
                ))}
                {shownWorkflows.map((w) => {
                  const issues = w.validation_errors.length;
                  return (
                    <tr key={w.id} className="border-b border-subtle last:border-0 hover:bg-hover/50" {...dragProps({ kind: "workflow", workflow: w })}>
                      <td className="max-w-[360px] px-4 py-2.5">
                        <Link to={`/workflows/${w.id}`} draggable={false} className="block truncate font-medium text-bright hover:text-accent-blue">
                          {w.name}
                        </Link>
                        {w.description && <span className="block truncate text-xs text-muted">{w.description}</span>}
                        {searching && <FolderBadge folderId={w.folder_id ?? null} label={folderPathLabel(w.folder_id ?? null, folderMap)} onOpen={() => setQuery("")} />}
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
                          <Button size="sm" variant="ghost" icon={FolderInput} title="Move to folder" aria-label={`Move ${w.name}`} onClick={() => setMoving({ kind: "workflow", workflow: w })} />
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
          currentFolderId={itemParent(moving)}
          excludeFolderId={moving.kind === "folder" ? moving.folder.id : undefined}
          folders={allFolders}
          onClose={() => setMoving(null)}
          onMove={(target) => move(moving, target)}
        />
      )}
      {running && <ManualRunModal workflowId={running.id} workflowName={running.name} inputTypeId={running.input_type_id} onClose={() => setRunning(null)} />}
    </>
  );
}

function folderContents(folders: number, workflows: number): ReactNode {
  if (folders + workflows === 0) return "Empty";
  return [...(folders ? [count(folders, "folder")] : []), ...(workflows ? [count(workflows, "workflow")] : [])].join(" · ");
}

/** Where a search result lives; opens that folder. */
function FolderBadge({ folderId, label, onOpen }: { folderId: string | null; label: string; onOpen: () => void }) {
  return (
    <Link
      to={folderUrl(folderId)}
      draggable={false}
      onClick={onOpen}
      className="mt-0.5 inline-flex max-w-full items-center gap-1 text-[11px] text-muted hover:text-accent-blue"
    >
      <Folder className="size-3 shrink-0" aria-hidden />
      <span className="truncate">{label}</span>
    </Link>
  );
}
