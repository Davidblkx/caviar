// Pure helpers for Complex Types: labels, local JSON Schema preview (mirrors the server's
// compiler), variable-picker paths, `await_input` fields and typed-form values.

import type { CustomType, CustomTypeInput, NodeField, NodeFieldType, TypeFieldKind, TypeFieldSpec } from "../../api/types.ts";
import { folderBreadcrumbs, type FolderMap } from "../../lib/folderUtils.ts";

export type Kind = TypeFieldKind["kind"];
export type TypesById = Map<string, CustomType>;

/** Deepest nesting followed by recursive helpers (the server rejects cycles). */
export const MAX_DEPTH = 16;

export const KINDS: { kind: Kind; label: string }[] = [
  { kind: "string", label: "String" },
  { kind: "integer", label: "Integer" },
  { kind: "number", label: "Number" },
  { kind: "boolean", label: "Boolean" },
  { kind: "enum", label: "Enum" },
  { kind: "array", label: "Array" },
  { kind: "struct", label: "Struct" },
  { kind: "enum_ref", label: "Enum type" },
];

/** Type and field names: identifiers as the server checks them. */
export const TYPE_NAME_RE = /^[A-Za-z0-9_-]{1,64}$/;
export const FIELD_NAME_RE = /^[A-Za-z_][A-Za-z0-9_]*$/;

/** A blank field kind of the given `kind`; `typeId` is what a struct or enum type refers to. */
export function blankKind(kind: Kind, typeId = ""): TypeFieldKind {
  switch (kind) {
    case "enum":
      return { kind, values: [] };
    case "array":
      return { kind, items: { kind: "string" } };
    case "struct":
    case "enum_ref":
      return { kind, type_id: typeId };
    default:
      return { kind };
  }
}

function canonicalKind(kind: TypeFieldKind): TypeFieldKind {
  switch (kind.kind) {
    case "enum":
      return { kind: kind.kind, values: kind.values };
    case "array":
      return { kind: kind.kind, items: canonicalKind(kind.items) };
    case "struct":
    case "enum_ref":
      return { kind: kind.kind, type_id: kind.type_id };
    default:
      return { kind: kind.kind };
  }
}

/** A field trimmed, with every property set and in a fixed order: equal fields give equal JSON. */
export function canonicalField(f: TypeFieldSpec): TypeFieldSpec {
  return {
    name: f.name.trim(),
    description: (f.description ?? "").trim(),
    required: f.required === true,
    field_type: canonicalKind(f.field_type),
  };
}

/** The request body that saves `t` unchanged. */
export function typeToInput(t: CustomType): CustomTypeInput {
  return {
    name: t.name,
    description: (t.description ?? "").trim(),
    kind: t.kind,
    workflow_id: t.workflow_id ?? null,
    folder_id: t.workflow_id ? null : (t.folder_id ?? null),
    fields: t.kind === "struct" ? t.fields.map(canonicalField) : [],
    enum_values: t.kind === "enum" ? t.enum_values.map((o) => ({ value: o.value, description: (o.description ?? "").trim() })) : [],
  };
}

/** Option values of an enum type (none if it was deleted). */
export function enumValues(typeId: string, types: TypesById): string[] {
  return types.get(typeId)?.enum_values.map((o) => o.value) ?? [];
}

/** `"email"` or `"email/invoices"`; empty at the root and while folders are loading. */
export function typeFolderPath(folderId: string | null | undefined, folders?: FolderMap): string {
  if (!folders) return "";
  return folderBreadcrumbs(folderId, folders)
    .map((f) => f.name)
    .join("/");
}

/** `email/result`, or `result` at the root: types in different folders may share a name. */
export function typeQualifiedName(type: Pick<CustomType, "name" | "folder_id">, folders?: FolderMap): string {
  const path = typeFolderPath(type.folder_id, folders);
  return path ? `${path}/${type.name}` : type.name;
}

/** Types ordered by their qualified name. */
export function sortTypesByPath(types: Iterable<CustomType>, folders?: FolderMap): CustomType[] {
  return [...types]
    .map((type) => ({ type, path: typeQualifiedName(type, folders) }))
    .sort((a, b) => a.path.localeCompare(b.path))
    .map(({ type }) => type);
}

/** Short type label: `string`, `enum`, `Line[]`, `email/Address`. */
export function kindLabel(kind: TypeFieldKind, types: TypesById, folders?: FolderMap): string {
  switch (kind.kind) {
    case "array":
      return `${kindLabel(kind.items, types, folders)}[]`;
    case "struct":
    case "enum_ref": {
      const target = types.get(kind.type_id);
      return target ? typeQualifiedName(target, folders) : "missing type";
    }
    default:
      return kind.kind;
  }
}

/** `"due_date"` → `"Due date"` (as the server labels `await_input` fields). */
export function labelOf(name: string): string {
  const spaced = name.replace(/_/g, " ").trim();
  return spaced ? spaced.charAt(0).toUpperCase() + spaced.slice(1) : name;
}

/** The struct or enum type a field refers to (through arrays, too). */
export function typeRef(kind: TypeFieldKind): string | null {
  if (kind.kind === "struct" || kind.kind === "enum_ref") return kind.type_id;
  if (kind.kind === "array") return typeRef(kind.items);
  return null;
}

/** Workflow-local types `id` refers to, directly or through others: promoted along with it. */
export function localDependencies(id: string, types: TypesById): CustomType[] {
  const found = new Map<string, CustomType>();
  const visit = (t: CustomType | undefined) => {
    for (const f of t?.fields ?? []) {
      const target = types.get(typeRef(f.field_type) ?? "");
      if (!target?.workflow_id || target.id === id || found.has(target.id)) continue;
      found.set(target.id, target);
      visit(target);
    }
  };
  visit(types.get(id));
  return [...found.values()];
}

function structRef(kind: TypeFieldKind): string | null {
  if (kind.kind === "struct") return kind.type_id;
  if (kind.kind === "array") return structRef(kind.items);
  return null;
}

/** Ids of the types that contain `id`, directly or through others (including `id`). */
export function typesContaining(id: string, types: TypesById): Set<string> {
  const out = new Set<string>([id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const t of types.values()) {
      if (out.has(t.id)) continue;
      if (t.fields.some((f) => {
        const ref = structRef(f.field_type);
        return ref !== null && out.has(ref);
      })) {
        out.add(t.id);
        grew = true;
      }
    }
  }
  return out;
}

/** Local JSON Schema preview, matching the server's `compile_type_to_json_schema`. */
export function compileSchema(id: string, types: TypesById, depth = 0): unknown {
  const t = types.get(id);
  if (!t) return { error: `unknown type ${id}` };
  if (depth > MAX_DEPTH) return { error: "nested too deeply" };
  if (t.kind === "enum") {
    const schema: Record<string, unknown> = { type: "string", enum: t.enum_values.map((o) => o.value) };
    if (t.description) schema.description = t.description;
    return schema;
  }
  const properties: Record<string, unknown> = {};
  const required: string[] = [];
  for (const f of t.fields) {
    const schema = compileKind(f.field_type, types, depth) as Record<string, unknown>;
    properties[f.name] = f.description ? { ...schema, description: f.description } : schema;
    if (f.required) required.push(f.name);
  }
  const schema: Record<string, unknown> = { type: "object", properties, required, additionalProperties: false };
  if (t.description) schema.description = t.description;
  return schema;
}

function compileKind(kind: TypeFieldKind, types: TypesById, depth: number): unknown {
  switch (kind.kind) {
    case "enum":
      return { type: "string", enum: kind.values };
    case "array":
      return { type: "array", items: compileKind(kind.items, types, depth) };
    case "struct":
    case "enum_ref":
      return compileSchema(kind.type_id, types, depth + 1);
    default:
      return { type: kind.kind };
  }
}

function valueType(kind: TypeFieldKind): NodeFieldType {
  switch (kind.kind) {
    case "integer":
      return "int";
    case "number":
      return "float";
    case "boolean":
      return "bool";
    case "array":
      return "array";
    case "struct":
      return "map";
    default:
      return "string";
  }
}

/**
 * A type's fields as variable-picker entries with dot paths (`customer.name`), nested
 * structs expanded. Field names are identifiers, so joining with `.` is unambiguous.
 */
export function expandTypeFields(typeId: string, types: TypesById, folders?: FolderMap, prefix = "", depth = 0): NodeField[] {
  const t = types.get(typeId);
  if (!t || depth > MAX_DEPTH) return [];
  const out: NodeField[] = [];
  for (const f of t.fields) {
    const name = prefix ? `${prefix}.${f.name}` : f.name;
    const kind = f.field_type;
    const options = kind.kind === "enum" ? kind.values : kind.kind === "enum_ref" ? enumValues(kind.type_id, types) : [];
    out.push({
      name,
      value_type: valueType(f.field_type),
      description: [f.description, options.length > 0 ? options.join(" | ") : kindLabel(kind, types, folders)]
        .filter(Boolean)
        .join(" · "),
      required: f.required === true,
    });
    if (f.field_type.kind === "struct") out.push(...expandTypeFields(f.field_type.type_id, types, folders, name, depth + 1));
  }
  return out;
}

/** `await_input` form field, as the node expects it. */
export interface PromptFieldSpec {
  name: string;
  label: string;
  field_type: "text" | "number" | "bool" | "select" | "date" | "datetime";
  required: boolean;
  options?: string[];
  default?: unknown;
}

/** Form fields for a type's top-level scalar and enum fields (like the server's helper). */
export function promptFieldsFromType(t: CustomType, types: TypesById): PromptFieldSpec[] {
  return t.fields.flatMap((f): PromptFieldSpec[] => {
    const base = { name: f.name, label: labelOf(f.name), required: f.required === true };
    switch (f.field_type.kind) {
      case "string":
        return [{ ...base, field_type: "text" }];
      case "integer":
      case "number":
        return [{ ...base, field_type: "number" }];
      case "boolean":
        return [{ ...base, field_type: "bool" }];
      case "enum":
        return [{ ...base, field_type: "select", options: f.field_type.values }];
      case "enum_ref":
        return [{ ...base, field_type: "select", options: enumValues(f.field_type.type_id, types) }];
      default:
        return [];
    }
  });
}

/** Initial typed-form value: required booleans are `false`, required structs are filled. */
export function emptyValue(typeId: string, types: TypesById, depth = 0): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  const t = types.get(typeId);
  if (!t || depth > MAX_DEPTH) return out;
  for (const f of t.fields) {
    if (!f.required) continue;
    if (f.field_type.kind === "boolean") out[f.name] = false;
    if (f.field_type.kind === "struct") out[f.name] = emptyValue(f.field_type.type_id, types, depth + 1);
  }
  return out;
}

const isMissing = (v: unknown) => v === undefined || v === null || v === "";

/** Dot paths of required fields without a value (inside arrays as `items[1].name`). */
export function missingRequired(
  typeId: string,
  types: TypesById,
  value: unknown,
  prefix = "",
  depth = 0,
): string[] {
  const t = types.get(typeId);
  if (!t || depth > MAX_DEPTH) return [];
  const obj = value && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
  return t.fields.flatMap((f) => {
    const path = prefix ? `${prefix}.${f.name}` : f.name;
    const v = obj[f.name];
    if (isMissing(v)) return f.required ? [path] : [];
    return missingIn(f.field_type, types, v, path, depth);
  });
}

function missingIn(kind: TypeFieldKind, types: TypesById, v: unknown, path: string, depth: number): string[] {
  if (kind.kind === "struct") return missingRequired(kind.type_id, types, v, path, depth + 1);
  if (kind.kind === "array" && Array.isArray(v)) {
    return v.flatMap((item, i) => (isMissing(item) ? [`${path}[${i}]`] : missingIn(kind.items, types, item, `${path}[${i}]`, depth)));
  }
  return [];
}

/** A field spec with defaults, for the field builder. */
export function blankField(): TypeFieldSpec {
  return { name: "", description: "", required: false, field_type: { kind: "string" } };
}
