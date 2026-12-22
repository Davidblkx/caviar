import { memo, useCallback, useEffect, useEffectEvent, useMemo, useRef, useState, type DragEvent } from "react";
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
  type OnConnectEnd,
} from "@xyflow/react";
import {
  AlertTriangle,
  Braces,
  Bug,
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
import { useEventCatalog, useNodeCatalog, useWorkflow, useWorkflowsById } from "../../api/queries.ts";
import {
  asResults,
  type DebugJob,
  type EventCatalogEntry,
  type NodeCatalogEntry,
  type ValidationIssue,
  type Workflow,
  type WorkflowInput,
  type WorkflowStatus,
} from "../../api/types.ts";
import { Button, ErrorBanner, Spinner, inputCls } from "../../components/ui.tsx";
import StatusBadge from "../../components/StatusBadge.tsx";
import { useToast } from "../../components/Toast.tsx";
import { useDebounced, useMediaQuery } from "../../lib/hooks.ts";
import CaviarNodeCard from "./components/CaviarNodeCard.tsx";
import NodePalette, { NODE_DRAG_TYPE } from "./components/NodePalette.tsx";
import NodePickerPopover from "./components/NodePickerPopover.tsx";
import NodeInspector from "./components/NodeInspector.tsx";
import ManualRunModal from "./components/ManualRunModal.tsx";
import DebugRunModal from "./components/DebugRunModal.tsx";
import DebugPanel from "./components/DebugPanel.tsx";
import WorkflowSettingsModal, { type WorkflowMeta } from "./components/WorkflowSettingsModal.tsx";
import StudioTypesDrawer from "./components/StudioTypesDrawer.tsx";
import DockedTypePane, { confirmDiscardType } from "./components/DockedTypePane.tsx";
import { StudioContext, type DockedTypeEntry } from "./studioContext.ts";
import { typeQualifiedName } from "../types/typeModel.ts";
import { useTypeFoldersById, useTypesById } from "../types/typesApi.ts";
import { buildDebugOverlay, loadBreakpoints, saveBreakpoints } from "./debugUtils.ts";
import {
  isObject,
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

interface Point {
  x: number;
  y: number;
}

/** A branch waiting for the node it leads to. */
interface PendingConnection {
  source: string;
  handle: string;
}

/** An open node picker: beside a dropped connection, or centered for a standalone node. */
interface PendingNodePicker {
  anchor: Point | null;
  position?: Point;
  connection?: PendingConnection;
}

const FOCUSABLE = "input:not(:disabled), select:not(:disabled), textarea:not(:disabled)";

const isEditable = (target: EventTarget | null) =>
  target instanceof Element && !!target.closest("input, textarea, select, [contenteditable='true'], .cm-editor");

const DELETE_KEYS = ["Backspace", "Delete"];
const NODE_TYPES: NodeTypes = { caviar: CaviarNodeCard };
/** Toolbar labels: icons only on narrow screens. */
const LABEL = "max-[1279px]:sr-only";
const WIDE = "(min-width: 1280px)";
/** Room for the palette, the docked type pane and the inspector around the canvas. */
const ROOMY = "(min-width: 1600px)";

export interface WorkflowStudioPageProps {
  workflowId: string;
  /** Whether this tab is the one shown: only it reacts to the keyboard. */
  isActive: boolean;
  /** Unsaved changes in the workflow, or in a type open beside it. */
  onDirtyChange: (id: string, dirty: boolean) => void;
  onTitleChange: (id: string, name: string) => void;
  onClose: (id: string) => void;
}

const isNewer = (a: Workflow, b: Workflow) => Date.parse(a.updated_at) > Date.parse(b.updated_at);

/** What the editor cannot take over while it is open, unlike the folder and the status. */
const contentsOf = (w: Workflow) =>
  JSON.stringify([w.name, w.description, w.cron, w.subscribed_events, w.input_type_id, w.definition]);

/** One workflow open in Studio, as a tab of the workflows page. */
export default memo(function WorkflowStudioPage({ workflowId, isActive, onDirtyChange, onTitleChange, onClose }: WorkflowStudioPageProps) {
  const query = useWorkflow(workflowId);
  const catalog = useNodeCatalog();
  const events = useEventCatalog();

  // The version being edited. It is kept here because the tab outlives its query: a failed or
  // dropped refetch must not take the unsaved changes with it.
  const [workflow, setWorkflow] = useState<Workflow | null>(null);
  const [revision, setRevision] = useState(0);
  const [dirty, setDirty] = useState(false);
  const fetched = query.data;
  if (fetched && (!workflow || isNewer(fetched, workflow))) {
    setWorkflow(fetched);
    // Changed elsewhere: start over from that version, unless it would drop unsaved changes.
    if (workflow && !dirty && contentsOf(fetched) !== contentsOf(workflow)) setRevision(revision + 1);
  }

  useEffect(() => {
    onDirtyChange(workflowId, dirty);
    return () => onDirtyChange(workflowId, false);
  }, [workflowId, dirty, onDirtyChange]);
  const setTitle = useCallback((name: string) => onTitleChange(workflowId, name), [workflowId, onTitleChange]);

  if (workflow && catalog.data && events.data) {
    return (
      <ReactFlowProvider>
        <StudioEditor
          key={revision}
          workflow={workflow}
          catalog={catalog.data}
          events={events.data}
          isActive={isActive}
          onSaved={setWorkflow}
          onDirtyChange={setDirty}
          onTitleChange={setTitle}
        />
      </ReactFlowProvider>
    );
  }
  const error = (workflow ? null : query.error) ?? catalog.error ?? events.error;
  if (!error) return <Spinner label="Loading studio…" />;
  return (
    <div className="flex flex-col items-start gap-3 p-6">
      <ErrorBanner error={error} />
      <Button onClick={() => onClose(workflowId)}>Close tab</Button>
    </div>
  );
});

function StudioEditor({
  workflow,
  catalog,
  events,
  isActive,
  onSaved,
  onDirtyChange,
  onTitleChange,
}: {
  workflow: Workflow;
  catalog: NodeCatalogEntry[];
  events: EventCatalogEntry[];
  isActive: boolean;
  onSaved: (workflow: Workflow) => void;
  onDirtyChange: (dirty: boolean) => void;
  onTitleChange: (name: string) => void;
}) {
  const toast = useToast();
  const queryClient = useQueryClient();
  const flow = useReactFlow<StudioNode, StudioEdge>();
  const wide = useMediaQuery(WIDE);
  const roomy = useMediaQuery(ROOMY);

  const initial = useMemo(() => fromDefinition(workflow.definition), [workflow.definition]);
  const [nodes, setNodes, onNodesChange] = useNodesState<StudioNode>(initial.nodes);
  const [edges, setEdges, onEdgesChange] = useEdgesState<StudioEdge>(initial.edges);
  const [meta, setMeta] = useState<WorkflowMeta>({
    name: workflow.name,
    description: workflow.description,
    cron: workflow.cron ?? "",
    subscribed_events: workflow.subscribed_events,
    input_type_id: workflow.input_type_id ?? null,
    folder_id: workflow.folder_id ?? null,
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
  // Types open in the docked pane (breadcrumbs). It shares the right side with the inspector:
  // side by side on wide screens, as tabs on narrow ones.
  const [typeStack, setTypeStack] = useState<DockedTypeEntry[]>([]);
  const [typeDirty, setTypeDirty] = useState(false);
  const [narrowTab, setNarrowTab] = useState<"node" | "type">("node");
  const canvas = useRef<HTMLDivElement>(null);
  const typePane = useRef<HTMLElement>(null);
  const nodePane = useRef<HTMLElement>(null);
  const showNode = useCallback(() => {
    setInspectorOpen(true);
    setNarrowTab("node");
  }, []);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [typesDrawerOpen, setTypesDrawerOpen] = useState(false);
  const [runOpen, setRunOpen] = useState(false);
  const [debugOpen, setDebugOpen] = useState(false);
  const [debugJobId, setDebugJobId] = useState<string | null>(null);
  const [breakpoints, setBreakpoints] = useState<Set<string>>(() => loadBreakpoints(workflow.id));
  const [saving, setSaving] = useState(false);
  const [picker, setPicker] = useState<PendingNodePicker | null>(null);

  const toggleBreakpoint = useCallback(
    (nodeId: string) => {
      setBreakpoints((prev) => {
        const next = new Set(prev);
        if (next.has(nodeId)) next.delete(nodeId);
        else next.add(nodeId);
        saveBreakpoints(workflow.id, next);
        return next;
      });
    },
    [workflow.id],
  );

  const debugQuery = useQuery<DebugJob>({
    queryKey: ["debug", "job", debugJobId],
    queryFn: () => call(api.GET("/api/v1/debug/jobs/{id}", { params: { path: { id: debugJobId! } } })),
    enabled: !!debugJobId,
    retry: (count, err) => !(err instanceof ApiError && err.status === 404) && count < 2,
    refetchInterval: (q) => {
      const st = q.state.data?.status;
      return st === "ready" || st === "running" ? 750 : false;
    },
  });
  const debugGone = debugQuery.error instanceof ApiError && debugQuery.error.status === 404;
  const debugJob = debugJobId && !debugGone ? (debugQuery.data ?? null) : null;

  const catalogMap = useMemo(() => new Map(catalog.map((c) => [c.key, c])), [catalog]);

  const currentDefinition = useMemo(() => toDefinition(nodes, edges, entryNodeId), [nodes, edges, entryNodeId]);
  const draft: WorkflowInput = useMemo(
    () => ({
      name: meta.name,
      description: meta.description,
      status: status === "invalid" ? "inactive" : status,
      cron: meta.cron.trim() || null,
      subscribed_events: meta.subscribed_events,
      input_type_id: meta.input_type_id ?? null,
      folder_id: meta.folder_id ?? null,
      definition: currentDefinition,
    }),
    [meta, status, currentDefinition],
  );
  const draftJson = useMemo(() => JSON.stringify(draft), [draft]);
  const [savedJson, setSavedJson] = useState(draftJson);
  const dirty = draftJson !== savedJson;

  // The workflow list can move or (de)activate a workflow that is open here: follow it, so that
  // the next save does not undo that. A change not saved yet wins.
  const [synced, setSynced] = useState(workflow);
  if (workflow !== synced) {
    setSynced(workflow);
    const saved = JSON.parse(savedJson) as WorkflowInput;
    const folderId = workflow.folder_id ?? null;
    const savedStatus = workflow.status === "invalid" ? "inactive" : workflow.status;
    if (draft.folder_id === saved.folder_id) setMeta((m) => ({ ...m, folder_id: folderId }));
    if (draft.status === saved.status) setStatus(workflow.status);
    setSavedJson(JSON.stringify({ ...saved, folder_id: folderId, status: savedStatus }));
  }

  useEffect(() => onTitleChange(meta.name), [meta.name, onTitleChange]);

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
  // Types this workflow refers to, pinned on top of the Types drawer.
  const usedTypeIds = useMemo(() => {
    const ids = new Set<string>();
    if (meta.input_type_id) ids.add(meta.input_type_id);
    for (const n of nodes) {
      if (n.data.output_type_id) ids.add(n.data.output_type_id);
      const geminiType = n.data.node_key === "gemini" ? n.data.input.output_type_id : undefined;
      if (typeof geminiType === "string" && geminiType) ids.add(geminiType);
      if (n.data.node_key === "gemini_decision" && isObject(n.data.input.questions)) {
        for (const q of Object.values(n.data.input.questions)) {
          if (isObject(q) && typeof q.enum_type_id === "string" && q.enum_type_id) ids.add(q.enum_type_id);
        }
      }
    }
    return ids;
  }, [meta.input_type_id, nodes]);
  const debugOverlay = useMemo(() => buildDebugOverlay(debugJob, nodes), [debugJob, nodes]);
  const debugResults = useMemo(() => (debugJob ? asResults(debugJob.results) : undefined), [debugJob]);
  const typesById = useTypesById(workflow.id);
  const typeFoldersById = useTypeFoldersById();

  const openType = typeStack[typeStack.length - 1];
  const openTypeEditor = useCallback(
    (entry: DockedTypeEntry): boolean => {
      const alreadyOpen = entry.mode === "edit" && openType?.mode === "edit" && openType.typeId === entry.typeId;
      if (!alreadyOpen) {
        if (!confirmDiscardType(typeDirty)) return false;
        setTypeDirty(false);
        setTypeStack([entry]);
        if (wide && !roomy) setPaletteWide(false);
      }
      setInspectorOpen(true);
      setNarrowTab("type");
      return true;
    },
    [openType, typeDirty, wide, roomy],
  );
  const openTypeLabel = () => {
    if (openType?.mode !== "edit") return "New type";
    const t = typesById.get(openType.typeId);
    return t ? typeQualifiedName(t, typeFoldersById) : "Deleted type";
  };

  /** The type the selected node is bound to: its output, or a decision's first enum. */
  const selectedTypeId = (): string | undefined => {
    if (!selected) return undefined;
    const { output_type_id, input } = selected.data;
    const questions = selected.data.node_key === "gemini_decision" && isObject(input.questions) ? Object.values(input.questions) : [];
    return [output_type_id, input.output_type_id, ...questions.map((q) => (isObject(q) ? q.enum_type_id : null))].find(
      (id): id is string => typeof id === "string" && typesById.has(id),
    );
  };

  /** Alt+T: opens the selected node's type, or goes back and forth between it and the node. */
  const toggleTypePane = () => {
    if (typeStack.length === 0) {
      const typeId = selectedTypeId();
      if (typeId) openTypeEditor({ mode: "edit", typeId });
    } else if (!wide) {
      setNarrowTab((tab) => (inspectorOpen && tab === "type" ? "node" : "type"));
      setInspectorOpen(true);
    } else {
      const leavingType = !!typePane.current?.contains(document.activeElement);
      if (leavingType && !inspectorOpen) {
        setInspectorOpen(true);
        requestAnimationFrame(() => nodePane.current?.querySelector<HTMLElement>(FOCUSABLE)?.focus());
      } else {
        const target = leavingType ? nodePane.current : typePane.current;
        target?.querySelector<HTMLElement>(FOCUSABLE)?.focus();
      }
    }
  };

  const workflowsById = useWorkflowsById();
  const studio = useMemo(
    () => ({
      catalog: catalogMap,
      issuesByNode,
      overlay: debugOverlay,
      breakpoints,
      onToggleBreakpoint: toggleBreakpoint,
      debugResults,
      typesById,
      workflowsById,
      onOpenTypeEditor: openTypeEditor,
    }),
    [catalogMap, issuesByNode, debugOverlay, breakpoints, toggleBreakpoint, debugResults, typesById, workflowsById, openTypeEditor],
  );

  // ---------------------------------------------------------------- graph edits

  /** One edge per branch: a new connection replaces the branch's previous target. */
  const connectBranch = useCallback(
    (source: string, handle: string, target: string) =>
      setEdges((es) => [
        ...es.filter((e) => !(e.source === source && e.sourceHandle === handle)),
        makeEdge(source, handle, target),
      ]),
    [setEdges],
  );

  const onConnect = useCallback(
    (c: Connection) => {
      if (c.sourceHandle) connectBranch(c.source, c.sourceHandle, c.target);
    },
    [connectBranch],
  );

  /** Dropping a branch on the empty canvas offers the node to connect it to. */
  const onConnectEnd: OnConnectEnd = useCallback(
    (event, state) => {
      const source = state.fromNode?.id;
      const handle = state.fromHandle?.id;
      if (state.isValid || state.toHandle || state.fromHandle?.type !== "source" || !source || !handle) return;
      const point = "changedTouches" in event ? event.changedTouches[0] : event;
      if (!point) return;
      const anchor = { x: point.clientX, y: point.clientY };
      // Not on a node (a missed handle), a control, or outside the canvas.
      const under = document.elementFromPoint(anchor.x, anchor.y);
      if (!under?.closest(".react-flow") || under.closest(".react-flow__node, .react-flow__panel")) return;
      const p = flow.screenToFlowPosition(anchor);
      // The new node's input handle (22px down its left side) lands on the drop point.
      setPicker({ anchor, position: { x: p.x, y: p.y - 22 }, connection: { source, handle } });
    },
    [flow],
  );

  const isValidConnection = useCallback(
    (c: Connection | StudioEdge) =>
      !!c.source && !!c.target && c.source !== c.target && !wouldCreateCycle(edges, c.source, c.target),
    [edges],
  );

  const addNode = useCallback(
    (key: string, position?: Point, from?: PendingConnection) => {
      const id = uniqueNodeId(key, takenIds);
      let pos = position;
      if (!pos) {
        const pane = canvas.current?.getBoundingClientRect();
        const center = pane ? { x: pane.left + pane.width / 2, y: pane.top + pane.height / 2 } : { x: 400, y: 300 };
        pos = flow.screenToFlowPosition(center);
        pos = { x: pos.x - 115 + (takenIds.size % 5) * 16, y: pos.y - 40 + (takenIds.size % 5) * 16 };
      }
      setNodes((ns) => [
        ...ns.map((n) => (n.selected ? { ...n, selected: false } : n)),
        { id, type: "caviar", position: pos, selected: true, data: { node_key: key, input: {} } },
      ]);
      if (from) connectBranch(from.source, from.handle, id);
      showNode();
    },
    [flow, setNodes, connectBranch, takenIds, showNode],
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
    setBreakpoints((prev) => {
      if (!prev.has(from)) return prev;
      const next = new Set(prev);
      next.delete(from);
      next.add(to);
      saveBreakpoints(workflow.id, next);
      return next;
    });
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
    setBreakpoints((prev) => {
      if (!prev.has(id)) return prev;
      const next = new Set(prev);
      next.delete(id);
      saveBreakpoints(workflow.id, next);
      return next;
    });
  };

  const focusNode = (id: string) => {
    const node = nodes.find((n) => n.id === id);
    if (!node) return;
    setNodes((ns) => ns.map((n) => ({ ...n, selected: n.id === id })));
    showNode();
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
      onSaved(saved);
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
    if (!isActive) return;
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void save();
    }
    const key = e.key.toLowerCase();
    const modalOpen = !!document.querySelector("[aria-modal='true']");
    if (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && (key === "t" || e.code === "KeyT") && !modalOpen) {
      e.preventDefault();
      toggleTypePane();
      return;
    }
    const command = (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && key === "k";
    const quickAdd = e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey && key === "a";
    if ((command || quickAdd) && !isEditable(e.target) && !modalOpen) {
      e.preventDefault();
      setPicker({ anchor: null });
    }
  });
  useEffect(() => {
    const handler = (e: KeyboardEvent) => onKeyDown(e);
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);

  const unsaved = dirty || typeDirty;
  useEffect(() => onDirtyChange(unsaved), [unsaved, onDirtyChange]);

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

  const active = status === "active";
  const canActivate = issues.length === 0;
  const runBlocked = dirty ? "Save your changes first" : !active ? "Activate the workflow to run it" : null;
  const debugBlocked = issues.length > 0 ? "Fix validation issues to debug" : null;

  const typeOpen = typeStack.length > 0;
  const nodeShown = inspectorOpen && (!!selected || wide || typeOpen);

  const overlayPane = "max-[1279px]:absolute max-[1279px]:inset-y-0 max-[1279px]:z-20 max-[1279px]:shadow-2xl";

  return (
    <StudioContext.Provider value={studio}>
      <div className="flex min-h-0 flex-1 flex-col">
        {/* Toolbar */}
        <header className="flex h-12 shrink-0 items-center gap-2 border-b border-subtle bg-surface px-3">
          <input
            className={inputCls("h-8 w-64 min-w-24 shrink border-transparent bg-transparent font-semibold hover:border-strong focus:bg-canvas")}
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
            <Button size="sm" icon={Braces} onClick={() => setTypesDrawerOpen((o) => !o)} title="Complex Types">
              <span className={LABEL}>Types</span>
            </Button>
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
              variant="secondary"
              icon={Bug}
              disabled={!!debugBlocked}
              title={debugBlocked ?? "Debug current draft with breakpoints (no history)"}
              onClick={() => setDebugOpen(true)}
              aria-label="Debug"
            >
              <span className={LABEL}>Debug</span>
              {breakpoints.size > 0 && (
                <span className="rounded-full bg-accent-red/20 px-1.5 font-mono text-[10px] text-accent-red">
                  {breakpoints.size}
                </span>
              )}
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

          <div ref={canvas} className="relative min-w-0 flex-1" onDragOver={(e) => e.preventDefault()} onDrop={onDrop}>
            <ReactFlow<StudioNode, StudioEdge>
              id={workflow.id}
              nodes={nodes}
              edges={edges}
              nodeTypes={NODE_TYPES}
              onNodesChange={onNodesChange}
              onEdgesChange={onEdgesChange}
              onConnect={onConnect}
              onConnectEnd={onConnectEnd}
              isValidConnection={isValidConnection}
              onNodeClick={showNode}
              // Listened to on the whole document: a hidden tab must not delete its selection.
              deleteKeyCode={isActive ? DELETE_KEYS : null}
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

          {/* One tree for both layouts, so resizing or switching tabs keeps unsaved type edits. */}
          {(typeOpen || nodeShown) && (
            <div
              className={
                wide
                  ? "flex shrink-0"
                  : `absolute inset-y-0 right-0 z-20 flex w-[400px] flex-col border-l border-subtle bg-surface shadow-2xl ${inspectorOpen ? "" : "hidden"}`
              }
            >
              {!wide && typeOpen && (
                <div role="tablist" aria-label="Right panel" className="flex h-9 shrink-0 border-b border-subtle bg-chrome">
                  <PaneTab active={narrowTab === "node"} onClick={() => setNarrowTab("node")} kind="Node" label={selected?.data.label || selected?.id} />
                  <PaneTab active={narrowTab === "type"} onClick={() => setNarrowTab("type")} kind="Type" label={openTypeLabel()} dirty={typeDirty} />
                </div>
              )}
              {typeOpen && (
                <DockedTypePane
                  ref={typePane}
                  workflowId={workflow.id}
                  stack={typeStack}
                  dirty={typeDirty}
                  onDirtyChange={setTypeDirty}
                  onStack={setTypeStack}
                  className={wide ? "w-[420px] shrink-0 border-l border-subtle" : narrowTab === "type" ? "flex-1" : "hidden"}
                />
              )}
              {nodeShown && (
                <aside
                  ref={nodePane}
                  aria-label="Node inspector"
                  className={`overflow-auto bg-surface ${
                    wide ? "w-[400px] shrink-0 border-l border-subtle" : typeOpen && narrowTab === "type" ? "hidden" : "min-h-0 flex-1"
                  }`}
                >
                    {selected ? (
                      <NodeInspector
                        key={selected.id}
                        workflowId={workflow.id}
                        node={selected}
                        entry={catalogMap.get(selected.data.node_key)}
                        issues={issuesByNode.get(selected.id) ?? []}
                        takenIds={takenIds}
                        scope={{
                          nodeId: selected.id,
                          nodes,
                          edges,
                          subscribedEvents: meta.subscribed_events,
                          events,
                          inputTypeId: meta.input_type_id,
                        }}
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
                          Drop a branch on the empty canvas to add and connect a node, or press <kbd className="font-mono">Shift+A</kbd> /{" "}
                          <kbd className="font-mono">Ctrl+K</kbd> to add one.
                        </p>
                        <p>
                          Inputs accept templates such as <code className="font-mono">{"{{$input.amount}}"}</code> or{" "}
                          <code className="font-mono">{"{{node_id.field}}"}</code>.
                        </p>
                        <div className="mt-1 flex flex-wrap gap-3 text-[12px]">
                          <a
                            href="https://github.com/Davidblkx/caviar/blob/main/docs/nodes/README.md"
                            target="_blank"
                            rel="noopener noreferrer"
                            className="text-accent-blue hover:underline"
                          >
                            Node reference ↗
                          </a>
                          <a
                            href="https://github.com/Davidblkx/caviar/blob/main/docs/templates-and-expressions.md"
                            target="_blank"
                            rel="noopener noreferrer"
                            className="text-accent-blue hover:underline"
                          >
                            Templates & expressions ↗
                          </a>
                        </div>
                      </div>
                    )}
                </aside>
              )}
            </div>
          )}
        </div>

        {debugJob && (
          <DebugPanel
            debugJob={debugJob}
            definition={currentDefinition}
            breakpoints={breakpoints}
            selectedNodeId={selected?.id ?? null}
            onFocusNode={focusNode}
            onStopped={() => setDebugJobId(null)}
          />
        )}
      </div>

      {/* Going back in the browser can leave a tab with one of these open: they must not cover another. */}
      {isActive && (
        <>
          {picker && (
            <NodePickerPopover
              catalog={catalog}
              anchor={picker.anchor}
              excludeStart={!!picker.connection}
              contextLabel={picker.connection ? `Connect from ${picker.connection.source} · ${picker.connection.handle}` : "Add node to canvas"}
              onSelect={(key) => {
                addNode(key, picker.position, picker.connection);
                setPicker(null);
              }}
              onClose={() => setPicker(null)}
            />
          )}
          {typesDrawerOpen && <StudioTypesDrawer workflowId={workflow.id} usedTypeIds={usedTypeIds} onOpenTypeEditor={openTypeEditor} onClose={() => setTypesDrawerOpen(false)} />}
          {settingsOpen && (
            <WorkflowSettingsModal workflowId={workflow.id} meta={meta} events={events} onApply={setMeta} onClose={() => setSettingsOpen(false)} />
          )}
          {runOpen && <ManualRunModal workflowId={workflow.id} workflowName={meta.name} inputTypeId={meta.input_type_id} onClose={() => setRunOpen(false)} />}
          {debugOpen && (
            <DebugRunModal
              workflowId={workflow.id}
              workflowName={meta.name}
              inputTypeId={meta.input_type_id}
              definition={currentDefinition}
              breakpoints={breakpoints}
              onStarted={(job) => {
                queryClient.setQueryData(["debug", "job", job.id], job);
                setDebugJobId(job.id);
              }}
              onClose={() => setDebugOpen(false)}
            />
          )}
        </>
      )}
    </StudioContext.Provider>
  );
}

/** `Node` or `Type`, above the right panel on narrow screens. */
function PaneTab({
  active,
  onClick,
  kind,
  label,
  dirty,
}: {
  active: boolean;
  onClick: () => void;
  kind: string;
  label?: string;
  dirty?: boolean;
}) {
  return (
    <button
      type="button"
      role="tab"
      aria-selected={active}
      onClick={onClick}
      title="Switch (Alt+T)"
      className={`flex min-w-0 flex-1 items-center justify-center gap-1.5 border-b-2 px-3 text-[12px] ${
        active ? "border-accent-blue text-bright" : "border-transparent text-muted hover:text-bright"
      }`}
    >
      <span className="font-medium">{kind}</span>
      {label && <span className="truncate font-mono text-[11px] text-muted">{label}</span>}
      {dirty && <span className="size-1.5 shrink-0 rounded-full bg-accent-amber" aria-label="unsaved changes" />}
    </button>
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
