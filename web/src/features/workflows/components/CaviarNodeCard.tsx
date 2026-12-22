import { memo } from "react";
import { Handle, Position, type NodeProps } from "@xyflow/react";
import { AlertTriangle, CornerDownRight, ExternalLink, HelpCircle } from "lucide-react";
import { Link } from "react-router-dom";
import { CATEGORY_META, useStudio, type NodeOverlay } from "../studioContext.ts";
import { INPUT_HANDLE, ON_ERROR, branchesFor, type StudioNode } from "../graphUtils.ts";

const OVERLAY_RING: Record<NodeOverlay["state"], string> = {
  completed: "ring-2 ring-accent-green",
  running: "ring-2 ring-accent-blue animate-pulse",
  waiting: "ring-2 ring-accent-amber",
  paused: "ring-2 ring-accent-amber shadow-[0_0_0_4px_rgba(245,158,11,0.2)]",
  failed: "ring-2 ring-accent-red",
  unreached: "opacity-45",
};

const OVERLAY_TEXT: Record<NodeOverlay["state"], string> = {
  completed: "text-accent-green",
  running: "text-accent-blue",
  waiting: "text-accent-amber",
  paused: "text-accent-amber font-semibold",
  failed: "text-accent-red",
  unreached: "text-muted",
};

/** A workflow node: one input on the left, one labeled output per branch on the right. */
function CaviarNodeCard({ id, data, selected }: NodeProps<StudioNode>) {
  const { catalog, issuesByNode, readOnly, overlay, breakpoints, onToggleBreakpoint } = useStudio();
  const entry = catalog.get(data.node_key);
  const meta = entry ? CATEGORY_META[entry.category] : null;
  const Icon = meta?.icon ?? HelpCircle;
  const color = meta?.color ?? "var(--accent-red)";
  const branches = branchesFor(entry, data.input);
  const issues = issuesByNode.get(id) ?? [];
  const state = overlay?.get(id);
  const isEntry = data.node_key === "start";
  const hasBreakpoint = breakpoints?.has(id) ?? false;

  return (
    <div
      className={`group w-[230px] rounded-md border bg-surface text-[12px] shadow-md transition-shadow ${
        selected ? "border-accent-blue shadow-lg" : issues.length ? "border-accent-red/70" : "border-strong"
      } ${state ? OVERLAY_RING[state.state] : ""}`}
      style={{ borderTopColor: color, borderTopWidth: 3 }}
    >
      {!isEntry && (
        <Handle
          type="target"
          id={INPUT_HANDLE}
          position={Position.Left}
          isConnectable={!readOnly}
          className="caviar-handle"
          style={{ top: 22 }}
        />
      )}
      <div className="flex items-center gap-1.5 px-2.5 pt-2 pb-1.5">
        {!readOnly && onToggleBreakpoint && (
          <button
            type="button"
            className="nodrag nopan flex size-4 shrink-0 items-center justify-center rounded-full hover:bg-hover"
            title={hasBreakpoint ? "Remove breakpoint (pauses after this node in Debug runs)" : "Set breakpoint (pause after this node in Debug runs)"}
            aria-label={hasBreakpoint ? `Remove breakpoint on ${id}` : `Set breakpoint on ${id}`}
            aria-pressed={hasBreakpoint}
            onMouseDown={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation();
              onToggleBreakpoint(id);
            }}
          >
            <span
              className={`size-2.5 rounded-full transition-all ${
                hasBreakpoint
                  ? "bg-accent-red ring-2 ring-accent-red/30"
                  : "border border-muted/50 opacity-30 group-hover:opacity-100 hover:border-accent-red hover:bg-accent-red/40"
              }`}
            />
          </button>
        )}
        <Icon className="size-3.5 shrink-0" style={{ color }} aria-hidden />
        <span className="min-w-0 flex-1 truncate font-semibold text-bright">
          {data.label || entry?.name || data.node_key}
        </span>
        {issues.length > 0 && (
          <span
            className="flex items-center gap-0.5 text-accent-red"
            title={issues.map((i) => i.message).join("\n")}
          >
            <AlertTriangle className="size-3.5" aria-hidden />
            <span className="font-mono text-[10px]">{issues.length}</span>
          </span>
        )}
      </div>
      <div className="flex items-center justify-between gap-2 px-3 pb-2">
        <span className="truncate font-mono text-[10px] text-muted">{id}</span>
        {state?.label ? (
          <span className={`shrink-0 font-mono text-[10px] ${OVERLAY_TEXT[state.state]}`}>{state.label}</span>
        ) : (
          !entry && <span className="text-[10px] text-accent-red">unknown node</span>
        )}
      </div>
      {(data.node_key === "invoke_workflow" || data.node_key === "for_each") && <SubWorkflowStrip workflowId={data.input.workflow_id} />}
      {(branches.length > 0 || !isEntry) && (
        <div className="flex flex-col border-t border-subtle py-1">
          {branches.map((b) => (
            <BranchRow key={b.key} handle={b.key} label={b.label} readOnly={readOnly} />
          ))}
          <BranchRow handle={ON_ERROR} label="on error" readOnly={readOnly} muted />
        </div>
      )}
    </div>
  );
}

/** The workflow an `invoke_workflow` / `for_each` node runs, with a link to open it. */
function SubWorkflowStrip({ workflowId }: { workflowId: unknown }) {
  const { workflowsById } = useStudio();
  const targetId = typeof workflowId === "string" ? workflowId.trim() : "";
  const target = workflowsById?.get(targetId);
  return (
    <div className="mx-2.5 mb-2 flex items-center gap-1.5 rounded border border-subtle/80 bg-canvas/70 px-2 py-1 text-[11px]">
      <CornerDownRight className="size-3 shrink-0 text-muted" aria-hidden />
      {!targetId ? (
        <span className="min-w-0 flex-1 truncate text-muted italic">No workflow selected</span>
      ) : targetId.includes("{{") ? (
        <span className="min-w-0 flex-1 truncate font-mono text-[10px] text-primary" title={targetId}>
          {targetId}
        </span>
      ) : target ? (
        <>
          <span className="min-w-0 flex-1 truncate font-medium text-primary" title={target.name}>
            {target.name}
          </span>
          <Link
            to={`/workflows/${target.id}`}
            className="nodrag nopan flex size-4 shrink-0 items-center justify-center rounded text-muted hover:bg-hover hover:text-accent-blue"
            title={`Open ${target.name}`}
            aria-label={`Open workflow ${target.name}`}
            onMouseDown={(e) => e.stopPropagation()}
            onClick={(e) => e.stopPropagation()}
          >
            <ExternalLink className="size-3" aria-hidden />
          </Link>
        </>
      ) : workflowsById ? (
        <span className="min-w-0 flex-1 truncate text-accent-red" title={`Missing workflow: ${targetId}`}>
          Deleted workflow
        </span>
      ) : (
        <span className="min-w-0 flex-1 truncate font-mono text-[10px] text-muted">…</span>
      )}
    </div>
  );
}

function BranchRow({ handle, label, readOnly, muted }: { handle: string; label: string; readOnly?: boolean; muted?: boolean }) {
  return (
    <div className={`relative flex h-6 items-center justify-end pr-3 pl-3 ${muted ? "text-accent-red/70" : "text-primary"}`}>
      <span className="truncate text-[11px]" title={handle}>
        {label}
      </span>
      <Handle
        type="source"
        id={handle}
        position={Position.Right}
        isConnectable={!readOnly}
        className={muted ? "caviar-handle caviar-handle-error" : "caviar-handle"}
      />
    </div>
  );
}

export default memo(CaviarNodeCard);
