// Conversion between a stored workflow definition and the studio's React Flow graph,
// plus the graph queries the editor needs (branches, ancestors, cycles).

import type { Edge, Node } from "@xyflow/react";
import type {
  NodeBranch,
  NodeCatalogEntry,
  NodeField,
  RetryPolicy,
  WorkflowDefinition,
  WorkflowNode,
} from "../../api/types.ts";
import type { FolderMap } from "../../lib/folderUtils.ts";
import { expandTypeFields, typeQualifiedName, type TypesById } from "../types/typeModel.ts";

/** Branch every node may wire to handle a permanent failure. */
export const ON_ERROR = "on_error";
/** The target handle on every node. */
export const INPUT_HANDLE = "input";

export interface StudioNodeData extends Record<string, unknown> {
  node_key: string;
  label?: string;
  input: Record<string, unknown>;
  retry_override?: RetryPolicy | null;
  /** Complex Type describing the node's output. */
  output_type_id?: string | null;
}

export type StudioNode = Node<StudioNodeData, "caviar">;
export type StudioEdge = Edge;

const COLUMN_GAP = 300;
const ROW_GAP = 160;

export function edgeId(source: string, handle: string): string {
  return `${source}:${handle}`;
}

export function makeEdge(source: string, handle: string, target: string): StudioEdge {
  return {
    id: edgeId(source, handle),
    source,
    sourceHandle: handle,
    target,
    targetHandle: INPUT_HANDLE,
    className: handle === ON_ERROR ? "caviar-edge-error" : undefined,
  };
}

export function fromDefinition(def: WorkflowDefinition): { nodes: StudioNode[]; edges: StudioEdge[] } {
  const wfNodes = Object.values(def.nodes ?? {});
  const edges: StudioEdge[] = [];
  for (const n of wfNodes) {
    for (const [handle, target] of Object.entries(n.branches ?? {})) {
      if (def.nodes?.[target]) edges.push(makeEdge(n.id, handle, target));
    }
  }
  const layout = autoLayout(
    wfNodes.map((n) => n.id),
    edges,
  );
  const nodes: StudioNode[] = wfNodes.map((n) => ({
    id: n.id,
    type: "caviar",
    position: n.ui ? { x: n.ui.x, y: n.ui.y } : (layout.get(n.id) ?? { x: 0, y: 0 }),
    data: {
      node_key: n.node_key,
      label: n.label ?? undefined,
      input: isObject(n.input) ? { ...n.input } : {},
      retry_override: n.retry_override ?? null,
      output_type_id: n.output_type_id ?? null,
    },
  }));
  return { nodes, edges };
}

export function toDefinition(
  nodes: StudioNode[],
  edges: StudioEdge[],
  entryNodeId: string | null | undefined,
): WorkflowDefinition {
  const out: Record<string, WorkflowNode> = {};
  for (const n of [...nodes].sort((a, b) => a.id.localeCompare(b.id))) {
    const branches: Record<string, string> = {};
    for (const e of edges) {
      if (e.source === n.id && e.sourceHandle) branches[e.sourceHandle] = e.target;
    }
    const node: WorkflowNode = {
      id: n.id,
      node_key: n.data.node_key,
      input: n.data.input,
      branches: sortKeys(branches),
      ui: { x: Math.round(n.position.x), y: Math.round(n.position.y) },
    };
    if (n.data.label) node.label = n.data.label;
    if (n.data.retry_override) node.retry_override = n.data.retry_override;
    if (n.data.output_type_id) node.output_type_id = n.data.output_type_id;
    out[n.id] = node;
  }
  const entry = entryNodeId && out[entryNodeId] ? entryNodeId : null;
  return { nodes: out, entry_node_id: entry };
}

/**
 * The branches a node offers with its current configuration. Most nodes have fixed
 * branches; `switch` adds one per case, `await_input` outputs its form fields and
 * `gemini_decision` the answers to its questions (mirroring the server's nodes).
 */
export function branchesFor(entry: NodeCatalogEntry | undefined, input: Record<string, unknown>): NodeBranch[] {
  if (!entry) return [];
  if (entry.key === "switch") {
    const cases = Array.isArray(input.cases) ? input.cases : [];
    const out: NodeBranch[] = [];
    for (const c of cases) {
      if (!isObject(c) || typeof c.key !== "string" || !c.key) continue;
      const label = typeof c.label === "string" && c.label ? c.label : c.key;
      out.push({ key: c.key, label, description: typeof c.expr === "string" ? c.expr : "", output: [] });
    }
    out.push({ key: "default", label: "Default", description: "No case matched", output: [] });
    return out;
  }
  if (entry.key === "await_input") {
    const fields = Array.isArray(input.fields) ? input.fields : [];
    const output: NodeField[] = fields.filter(isObject).flatMap((f) =>
      typeof f.name === "string"
        ? [
            {
              name: f.name,
              value_type: f.field_type === "number" ? "float" : f.field_type === "bool" ? "bool" : "string",
              description: typeof f.label === "string" ? f.label : "",
              required: f.required === true,
            } satisfies NodeField,
          ]
        : [],
    );
    return entry.branches.map((b) => (b.key === "submitted" ? { ...b, output } : b));
  }
  if (entry.key === "transform" && isObject(input.fields)) {
    // The output is exactly the configured keys.
    const output: NodeField[] = Object.keys(input.fields).map((name) => ({
      name,
      value_type: "any",
      description: "Transform field",
      required: false,
    }));
    return entry.branches.map((b) => (b.key === "ok" ? { ...b, output } : b));
  }
  if (entry.key === "gemini_decision") return entry.branches.map((b) => ({ ...b, output: decisionOutput(b.output, input) }));
  return entry.branches;
}

/** Output fields of each `gemini_decision` question type, besides `confidence`. */
const DECISION_ANSWERS: Record<string, Pick<NodeField, "name" | "value_type" | "description">[]> = {
  noul: [
    { name: "answer", value_type: "bool", description: "Yes or no" },
    { name: "probability", value_type: "float", description: "Probability of yes" },
  ],
  choice: [
    { name: "choice", value_type: "string", description: "The chosen option" },
    { name: "probabilities", value_type: "map", description: "Probability of each option" },
  ],
  score: [
    { name: "score", value_type: "float", description: "Average level, from 0" },
    { name: "probabilities", value_type: "map", description: "Probability of each level" },
  ],
};

/**
 * The output of `gemini_decision` for its configuration: the answer of a single question
 * first, then the general fields and every `answers.<id>.…`; or the batch fields when
 * `items` is set.
 */
function decisionOutput(output: NodeField[], input: Record<string, unknown>): NodeField[] {
  const batchOnly = new Set(["results", "total", "low_confidence_count"]);
  const single = new Set(["answers", "confidence", ...Object.values(DECISION_ANSWERS).flatMap((fields) => fields.map((f) => f.name))]);
  const batch = input.items !== undefined && input.items !== null && (typeof input.items !== "string" || input.items.trim() !== "");
  if (batch) return output.filter((f) => !single.has(f.name));

  const questions = Object.entries(isObject(input.questions) ? input.questions : {});
  const answerOf = (spec: unknown, prefix: string): NodeField[] => {
    const fields = isObject(spec) && typeof spec.type === "string" ? DECISION_ANSWERS[spec.type] : undefined;
    if (!fields) return [];
    const confidence = { name: "confidence", value_type: "float" as const, description: "Certainty from 0 to 1" };
    return [...fields, confidence].map((f) => ({ ...f, name: prefix + f.name, required: false }));
  };
  const [only] = questions;
  return [
    ...(only && questions.length === 1 ? answerOf(only[1], "") : []),
    ...output.filter((f) => !batchOnly.has(f.name) && (f.name === "answers" || !single.has(f.name))),
    // Ids that are not identifiers cannot be written as a dot path: use `answers` for them.
    ...questions.filter(([id]) => /^[A-Za-z_][A-Za-z0-9_]*$/.test(id)).flatMap(([id, spec]) => answerOf(spec, `answers.${id}.`)),
  ];
}

/** Nodes whose typed output is the parsed LLM reply under `parsed`. */
export const LLM_NODE_KEYS = new Set(["openrouter", "gemini"]);

/**
 * [`branchesFor`] plus the fields of the node's `output_type_id`: under `parsed.` on the
 * `ok` branch of LLM nodes, otherwise directly on the main branch (`ok`, `submitted` or
 * the first one). Typed fields replace same-named catalog fields.
 */
export function typedBranchesFor(
  entry: NodeCatalogEntry | undefined,
  data: Pick<StudioNodeData, "input" | "output_type_id">,
  types: TypesById,
  folders?: FolderMap,
): NodeBranch[] {
  const branches = branchesFor(entry, data.input);
  // Gemini's enforced schema (`input.output_type_id`) is authoritative for its parsed reply.
  const inputType = entry?.key === "gemini" && typeof data.input.output_type_id === "string" ? data.input.output_type_id : "";
  const typeId = entry?.key === "gemini" ? inputType : data.output_type_id;
  const type = typeId ? types.get(typeId) : undefined;
  if (!entry || !type) return branches;
  const llm = LLM_NODE_KEYS.has(entry.key);
  const typed = llm
    ? [
        { name: "parsed", value_type: "map" as const, description: `Reply parsed as ${typeQualifiedName(type, folders)}`, required: false },
        ...expandTypeFields(type.id, types, folders, "parsed"),
      ]
    : expandTypeFields(type.id, types, folders);
  const main =
    branches.find((b) => b.key === "ok")?.key ?? branches.find((b) => b.key === "submitted")?.key ?? branches[0]?.key;
  return branches.map((b) => {
    if (b.key !== main) return b;
    const names = new Set(typed.map((f) => f.name));
    return { ...b, output: [...b.output.filter((f) => !names.has(f.name)), ...typed] };
  });
}

/** Whether adding `source → target` closes a loop (the server rejects cycles). */
export function wouldCreateCycle(edges: StudioEdge[], source: string, target: string): boolean {
  if (source === target) return true;
  const next = adjacency(edges);
  const seen = new Set<string>();
  const stack = [target];
  while (stack.length) {
    const id = stack.pop()!;
    if (id === source) return true;
    if (seen.has(id)) continue;
    seen.add(id);
    stack.push(...(next.get(id) ?? []));
  }
  return false;
}

/** Nodes that can run before `id`, nearest first. */
export function ancestorsOf(id: string, edges: StudioEdge[]): string[] {
  const prev = new Map<string, string[]>();
  for (const e of edges) prev.set(e.target, [...(prev.get(e.target) ?? []), e.source]);
  const order: string[] = [];
  const seen = new Set<string>([id]);
  let frontier = [id];
  while (frontier.length) {
    const nextFrontier: string[] = [];
    for (const n of frontier) {
      for (const p of prev.get(n) ?? []) {
        if (seen.has(p)) continue;
        seen.add(p);
        order.push(p);
        nextFrontier.push(p);
      }
    }
    frontier = nextFrontier;
  }
  return order;
}

/** Edges arriving at `id`: which node and branch can run right before it. */
export function incoming(id: string, edges: StudioEdge[]): { source: string; handle: string }[] {
  return edges.filter((e) => e.target === id).map((e) => ({ source: e.source, handle: e.sourceHandle ?? "" }));
}

export function isValidNodeId(id: string): boolean {
  return /^[A-Za-z_][A-Za-z0-9_-]*$/.test(id) && !["true", "false", "null"].includes(id);
}

/** `key`, `key_2`, `key_3`… whichever is free. */
export function uniqueNodeId(base: string, taken: Iterable<string>): string {
  const used = new Set(taken);
  const clean = base.replace(/[^A-Za-z0-9_-]/g, "_").replace(/^([^A-Za-z_])/, "_$1") || "node";
  if (!used.has(clean)) return clean;
  for (let i = 2; ; i++) {
    const candidate = `${clean}_${i}`;
    if (!used.has(candidate)) return candidate;
  }
}

/** Left-to-right columns by longest path from the roots; rows in insertion order. */
export function autoLayout(ids: string[], edges: StudioEdge[]): Map<string, { x: number; y: number }> {
  const depth = new Map<string, number>(ids.map((id) => [id, 0]));
  // Longest-path layering; bounded passes keep a (rejected) cyclic draft from looping.
  for (let pass = 0; pass < ids.length; pass++) {
    let changed = false;
    for (const e of edges) {
      const d = (depth.get(e.source) ?? 0) + 1;
      if (depth.has(e.target) && d > (depth.get(e.target) ?? 0)) {
        depth.set(e.target, d);
        changed = true;
      }
    }
    if (!changed) break;
  }
  const rows = new Map<number, number>();
  const out = new Map<string, { x: number; y: number }>();
  for (const id of ids) {
    const col = depth.get(id) ?? 0;
    const row = rows.get(col) ?? 0;
    rows.set(col, row + 1);
    out.set(id, { x: col * COLUMN_GAP, y: row * ROW_GAP });
  }
  return out;
}

/**
 * A `{{ }}` reference to a dot path of identifiers (`customer.name`, from Complex Types) or
 * to a single, possibly quoted, field.
 */
export function refFieldPath(root: string, field: string): string {
  const segments = field.split(".");
  return segments.length > 1 && segments.every((s) => /^[A-Za-z_][A-Za-z0-9_]*$/.test(s))
    ? segments.reduce((acc, s) => refPath(acc, s), root)
    : refPath(root, field);
}

/** A `{{ }}` reference to `field` of `root` (quoting segments that are not identifiers). */
export function refPath(root: string, field?: string): string {
  if (!field) return root;
  const segment = /^[A-Za-z_][A-Za-z0-9_]*$/.test(field) ? field : JSON.stringify(field);
  return root === "$" ? `$${/^[A-Za-z_]/.test(segment) ? segment : `.${segment}`}` : `${root}.${segment}`;
}

export function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function adjacency(edges: StudioEdge[]): Map<string, string[]> {
  const next = new Map<string, string[]>();
  for (const e of edges) next.set(e.source, [...(next.get(e.source) ?? []), e.target]);
  return next;
}

function sortKeys<T>(obj: Record<string, T>): Record<string, T> {
  return Object.fromEntries(Object.entries(obj).sort(([a], [b]) => a.localeCompare(b)));
}
