import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import {
  Background,
  BackgroundVariant,
  Controls,
  ReactFlow,
  ReactFlowProvider,
  useNodesInitialized,
  useReactFlow,
  type Dimensions,
  type NodeTypes,
  type OnNodesChange,
} from "@xyflow/react";
import "../workflows/flow.css";
import type {
  NodeCatalogEntry,
  NodeResults,
  TraceEntry,
  WorkflowDefinition,
} from "../../api/types.ts";
import { useWorkflowsById } from "../../api/queries.ts";
import CaviarNodeCard from "../workflows/components/CaviarNodeCard.tsx";
import { StudioContext, type NodeOverlay } from "../workflows/studioContext.ts";
import {
  fromDefinition,
  isObject,
  type StudioEdge,
  type StudioNode,
} from "../workflows/graphUtils.ts";
import { formatDuration } from "../../lib/format.ts";
import { EmptyState } from "../../components/ui.tsx";

const NODE_TYPES: NodeTypes = { caviar: CaviarNodeCard };
const FIT = { maxZoom: 1, padding: "48px" } as const;

/** Keep the whole graph in view while the pane settles or is resized. */
function FitOnResize({ target }: { target: RefObject<HTMLDivElement | null> }) {
  const { fitView } = useReactFlow();
  const measured = useNodesInitialized();
  useEffect(() => {
    const el = target.current;
    if (!el || !measured) return;
    let frame = 0;
    const observer = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      // Zero while the details panel covers the canvas: nothing to fit into.
      if (el.clientHeight === 0) return;
      // On the next frame React Flow knows the new size too.
      frame = requestAnimationFrame(() => void fitView(FIT));
    });
    observer.observe(el);
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [target, fitView, measured]);
  return null;
}

/** How far each node got, from the job's trace and its current position. */
export function traceOverlay(
  trace: TraceEntry[],
  live: { status: string; currentNodeId: string } | null,
): Map<string, NodeOverlay> {
  const map = new Map<string, NodeOverlay>();
  for (const step of trace) {
    const label = formatDuration(step.duration_ms);
    switch (step.outcome) {
      case "next":
      case "complete":
        map.set(step.node_id, { state: "completed", label });
        break;
      case "wait_user":
        map.set(step.node_id, { state: "waiting", label: "waiting for you" });
        break;
      case "wait_until":
        map.set(step.node_id, { state: "waiting", label: "sleeping" });
        break;
      case "waiting_children":
        map.set(step.node_id, { state: "waiting", label: "waiting for sub-jobs" });
        break;
      case "retry":
        map.set(step.node_id, {
          state: "waiting",
          label: `retry #${step.attempt + 1}`,
        });
        break;
      case "fail":
        map.set(step.node_id, { state: "failed", label });
        break;
    }
  }
  if (live?.status === "running")
    map.set(live.currentNodeId, { state: "running", label: "running" });
  if (live?.status === "ready" && !map.has(live.currentNodeId))
    map.set(live.currentNodeId, { state: "running", label: "queued" });
  return map;
}

export function asDefinition(value: unknown): WorkflowDefinition | null {
  return isObject(value) &&
    isObject(value.nodes) &&
    Object.keys(value.nodes).length > 0
    ? (value as WorkflowDefinition)
    : null;
}

/** Read-only canvas of the graph a job ran, colored by execution state. */
export default function TraceCanvas({
  snapshot,
  trace,
  results,
  live,
  catalog,
  selected,
  onSelect,
}: {
  snapshot: WorkflowDefinition;
  trace: TraceEntry[];
  results: NodeResults;
  live: { status: string; currentNodeId: string } | null;
  catalog: NodeCatalogEntry[];
  selected: string | null;
  onSelect: (id: string) => void;
}) {
  const graph = useMemo(() => fromDefinition(snapshot), [snapshot]);
  const overlay = useMemo(() => {
    const map = traceOverlay(trace, live);
    for (const n of graph.nodes)
      if (!map.has(n.id)) map.set(n.id, { state: "unreached" });
    return map;
  }, [trace, live, graph.nodes]);
  // React Flow only refits a controlled graph whose nodes carry their measured size.
  const [sizes, setSizes] = useState<ReadonlyMap<string, Dimensions>>(new Map());
  const onNodesChange: OnNodesChange<StudioNode> = (changes) => {
    const measured = graph.nodes.flatMap(({ id }) =>
      changes
        .getForNode(id)
        .flatMap((c) =>
          c.type === "dimensions" && c.dimensions
            ? [[id, c.dimensions] as const]
            : [],
        ),
    );
    if (measured.length) setSizes((prev) => new Map([...prev, ...measured]));
  };
  const nodes: StudioNode[] = useMemo(
    () =>
      graph.nodes.map((n) => ({
        ...n,
        measured: sizes.get(n.id),
        selected: n.id === selected,
        draggable: false,
      })),
    [graph.nodes, selected, sizes],
  );
  // Highlight the branches the job took.
  const edges: StudioEdge[] = useMemo(
    () =>
      graph.edges.map((e) => {
        const taken =
          results[e.source]?.branch === e.sourceHandle &&
          overlay.get(e.target)?.state !== "unreached";
        return taken
          ? {
              ...e,
              animated: live?.status === "running",
              style: { stroke: "var(--accent-green)", strokeWidth: 2 },
            }
          : e;
      }),
    [graph.edges, results, overlay, live],
  );
  const workflowsById = useWorkflowsById();
  const ctx = useMemo(
    () => ({
      catalog: new Map(catalog.map((c) => [c.key, c])),
      issuesByNode: new Map(),
      readOnly: true,
      overlay,
      workflowsById,
    }),
    [catalog, overlay, workflowsById],
  );
  const wrapper = useRef<HTMLDivElement>(null);
  if (graph.nodes.length === 0)
    return <EmptyState>This job has no workflow snapshot.</EmptyState>;
  return (
    <StudioContext.Provider value={ctx}>
      <ReactFlowProvider>
        <div ref={wrapper} className="absolute inset-0">
          <ReactFlow<StudioNode, StudioEdge>
            nodes={nodes}
            edges={edges}
            nodeTypes={NODE_TYPES}
            onNodesChange={onNodesChange}
            nodesDraggable={false}
            nodesConnectable={false}
            onNodeClick={(_, node) => onSelect(node.id)}
            fitView
            fitViewOptions={FIT}
            minZoom={0.2}
            proOptions={{ hideAttribution: true }}
          >
            <Background variant={BackgroundVariant.Dots} gap={18} size={1.2} />
            <Controls position="bottom-left" showInteractive={false} />
            <FitOnResize target={wrapper} />
          </ReactFlow>
        </div>
      </ReactFlowProvider>
    </StudioContext.Provider>
  );
}
