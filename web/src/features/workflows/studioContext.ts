import { createContext, useContext } from "react";
import type { CustomType, NodeCatalogEntry, NodeCategory, NodeResults, ValidationIssue } from "../../api/types.ts";
import { GitBranch, Package, Plug, UserCheck, Wallet, type LucideIcon } from "lucide-react";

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
};

export const CATEGORY_ORDER: NodeCategory[] = ["flow", "human", "io_external", "finance", "packages"];
