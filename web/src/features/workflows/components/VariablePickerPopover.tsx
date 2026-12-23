import { useEffect, useMemo, useRef, useState } from "react";
import { Braces } from "lucide-react";
import type { EventCatalogEntry, NodeField } from "../../../api/types.ts";
import { inputClass } from "../../../components/ui.tsx";
import { useStudio } from "../studioContext.ts";
import { ancestorsOf, incoming, refFieldPath, typedBranchesFor, type StudioEdge, type StudioNode } from "../graphUtils.ts";
import { expandTypeFields } from "../../types/typeModel.ts";
import { useTypeFoldersById } from "../../types/typesApi.ts";
import { extractRuntimeVars } from "../debugUtils.ts";

interface Variable {
  expr: string;
  type: string;
  description: string;
  live?: boolean;
}

export interface VariableGroup {
  title: string;
  vars: Variable[];
}

export interface PickerScope {
  nodeId: string;
  nodes: StudioNode[];
  edges: StudioEdge[];
  subscribedEvents: string[];
  events: EventCatalogEntry[];
  /** The workflow's input type: its fields become `$input.…` hints. */
  inputTypeId?: string | null;
}

const NO_TYPES = new Map<string, never>();

function fieldsToVars(root: string, fields: NodeField[]): Variable[] {
  return fields.map((f) => ({ expr: refFieldPath(root, f.name), type: f.value_type, description: f.description }));
}

function mergeLiveVars(base: Variable[], root: string, value: unknown): Variable[] {
  const live = extractRuntimeVars(root, value);
  if (live.length === 0) return base;
  const byExpr = new Map(base.map((v) => [v.expr, v]));
  const extra: Variable[] = [];
  for (const item of live) {
    const existing = byExpr.get(item.expr);
    if (existing) {
      byExpr.set(item.expr, {
        ...existing,
        type: item.type,
        description: existing.description ? `${existing.description} — live: ${item.preview}` : `live: ${item.preview}`,
        live: true,
      });
    } else {
      extra.push({
        expr: item.expr,
        type: item.type,
        description: `Live value: ${item.preview}`,
        live: true,
      });
    }
  }
  return [...byExpr.values(), ...extra];
}

/** Everything a node's inputs can reference, grouped as in the template docs. */
export function useVariableGroups(scope: PickerScope): { groups: VariableGroup[]; hasLive: boolean } {
  const { catalog, debugResults, typesById = NO_TYPES } = useStudio();
  const foldersById = useTypeFoldersById();
  const { nodeId, nodes, edges, subscribedEvents, events, inputTypeId } = scope;
  return useMemo(() => {
    const byId = new Map(nodes.map((n) => [n.id, n]));
    const outputOf = (id: string, handle?: string): NodeField[] => {
      const n = byId.get(id);
      if (!n) return [];
      const branches = typedBranchesFor(catalog.get(n.data.node_key), n.data, typesById, foldersById);
      const picked = handle ? branches.filter((b) => b.key === handle) : branches;
      const seen = new Map<string, NodeField>();
      for (const b of picked) for (const f of b.output) if (!seen.has(f.name)) seen.set(f.name, f);
      return [...seen.values()];
    };

    const groups: VariableGroup[] = [];
    let hasLive = false;
    const prevFields = new Map<string, NodeField>();
    const incomingSources = incoming(nodeId, edges);
    for (const { source, handle } of incomingSources) {
      for (const f of outputOf(source, handle)) if (!prevFields.has(f.name)) prevFields.set(f.name, f);
    }
    let prevVars: Variable[] = [
      { expr: "$", type: "any", description: "The whole output of the node that ran just before" },
      ...fieldsToVars("$", [...prevFields.values()]),
    ];
    if (debugResults) {
      for (const { source } of incomingSources) {
        const res = debugResults[source];
        if (res !== undefined) {
          const merged = mergeLiveVars(prevVars, "$", res.value);
          if (merged.some((v) => v.live)) hasLive = true;
          prevVars = merged;
        }
      }
    }
    groups.push({
      title: "Previous node ($)",
      vars: prevVars,
    });

    const payload = new Map<string, NodeField>();
    if (inputTypeId) for (const f of expandTypeFields(inputTypeId, typesById, foldersById)) payload.set(f.name, f);
    for (const name of subscribedEvents) {
      const ev = events.find((e) => e.name === name);
      for (const f of ev?.payload_fields ?? []) if (!payload.has(f.name)) payload.set(f.name, f);
    }
    groups.push({
      title: "Trigger input ($input)",
      vars: [
        { expr: "$input", type: "map", description: "The job's trigger payload" },
        ...fieldsToVars("$input", [...payload.values()]),
        { expr: "$input.files", type: "array", description: "Files uploaded with a manual run" },
      ],
    });

    groups.push({
      title: "Job ($job)",
      vars: [
        { expr: "$job.id", type: "string", description: "This job's id" },
        { expr: "$job.workflow_id", type: "string", description: "The workflow's id" },
        { expr: "$job.correlation_id", type: "string", description: "Shared by jobs started from the same event chain" },
      ],
    });

    for (const id of ancestorsOf(nodeId, edges)) {
      const n = byId.get(id);
      if (!n) continue;
      let nodeVars: Variable[] = [
        { expr: id, type: "map", description: "The node's whole output" },
        ...fieldsToVars(id, outputOf(id)),
        { expr: `${id}.$branch`, type: "string", description: "The branch the node took" },
      ];
      const res = debugResults?.[id];
      if (res !== undefined) {
        nodeVars = mergeLiveVars(nodeVars, id, res.value);
        if (nodeVars.some((v) => v.live)) hasLive = true;
      }
      groups.push({
        title: `${n.data.label || catalog.get(n.data.node_key)?.name || n.data.node_key} (${id})`,
        vars: nodeVars,
      });
    }
    return { groups, hasLive };
  }, [catalog, debugResults, typesById, foldersById, nodeId, nodes, edges, subscribedEvents, events, inputTypeId]);
}

/** A "+ Var" button: picks a reference and hands back `{{ expr }}`. */
export default function VariablePickerPopover({
  scope,
  onInsert,
}: {
  scope: PickerScope;
  onInsert: (template: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const { groups, hasLive } = useVariableGroups(scope);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (root.current && !root.current.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", esc);
    };
  }, [open]);

  const q = query.trim().toLowerCase();
  const filtered = groups
    .map((g) => ({ ...g, vars: g.vars.filter((v) => !q || `${v.expr} ${v.description}`.toLowerCase().includes(q)) }))
    .filter((g) => g.vars.length > 0);

  return (
    <div ref={root} className="relative">
      <button
        type="button"
        // Keep the focused field's cursor position: do not steal focus on mouse down.
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => setOpen((o) => !o)}
        className="flex h-6 items-center gap-1 rounded border border-subtle px-1.5 text-[11px] text-accent-blue hover:bg-hover"
        aria-haspopup="listbox"
        aria-expanded={open}
      >
        <Braces className="size-3" aria-hidden /> Var
        {hasLive && <span className="size-1.5 rounded-full bg-accent-green" title="Includes live debug outputs" />}
      </button>
      {open && (
        <div className="absolute right-0 z-30 mt-1 flex max-h-80 w-80 flex-col rounded-md border border-strong bg-elevated shadow-2xl">
          <div className="border-b border-subtle p-2">
            <input
              autoFocus
              className={inputClass}
              placeholder="Filter variables"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          <div className="min-h-0 flex-1 overflow-auto py-1" role="listbox">
            {filtered.map((g) => (
              <div key={g.title} className="py-1">
                <div className="px-3 py-1 text-[10px] font-semibold tracking-wide text-muted uppercase">{g.title}</div>
                {g.vars.map((v) => (
                  <button
                    key={v.expr}
                    type="button"
                    role="option"
                    aria-selected={false}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => {
                      onInsert(`{{${v.expr}}}`);
                      setOpen(false);
                      setQuery("");
                    }}
                    className="flex w-full items-baseline gap-2 px-3 py-1 text-left hover:bg-hover"
                    title={v.description}
                  >
                    <code className="truncate font-mono text-[11px] text-bright">{`{{${v.expr}}}`}</code>
                    {v.live && (
                      <span className="shrink-0 rounded bg-accent-green/15 px-1 font-mono text-[9px] text-accent-green">
                        live
                      </span>
                    )}
                    <span className="ml-auto shrink-0 font-mono text-[10px] text-muted">{v.type}</span>
                  </button>
                ))}
              </div>
            ))}
            {filtered.length === 0 && <p className="px-3 py-2 text-xs text-muted">Nothing matches.</p>}
          </div>
        </div>
      )}
    </div>
  );
}
