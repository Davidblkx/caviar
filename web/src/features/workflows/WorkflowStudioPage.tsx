import { useCallback, useEffect, useEffectEvent, useMemo, useState, type DragEvent } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Background,
  BackgroundVariant,
  Controls,
  MiniMap,
  ReactFlow,
  ReactFlowProvider,
  useEdgesState,
  useNodesState,
  useReactFlow,
  type Connection,
  type NodeTypes,
} from "@xyflow/react";
import {
  AlertTriangle,
  ArrowLeft,
  CheckCircle2,
  PanelLeft,
  PanelRight,
  Play,
  Save,
  Settings2,
  ShieldCheck,
} from "lucide-react";
import "./flow.css";
import { api, call, ApiError, errorMessage } from "../../api/client.ts";
import { useEventCatalog, useNodeCatalog, useWorkflow } from "../../api/queries.ts";
import type {
  EventCatalogEntry,
  NodeCatalogEntry,
  ValidationIssue,
  Workflow,
  WorkflowInput,
  WorkflowStatus,
} from "../../api/types.ts";
import { Button, ErrorBanner, Spinner, inputClass } from "../../components/ui.tsx";
import StatusBadge from "../../components/StatusBadge.tsx";
import { useToast } from "../../components/Toast.tsx";
import { useDebounced, useMediaQuery } from "../../lib/hooks.ts";
import CaviarNodeCard from "./components/CaviarNodeCard.tsx";
import NodePalette, { NODE_DRAG_TYPE } from "./components/NodePalette.tsx";
import NodeInspector from "./components/NodeInspector.tsx";
import ManualRunModal from "./components/ManualRunModal.tsx";
import WorkflowSettingsModal, { type WorkflowMeta } from "./components/WorkflowSettingsModal.tsx";
import { StudioContext } from "./studioContext.ts";
import {
  ON_ERROR,
  branchesFor,
  edgeId,
  fromDefinition,
  makeEdge,
  toDefinition,
  uniqueNodeId,
  wouldCreateCycle,
  type StudioEdge,
  type StudioNode,
  type StudioNodeData,
} from "./graphUtils.ts";

const NODE_TYPES: NodeTypes = { caviar: CaviarNodeCard };
/** Toolbar labels: icons only on narrow screens. */
const LABEL = "max-[1279px]:sr-only";
const WIDE = "(min-width: 1280px)";

export default function WorkflowStudioPage() {
  const { id } = useParams();
  const workflow = useWorkflow(id);
  const catalog = useNodeCatalog();
  const events = useEventCatalog();
  const error = workflow.error ?? catalog.error ?? events.error;

  if (error) {
    return (
      <div className="p-6">
        <ErrorBanner error={error} />
        <Link to="/workflows" className="mt-3 inline-block text-accent-blue hover:underline">
          Back to workflows
        </Link>
      </div>
    );
  }
  if (!workflow.data || !catalog.data || !events.data) return <Spinner label="Loading studio…" />;
  return (
    <ReactFlowProvider>
      <StudioEditor key={workflow.data.id} workflow={workflow.data} catalog={catalog.data} events={events.data} />
    </ReactFlowProvider>
  );
}

function StudioEditor({
  workflow,
  catalog,
  events,
}: {
  workflow: Workflow;
  catalog: NodeCatalogEntry[];
  events: EventCatalogEntry[];
}) {
  const toast = useToast();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const flow = useReactFlow<StudioNode, StudioEdge>();
  const wide = useMediaQuery(WIDE);

  const initial = useMemo(() => fromDefinition(workflow.definition), [workflow.definition]);
  const [nodes, setNodes, onNodesChange] = useNodesState<StudioNode>(initial.nodes);
  const [edges, setEdges, onEdgesChange] = useEdgesState<StudioEdge>(initial.edges);
  const [meta, setMeta] = useState<WorkflowMeta>({
    name: workflow.name,
    description: workflow.description,
    cron: workflow.cron ?? "",
    subscribed_events: workflow.subscribed_events,
  });
  const [status, setStatus] = useState<WorkflowStatus>(workflow.status);
  const [entryNodeId, setEntryNodeId] = useState<string | null>(workflow.definition.entry_node_id ?? null);
  // Side panes sit beside the canvas on wide screens and overlay it on narrow ones,
  // where the palette starts closed.
  const [paletteWide, setPaletteWide] = useState(true);
  const [paletteNarrow, setPaletteNarrow] = useState(false);
  const paletteOpen = wide ? paletteWide : paletteNarrow;
  const togglePalette = () => (wide ? setPaletteWide((o) => !o) : setPaletteNarrow((o) => !o));
  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [runOpen, setRunOpen] = useState(false);
  const [saving, setSaving] = useState(false);

  const catalogMap = useMemo(() => new Map(catalog.map((c) => [c.key, c])), [catalog]);

  const draft: WorkflowInput = useMemo(
    () => ({
      name: meta.name,
      description: meta.description,
      status: status === "invalid" ? "inactive" : status,
      cron: meta.cron.trim() || null,
      subscribed_events: meta.subscribed_events,
      definition: toDefinition(nodes, edges, entryNodeId),
    }),
    [meta, status, nodes, edges, entryNodeId],
  );
  const draftJson = useMemo(() => JSON.stringify(draft), [draft]);
  const [savedJson, setSavedJson] = useState(draftJson);
  const dirty = draftJson !== savedJson;

  // Live diagnostics: validate the unsaved draft once edits pause.
  const debouncedJson = useDebounced(draftJson, 500);
  const validation = useQuery({
    queryKey: ["workflows", "validate", debouncedJson],
    queryFn: () => call(api.POST("/api/v1/workflows/validate", { body: JSON.parse(debouncedJson) as WorkflowInput })),
    staleTime: Infinity,
    placeholderData: (prev) => prev,
  });
  const issues: ValidationIssue[] = validation.data?.issues ?? workflow.validation_errors;
  const issuesByNode = useMemo(() => {
    const map = new Map<string, ValidationIssue[]>();
    for (const issue of issues) {
      if (issue.node_id) map.set(issue.node_id, [...(map.get(issue.node_id) ?? []), issue]);
    }
    return map;
  }, [issues]);

  const selected = nodes.find((n) => n.selected) ?? null;
  const takenIds = useMemo(() => new Set(nodes.map((n) => n.id)), [nodes]);
  const studio = useMemo(() => ({ catalog: catalogMap, issuesByNode }), [catalogMap, issuesByNode]);

  // ---------------------------------------------------------------- graph edits

  const onConnect = useCallback(
    (c: Connection) => {
      if (!c.sourceHandle) return;
      // One edge per branch: a new connection replaces the branch's previous target.
      setEdges((es) => [
        ...es.filter((e) => !(e.source === c.source && e.sourceHandle === c.sourceHandle)),
        makeEdge(c.source, c.sourceHandle!, c.target),
      ]);
    },
    [setEdges],
  );

  const isValidConnection = useCallback(
    (c: Connection | StudioEdge) =>
      !!c.source && !!c.target && c.source !== c.target && !wouldCreateCycle(edges, c.source, c.target),
    [edges],
  );

  const addNode = useCallback(
    (key: string, position?: { x: number; y: number }) => {
      const id = uniqueNodeId(key, takenIds);
      let pos = position;
      if (!pos) {
        const pane = document.querySelector(".react-flow")?.getBoundingClientRect();
        const center = pane ? { x: pane.left + pane.width / 2, y: pane.top + pane.height / 2 } : { x: 400, y: 300 };
        pos = flow.screenToFlowPosition(center);
        pos = { x: pos.x - 115 + (takenIds.size % 5) * 16, y: pos.y - 40 + (takenIds.size % 5) * 16 };
      }
      setNodes((ns) => [
        ...ns.map((n) => (n.selected ? { ...n, selected: false } : n)),
        { id, type: "caviar", position: pos, selected: true, data: { node_key: key, input: {} } },
      ]);
      setInspectorOpen(true);
    },
    [flow, setNodes, takenIds],
  );

  const onDrop = (e: DragEvent) => {
    const key = e.dataTransfer.getData(NODE_DRAG_TYPE);
    if (!key) return;
    e.preventDefault();
    const p = flow.screenToFlowPosition({ x: e.clientX, y: e.clientY });
    addNode(key, { x: p.x - 115, y: p.y - 20 });
  };

  const updateNode = (id: string, patch: Partial<StudioNodeData>) => {
    const node = nodes.find((n) => n.id === id);
    if (!node) return;
    const data = { ...node.data, ...patch };
    setNodes((ns) => ns.map((n) => (n.id === id ? { ...n, data } : n)));
    // Drop wiring of branches that no longer exist (e.g. a deleted switch case).
    const handles = new Set([...branchesFor(catalogMap.get(data.node_key), data.input).map((b) => b.key), ON_ERROR]);
    setEdges((es) => es.filter((e) => e.source !== id || handles.has(e.sourceHandle ?? "")));
  };

  const renameNode = (from: string, to: string) => {
    setNodes((ns) => ns.map((n) => (n.id === from ? { ...n, id: to } : n)));
    setEdges((es) =>
      es.map((e) => {
        if (e.source !== from && e.target !== from) return e;
        const source = e.source === from ? to : e.source;
        const target = e.target === from ? to : e.target;
        return { ...e, id: edgeId(source, e.sourceHandle ?? ""), source, target };
      }),
    );
    if (entryNodeId === from) setEntryNodeId(to);
  };

  const renameBranch = (nodeId: string, from: string, to: string) => {
    setEdges((es) =>
      es.map((e) => (e.source === nodeId && e.sourceHandle === from ? makeEdge(nodeId, to, e.target) : e)),
    );
  };

  const deleteNode = (id: string) => {
    setNodes((ns) => ns.filter((n) => n.id !== id));
    setEdges((es) => es.filter((e) => e.source !== id && e.target !== id));
    if (entryNodeId === id) setEntryNodeId(null);
  };

  const focusNode = (id: string) => {
    const node = nodes.find((n) => n.id === id);
    if (!node) return;
    setNodes((ns) => ns.map((n) => ({ ...n, selected: n.id === id })));
    setInspectorOpen(true);
    void flow.setCenter(node.position.x + 115, node.position.y + 50, { zoom: 1.1, duration: 300 });
  };

  // ---------------------------------------------------------------- persistence

  const save = async () => {
    if (saving) return;
    setSaving(true);
    try {
      const saved = await call(
        api.PUT("/api/v1/workflows/{id}", { params: { path: { id: workflow.id } }, body: draft }),
      );
      setSavedJson(draftJson);
      queryClient.setQueryData(["workflows", workflow.id], saved);
      void queryClient.invalidateQueries({ queryKey: ["workflows"], exact: true });
      toast({ kind: "success", message: "Workflow saved" });
    } catch (e) {
      const message =
        e instanceof ApiError && e.code === "validation_failed"
          ? "An active workflow must be valid: fix the issues or deactivate it to save a draft."
          : errorMessage(e);
      toast({ kind: "error", message });
    } finally {
      setSaving(false);
    }
  };

  const onKeyDown = useEffectEvent((e: KeyboardEvent) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void save();
    }
  });
  useEffect(() => {
    const handler = (e: KeyboardEvent) => onKeyDown(e);
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);

  useEffect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);

  const validateNow = async () => {
    try {
      const result = await call(api.POST("/api/v1/workflows/validate", { body: draft }));
      queryClient.setQueryData(["workflows", "validate", draftJson], result);
      toast(
        result.valid
          ? { kind: "success", message: "No issues found" }
          : { kind: "error", message: `${result.issues.length} issue${result.issues.length === 1 ? "" : "s"} found` },
      );
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
    }
  };

  const leave = () => {
    if (!dirty || window.confirm("Discard unsaved changes?")) navigate("/workflows");
  };

  const active = status === "active";
  const canActivate = issues.length === 0;
  const runBlocked = dirty ? "Save your changes first" : !active ? "Activate the workflow to run it" : null;

  const overlayPane = "max-[1279px]:absolute max-[1279px]:inset-y-0 max-[1279px]:z-20 max-[1279px]:shadow-2xl";

  return (
    <StudioContext.Provider value={studio}>
      <div className="flex min-h-0 flex-1 flex-col">
        {/* Toolbar */}
        <header className="flex h-12 shrink-0 items-center gap-2 border-b border-subtle bg-surface px-3">
          <Button variant="ghost" size="sm" icon={ArrowLeft} onClick={leave} aria-label="Back to workflows" />
          <input
            className={`${inputClass} h-8 w-64 min-w-24 shrink border-transparent bg-transparent font-semibold hover:border-strong focus:bg-canvas`}
            value={meta.name}
            onChange={(e) => setMeta({ ...meta, name: e.target.value })}
            aria-label="Workflow name"
          />
          <StatusBadge status={active ? "active" : canActivate ? "inactive" : "invalid"} />
          <label
            className={`flex items-center gap-1.5 text-[12px] ${!canActivate && !active ? "cursor-not-allowed opacity-50" : "cursor-pointer"}`}
            title={!canActivate && !active ? `Fix ${issues.length} issue(s) to activate` : "Only active workflows run"}
          >
            <input
              type="checkbox"
              checked={active}
              disabled={!canActivate && !active}
              onChange={(e) => setStatus(e.target.checked ? "active" : "inactive")}
              className="accent-[var(--accent-green)]"
            />
            <span className={LABEL}>Active</span>
          </label>
          <div className="ml-auto flex shrink-0 items-center gap-1.5">
            <Button size="sm" variant="ghost" icon={PanelLeft} onClick={togglePalette} aria-label="Toggle node palette" />
            <Button size="sm" variant="ghost" icon={PanelRight} onClick={() => setInspectorOpen((o) => !o)} aria-label="Toggle inspector" />
            <Button size="sm" icon={Settings2} onClick={() => setSettingsOpen(true)} title="Settings">
              <span className={LABEL}>Settings</span>
            </Button>
            <Button size="sm" icon={ShieldCheck} onClick={() => void validateNow()} title="Validate">
              <span className={LABEL}>Validate</span>
            </Button>
            <Button size="sm" variant={dirty ? "primary" : "secondary"} icon={Save} busy={saving} onClick={() => void save()} title="Save (Ctrl/Cmd+S)">
              <span className={LABEL}>Save</span>
              {dirty && <span className="size-1.5 rounded-full bg-current" aria-label="unsaved changes" />}
            </Button>
            <Button
              size="sm"
              variant="success"
              icon={Play}
              disabled={!!runBlocked}
              title={runBlocked ?? "Run now"}
              onClick={() => setRunOpen(true)}
              aria-label="Run"
            >
              <span className={LABEL}>Run</span>
            </Button>
          </div>
        </header>

        <div className="relative flex min-h-0 flex-1">
          {paletteOpen && (
            <aside className={`w-60 shrink-0 border-r border-subtle bg-chrome ${overlayPane} max-[1279px]:left-0`}>
              <NodePalette catalog={catalog} onAdd={(key) => addNode(key)} />
            </aside>
          )}

          <div className="relative min-w-0 flex-1" onDragOver={(e) => e.preventDefault()} onDrop={onDrop}>
            <ReactFlow<StudioNode, StudioEdge>
              nodes={nodes}
              edges={edges}
              nodeTypes={NODE_TYPES}
              onNodesChange={onNodesChange}
              onEdgesChange={onEdgesChange}
              onConnect={onConnect}
              isValidConnection={isValidConnection}
              onNodeClick={() => setInspectorOpen(true)}
              deleteKeyCode={["Backspace", "Delete"]}
              fitView
              fitViewOptions={{ maxZoom: 1.1, padding: 0.2 }}
              minZoom={0.2}
              proOptions={{ hideAttribution: true }}
            >
              <Background variant={BackgroundVariant.Dots} gap={18} size={1.2} />
              <Controls position="bottom-left" />
              {wide && <MiniMap position="bottom-right" pannable zoomable />}
            </ReactFlow>
            <Diagnostics issues={issues} onFocusNode={focusNode} onOpenSettings={() => setSettingsOpen(true)} checking={validation.isFetching} />
          </div>

          {inspectorOpen && (selected || wide) && (
            <aside className={`w-[400px] shrink-0 overflow-auto border-l border-subtle bg-surface ${overlayPane} max-[1279px]:right-0`}>
              {selected ? (
                <NodeInspector
                  key={selected.id}
                  node={selected}
                  entry={catalogMap.get(selected.data.node_key)}
                  issues={issuesByNode.get(selected.id) ?? []}
                  takenIds={takenIds}
                  scope={{ nodeId: selected.id, nodes, edges, subscribedEvents: meta.subscribed_events, events }}
                  onChange={(patch) => updateNode(selected.id, patch)}
                  onRename={(to) => renameNode(selected.id, to)}
                  onRenameBranch={(from, to) => renameBranch(selected.id, from, to)}
                  onDelete={() => deleteNode(selected.id)}
                />
              ) : (
                <div className="flex flex-col gap-2 p-4 text-[13px] text-muted">
                  <p className="text-bright">Select a node to edit it.</p>
                  <p>Drag nodes from the palette, then connect a branch (right) to the next node's input (left). Each branch leads to one node.</p>
                  <p>
                    Inputs accept templates such as <code className="font-mono">{"{{$input.amount}}"}</code> or{" "}
                    <code className="font-mono">{"{{node_id.field}}"}</code>.
                  </p>
                </div>
              )}
            </aside>
          )}
        </div>
      </div>

      {settingsOpen && (
        <WorkflowSettingsModal meta={meta} events={events} onApply={setMeta} onClose={() => setSettingsOpen(false)} />
      )}
      {runOpen && <ManualRunModal workflowId={workflow.id} workflowName={meta.name} onClose={() => setRunOpen(false)} />}
    </StudioContext.Provider>
  );
}

function Diagnostics({
  issues,
  onFocusNode,
  onOpenSettings,
  checking,
}: {
  issues: ValidationIssue[];
  onFocusNode: (id: string) => void;
  onOpenSettings: () => void;
  checking: boolean;
}) {
  const [open, setOpen] = useState(true);
  if (issues.length === 0) {
    return (
      <div className="pointer-events-none absolute top-3 left-1/2 flex -translate-x-1/2 items-center gap-1.5 rounded-full border border-subtle bg-surface/90 px-3 py-1 text-[11px] text-accent-green">
        <CheckCircle2 className="size-3.5" aria-hidden /> {checking ? "Checking…" : "Valid"}
      </div>
    );
  }
  return (
    <div className="absolute top-3 left-1/2 z-10 w-[min(560px,90%)] -translate-x-1/2 rounded-md border border-accent-red/50 bg-surface/95 text-[12px] shadow-lg">
      <button
        type="button"
        className="flex h-8 w-full items-center gap-1.5 px-3 text-accent-red"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
      >
        <AlertTriangle className="size-3.5" aria-hidden />
        {issues.length} issue{issues.length === 1 ? "" : "s"}
        <span className="ml-auto text-muted">{open ? "Hide" : "Show"}</span>
      </button>
      {open && (
        <ul className="max-h-40 overflow-auto border-t border-subtle py-1">
          {issues.map((issue, i) => (
            <li key={i}>
              <button
                type="button"
                onClick={() => (issue.node_id ? onFocusNode(issue.node_id) : onOpenSettings())}
                className="flex w-full gap-2 px-3 py-1 text-left hover:bg-hover"
              >
                <code className="shrink-0 font-mono text-muted">{issue.node_id ?? "workflow"}</code>
                <span className="text-primary">
                  {issue.field && <code className="font-mono">{issue.field}: </code>}
                  {issue.message}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
