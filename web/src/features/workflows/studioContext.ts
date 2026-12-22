import { createContext, useContext } from "react";
import type { CustomType, CustomTypeKind, NodeCatalogEntry, NodeCategory, NodeResults, ValidationIssue, WorkflowSummary } from "../../api/types.ts";
import { GitBranch, Package, Plug, Ticket, UserCheck, Wallet, type LucideIcon } from "lucide-react";

/** A type open in Studio's docked pane: an existing one, or a new one being written. */
export type DockedTypeEntry =
  | { mode: "edit"; typeId: string }
  | {
      mode: "new";
      defaultKind?: CustomTypeKind;
      lockKind?: boolean;
      /** Runs once the type exists (e.g. to select it in the picker that asked for it). */
      onCreated?: (type: CustomType) => void;
    };

export interface StudioContextValue {
  catalog: Map<string, NodeCatalogEntry>;
  issuesByNode: Map<string, ValidationIssue[]>;
  /** Read-only canvas (job traces): no handles to drag, no editing. */
  readOnly?: boolean;
  /** Per-node overlay for job traces or active Studio debug sessions. */
  overlay?: Map<string, NodeOverlay>;
  /** Client-only breakpoint node IDs for Studio debugging. */
  breakpoints?: Set<string>;
  /** Toggle a breakpoint on a node card. */
  onToggleBreakpoint?: (nodeId: string) => void;
  /** Observed runtime node outputs from an active Studio debug session. */
  debugResults?: NodeResults;
  /** Global Complex Types by id, for typed outputs and `$input` hints. */
  typesById?: Map<string, CustomType>;
  /** Workflows by id once loaded, for the target shown on `invoke_workflow` / `for_each` cards. */
  workflowsById?: Map<string, WorkflowSummary>;
  /** Opens a type in Studio's non-modal docked pane. Returns false if the user cancelled. */
  onOpenTypeEditor?: (entry: DockedTypeEntry) => boolean | void;
}

export interface NodeOverlay {
  state: "completed" | "running" | "waiting" | "paused" | "failed" | "unreached";
  label?: string;
}

export const StudioContext = createContext<StudioContextValue>({
  catalog: new Map(),
  issuesByNode: new Map(),
});

export function useStudio(): StudioContextValue {
  return useContext(StudioContext);
}

export const CATEGORY_META: Record<NodeCategory, { label: string; icon: LucideIcon; color: string }> = {
  flow: { label: "Flow", icon: GitBranch, color: "var(--accent-blue)" },
  human: { label: "Human", icon: UserCheck, color: "var(--accent-amber)" },
  io_external: { label: "IO & External", icon: Plug, color: "var(--accent-cyan)" },
  finance: { label: "Finance", icon: Wallet, color: "var(--accent-green)" },
  packages: { label: "Packages", icon: Package, color: "var(--accent-purple)" },
  tickets: { label: "Events & Tickets", icon: Ticket, color: "var(--accent-amber)" },
};

export const CATEGORY_ORDER: NodeCategory[] = ["flow", "human", "io_external", "finance", "packages", "tickets"];

/** Nodes matching `query` (name, key, description or category), by category, then name. */
export function groupNodes(catalog: NodeCatalogEntry[], query: string): { category: NodeCategory; nodes: NodeCatalogEntry[] }[] {
  const q = query.trim().toLowerCase();
  return CATEGORY_ORDER.map((category) => ({
    category,
    nodes: catalog
      .filter((n) => n.category === category)
      .filter((n) => !q || `${n.name} ${n.key} ${n.description} ${CATEGORY_META[category].label}`.toLowerCase().includes(q))
      .sort((a, b) => a.name.localeCompare(b.name)),
  })).filter((g) => g.nodes.length > 0);
}
