// Pure JSON → Complex Type inference for the "Import from JSON" flow (no React).
//
// `inferTypesFromJson` turns a JSON sample (one object, or an array of sample objects)
// into editable drafts: the root type first, then one draft per nested object shape.
// Drafts refer to each other through placeholder `clientId`s in `struct` fields;
// `buildBatchPayload` turns the reviewed drafts into a `POST /api/v1/types/batch` body,
// where the server swaps those placeholders for real ids.

import type { BatchCreateTypesRequest, TypeFieldKind, TypeFieldSpec } from "../../api/types.ts";
import { FIELD_NAME_RE, MAX_DEPTH, TYPE_NAME_RE, typeRef, type TypesById } from "./typeModel.ts";

export interface DraftField extends TypeFieldSpec {
  /** Stable client-side key for React lists. */
  key: string;
  /** Hint shown when inference was ambiguous (null value, empty array, renamed key…). */
  warning?: string;
}

export interface InferredTypeDraft {
  /** Placeholder UUID used for internal `struct` references before saving. */
  clientId: string;
  /** Suggested or user-edited type name (PascalCase by default). */
  name: string;
  description: string;
  /** True for the top-level root type (cannot be switched to "reuse existing"). */
  isRoot: boolean;
  /**
   * Existing type to use instead of creating this inner type. Parent `struct`
   * fields pointing at `clientId` are rewritten to it, and this draft (with any inner
   * drafts only it used) is left out of the batch.
   */
  reuseTypeId: string | null;
  fields: DraftField[];
}

export type InferResult = { ok: true; drafts: InferredTypeDraft[] } | { ok: false; error: string };

type JsonObject = Record<string, unknown>;

const isPlainObject = (v: unknown): v is JsonObject => typeof v === "object" && v !== null && !Array.isArray(v);

/** True if `value` is a non-empty plain object or a non-empty array of plain objects (at least one non-empty). */
export function canInferTypeFromValue(value: unknown): boolean {
  if (Array.isArray(value)) {
    return value.length > 0 && value.every(isPlainObject) && value.some((o) => Object.keys(o).length > 0);
  }
  return isPlainObject(value) && Object.keys(value).length > 0;
}

/**
 * A random v4 UUID. `crypto.randomUUID` only exists in secure contexts, and Caviar may be
 * served over plain HTTP on a LAN, so fall back to `getRandomValues` (available everywhere).
 */
export function newClientId(): string {
  if (typeof crypto.randomUUID === "function") return crypto.randomUUID();
  const b = crypto.getRandomValues(new Uint8Array(16));
  b[6] = (b[6]! & 0x0f) | 0x40;
  b[8] = (b[8]! & 0x3f) | 0x80;
  const hex = Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

let keySeq = 0;
const newKey = () => `f${++keySeq}`;

// ---------------------------------------------------------------------------------------
// Naming

/** Words of an identifier-ish string: `shipping_address`, `lineItems`, `line-items`. */
function words(raw: string): string[] {
  return raw
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .replace(/([A-Z]+)([A-Z][a-z])/g, "$1 $2")
    .split(/[^A-Za-z0-9]+/)
    .filter(Boolean);
}

function singular(word: string): string {
  const lower = word.toLowerCase();
  if (lower.length > 3 && lower.endsWith("ies")) return `${word.slice(0, -3)}y`;
  if (/(ses|xes|ches|shes)$/.test(lower)) return word.slice(0, -2);
  if (lower.length > 2 && lower.endsWith("s") && !lower.endsWith("ss")) return word.slice(0, -1);
  return word;
}

/**
 * `shipping_address` → `ShippingAddress`; with `singularize`, `line_items` → `LineItem`
 * (only the last word is singularized). Always a valid type name.
 */
export function suggestTypeName(rawKey: string, singularize = false): string {
  const parts = words(rawKey);
  if (singularize && parts.length > 0) parts[parts.length - 1] = singular(parts[parts.length - 1]!);
  let name = parts.map((w) => w.charAt(0).toUpperCase() + w.slice(1)).join("");
  if (/^[0-9]/.test(name)) name = `T${name}`;
  name = name.slice(0, 64);
  return TYPE_NAME_RE.test(name) ? name : singularize ? "Item" : "Record";
}

/** How the server compares type names. */
export const typeNameKey = (name: string): string => name.trim().toLowerCase();

/** Where types are created: local to a workflow, or global in a folder (`null` = root). */
export interface TypeTarget {
  workflowId: string | null;
  folderId: string | null;
}

/** Keys of the type names taken in the target: other folders and workflows may reuse them. */
export function takenTypeNames(types: TypesById, target: TypeTarget): Set<string> {
  return new Set(
    [...types.values()]
      .filter((t) => (t.workflow_id ?? null) === target.workflowId && (t.folder_id ?? null) === target.folderId)
      .map((t) => typeNameKey(t.name)),
  );
}

/** "this workflow" or "this folder", for messages about taken names. */
export const targetLabel = (target: TypeTarget): string => (target.workflowId ? "this workflow" : "this folder");

/** `base`, or `base2`, `base3`… — the first whose key is not in `taken` (which gets it). */
export function allocateUniqueName(base: string, taken: Set<string>): string {
  let name = base;
  for (let n = 2; taken.has(typeNameKey(name)); n++) {
    const suffix = String(n);
    name = `${base.slice(0, 64 - suffix.length)}${suffix}`;
  }
  taken.add(typeNameKey(name));
  return name;
}

/** A valid, unique field name for a JSON key; `renamedFrom` is set when it changed. */
export function sanitizeFieldName(rawKey: string, usedInStruct: Set<string>): { name: string; renamedFrom?: string } {
  let base = rawKey.trim().replace(/[^A-Za-z0-9_]/g, "_").replace(/_+/g, "_");
  if (/^[0-9]/.test(base)) base = `_${base}`;
  if (base === "" || base === "_") base = "field";
  let name = base;
  for (let n = 2; usedInStruct.has(name); n++) name = `${base}_${n}`;
  usedInStruct.add(name);
  return name === rawKey ? { name } : { name, renamedFrom: rawKey };
}

/** Root type name from a node id or workflow name: `parse_invoice` → `ParseInvoiceOutput`. */
export function suggestRootName(hint?: string): string {
  if (!hint || words(hint).length === 0) return "MyType";
  const base = suggestTypeName(hint);
  if (/(Input|Output)$/.test(base)) return base;
  return `${base}Output`.slice(0, 64);
}

// ---------------------------------------------------------------------------------------
// Inference

interface Ctx {
  drafts: InferredTypeDraft[];
  taken: Set<string>;
}

interface Inferred {
  kind: TypeFieldKind;
  warning?: string;
}

type Category = "string" | "boolean" | "number" | "object" | "array";

function category(v: unknown): Category {
  if (Array.isArray(v)) return "array";
  if (isPlainObject(v)) return "object";
  if (typeof v === "boolean") return "boolean";
  if (typeof v === "number") return "number";
  return "string";
}

/** Creates a draft from object samples (merging their keys) and returns its `clientId`. */
function inferStruct(samples: JsonObject[], name: string, isRoot: boolean, depth: number, ctx: Ctx): string {
  const draft: InferredTypeDraft = {
    clientId: newClientId(),
    name: allocateUniqueName(name, ctx.taken),
    description: "",
    isRoot,
    reuseTypeId: null,
    fields: [],
  };
  // Push before recursing so drafts come out root first, then in encounter order.
  ctx.drafts.push(draft);
  const keys: string[] = [];
  const seen = new Set<string>();
  for (const s of samples) {
    for (const k of Object.keys(s)) {
      if (!seen.has(k)) {
        seen.add(k);
        keys.push(k);
      }
    }
  }
  const used = new Set<string>();
  for (const key of keys) {
    const values = samples.map((s) => s[key]);
    const required = values.every((v) => v !== undefined && v !== null);
    const { name: fieldName, renamedFrom } = sanitizeFieldName(key, used);
    const inferred = inferKind(values, key, depth + 1, ctx);
    const warnings = [
      renamedFrom !== undefined ? `Renamed from "${renamedFrom}" to match identifier rules` : undefined,
      inferred.warning,
    ].filter(Boolean);
    draft.fields.push({
      key: newKey(),
      name: fieldName,
      description: "",
      required,
      field_type: inferred.kind,
      ...(warnings.length > 0 ? { warning: warnings.join(" · ") } : {}),
    });
  }
  return draft.clientId;
}

/** The kind fitting every sample of one field (`undefined`/`null` samples are ignored). */
function inferKind(samples: unknown[], key: string, depth: number, ctx: Ctx, singularize = false): Inferred {
  const values = samples.filter((v) => v !== undefined && v !== null);
  if (values.length === 0) return { kind: { kind: "string" }, warning: "Value was null — defaulted to string; verify type" };
  if (depth > MAX_DEPTH) return { kind: { kind: "string" }, warning: `Nested more than ${MAX_DEPTH} levels — defaulted to string` };
  const categories = new Set(values.map(category));
  if (categories.size > 1) {
    return { kind: { kind: "string" }, warning: "Mixed value types across samples — defaulted to string" };
  }
  const [cat] = categories;
  switch (cat) {
    case "boolean":
      return { kind: { kind: "boolean" } };
    case "number":
      return { kind: { kind: values.every((n) => Number.isInteger(n)) ? "integer" : "number" } };
    case "object": {
      const objects = values as JsonObject[];
      if (objects.every((o) => Object.keys(o).length === 0)) {
        return { kind: { kind: "string" }, warning: "Empty object {} cannot be a struct — defaulted to string" };
      }
      const typeId = inferStruct(objects, suggestTypeName(key, singularize), false, depth, ctx);
      return { kind: { kind: "struct", type_id: typeId } };
    }
    case "array": {
      const elements = (values as unknown[][]).flat();
      if (elements.length === 0) {
        return {
          kind: { kind: "array", items: { kind: "string" } },
          warning: "Empty array — defaulted to string[]; verify item type",
        };
      }
      const items = inferKind(elements, key, depth, ctx, true);
      return { kind: { kind: "array", items: items.kind }, ...(items.warning ? { warning: items.warning } : {}) };
    }
    default:
      return { kind: { kind: "string" } };
  }
}

/**
 * Drafts for `rawJson` (an object, or a non-empty array of sample objects whose keys are
 * merged: keys missing or `null` in any sample become optional). `drafts[0]` is the root.
 * Suggested names never collide with each other or with the types in the target.
 */
export function inferTypesFromJson(
  rawJson: string,
  rootName: string,
  existingTypes: TypesById,
  target: TypeTarget,
): InferResult {
  let value: unknown;
  try {
    value = JSON.parse(rawJson);
  } catch (e) {
    return { ok: false, error: `Invalid JSON: ${e instanceof Error ? e.message : String(e)}` };
  }
  let samples: JsonObject[];
  if (Array.isArray(value)) {
    if (value.length === 0) return { ok: false, error: "The array is empty: paste at least one sample object." };
    if (!value.every(isPlainObject)) return { ok: false, error: "An array sample must contain only JSON objects." };
    samples = value;
  } else if (isPlainObject(value)) {
    samples = [value];
  } else {
    return { ok: false, error: "Paste a JSON object (or an array of sample objects), not a single value." };
  }
  if (samples.every((s) => Object.keys(s).length === 0)) {
    return { ok: false, error: "The object has no keys: a type needs at least one field." };
  }
  const ctx: Ctx = { drafts: [], taken: takenTypeNames(existingTypes, target) };
  const trimmed = rootName.trim();
  const root = TYPE_NAME_RE.test(trimmed) ? trimmed : suggestTypeName(trimmed || "ImportedType");
  inferStruct(samples, root, true, 0, ctx);
  return { ok: true, drafts: ctx.drafts };
}

// ---------------------------------------------------------------------------------------
// Review helpers

function structRef(kind: TypeFieldKind): string | null {
  if (kind.kind === "struct") return kind.type_id;
  if (kind.kind === "array") return structRef(kind.items);
  return null;
}

function rewriteRef(kind: TypeFieldKind, map: Map<string, string>): TypeFieldKind {
  if (kind.kind === "struct") return { kind: "struct", type_id: map.get(kind.type_id) ?? kind.type_id };
  if (kind.kind === "array") return { kind: "array", items: rewriteRef(kind.items, map) };
  return kind;
}

/**
 * Client ids of the drafts that will be created: the root, plus every inner draft reached
 * from it through drafts that are themselves created (not reusing an existing type).
 */
export function activeDraftIds(drafts: InferredTypeDraft[]): Set<string> {
  const byId = new Map(drafts.map((d) => [d.clientId, d]));
  const active = new Set<string>();
  const stack = drafts.filter((d) => d.isRoot && d.reuseTypeId === null);
  while (stack.length > 0) {
    const d = stack.pop()!;
    if (active.has(d.clientId)) continue;
    active.add(d.clientId);
    for (const f of d.fields) {
      const ref = structRef(f.field_type);
      const next = ref !== null ? byId.get(ref) : undefined;
      if (next && next.reuseTypeId === null && !active.has(next.clientId)) stack.push(next);
    }
  }
  return active;
}

/**
 * Problems per draft (`clientId` → messages) among the drafts that will be created; an
 * empty object means the batch is valid.
 */
export function validateDrafts(
  drafts: InferredTypeDraft[],
  existingTypes: TypesById,
  target: TypeTarget,
): Record<string, string[]> {
  const active = activeDraftIds(drafts);
  const live = drafts.filter((d) => active.has(d.clientId));
  const existingNames = takenTypeNames(existingTypes, target);
  const nameCounts = new Map<string, number>();
  for (const d of live) nameCounts.set(typeNameKey(d.name), (nameCounts.get(typeNameKey(d.name)) ?? 0) + 1);
  const draftIds = new Set(drafts.map((d) => d.clientId));
  const reused = new Map(drafts.map((d) => [d.clientId, d.reuseTypeId]));

  const errors: Record<string, string[]> = {};
  for (const d of live) {
    const out: string[] = [];
    const name = d.name.trim();
    if (!TYPE_NAME_RE.test(name)) out.push("Type name must be 1–64 letters, digits, _ or -");
    else if (existingNames.has(typeNameKey(name))) out.push(`A type named "${name}" already exists in ${targetLabel(target)}`);
    else if ((nameCounts.get(typeNameKey(name)) ?? 0) > 1) out.push(`"${name}" is used by another type in this import`);
    if (d.fields.length === 0) out.push("A type needs at least one field");
    const fieldNames = new Set<string>();
    for (const f of d.fields) {
      const fname = f.name.trim();
      if (!FIELD_NAME_RE.test(fname)) out.push(`Field "${fname}" must match [a-zA-Z_][a-zA-Z0-9_]*`);
      else if (fieldNames.has(fname)) out.push(`Field "${fname}" is defined twice`);
      fieldNames.add(fname);
      let kind = f.field_type;
      while (kind.kind === "array") kind = kind.items;
      if (kind.kind === "enum" && kind.values.filter((v) => v.trim() !== "").length === 0) {
        out.push(`Enum field "${fname}" needs at least one value`);
      }
      if (kind.kind === "struct") {
        if (!kind.type_id) out.push(`Struct field "${fname}" needs a type`);
        else if (kind.type_id === d.clientId) out.push(`Field "${fname}" cannot contain its own type`);
        else if (!draftIds.has(kind.type_id) && !existingTypes.has(kind.type_id)) {
          out.push(`Field "${fname}" refers to an unknown type`);
        }
      }
      const ref = typeRef(kind) ?? "";
      if (!target.workflowId && existingTypes.get(reused.get(ref) ?? ref)?.workflow_id) {
        out.push(`Field "${fname}" refers to a type local to the workflow, which a global type cannot use`);
      }
      if (kind.kind === "enum_ref" && !kind.type_id) out.push(`Enum field "${fname}" needs a type`);
    }
    if (out.length > 0) errors[d.clientId] = out;
  }
  const cycle = findDraftCycle(live);
  if (cycle) {
    const first = cycle[0]!;
    errors[first.clientId] = [
      ...(errors[first.clientId] ?? []),
      `Types cannot contain themselves: ${cycle.map((d) => d.name).join(" → ")} → ${first.name}`,
    ];
  }
  return errors;
}

/** A reference cycle among the drafts to create (existing types never refer to drafts). */
function findDraftCycle(live: InferredTypeDraft[]): InferredTypeDraft[] | null {
  const byId = new Map(live.map((d) => [d.clientId, d]));
  const done = new Set<string>();
  const path: InferredTypeDraft[] = [];
  const visit = (d: InferredTypeDraft): InferredTypeDraft[] | null => {
    const at = path.indexOf(d);
    if (at >= 0) return path.slice(at);
    if (done.has(d.clientId)) return null;
    done.add(d.clientId);
    path.push(d);
    for (const f of d.fields) {
      const ref = structRef(f.field_type);
      const next = ref !== null ? byId.get(ref) : undefined;
      if (next && ref !== d.clientId) {
        const found = visit(next);
        if (found) return found;
      }
    }
    path.pop();
    return null;
  };
  for (const d of live) {
    const found = visit(d);
    if (found) return found;
  }
  return null;
}

/**
 * The `POST /types/batch` body: drafts to create in the target (root first), with references
 * to drafts that reuse an existing type rewritten to that type's id, and inner drafts no longer
 * reachable from the root dropped.
 */
export function buildBatchPayload(drafts: InferredTypeDraft[], target: TypeTarget): BatchCreateTypesRequest {
  const reuse = new Map<string, string>();
  for (const d of drafts) if (d.reuseTypeId !== null) reuse.set(d.clientId, d.reuseTypeId);
  const active = activeDraftIds(drafts);
  return {
    items: drafts
      .filter((d) => active.has(d.clientId))
      .map((d) => ({
        client_id: d.clientId,
        name: d.name.trim(),
        description: d.description.trim(),
        workflow_id: target.workflowId,
        folder_id: target.folderId,
        fields: d.fields.map(
          (f): TypeFieldSpec => ({
            name: f.name.trim(),
            description: (f.description ?? "").trim(),
            required: f.required === true,
            field_type: rewriteRef(f.field_type, reuse),
          }),
        ),
      })),
  };
}
