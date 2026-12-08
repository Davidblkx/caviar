import type { ConfigField } from "../../api/types.ts";
import { isObject } from "../workflows/graphUtils.ts";

/** The server's placeholder for a configured secret. */
export const HIDDEN = "**HIDDEN**";

/** Pending edits by dotted path. Numbers are kept as typed until saved. */
export type ConfigDraft = Record<string, unknown>;

export function getPath(values: unknown, path: string): unknown {
  let cur = values;
  for (const part of path.split(".")) {
    if (!isObject(cur)) return undefined;
    cur = cur[part];
  }
  return cur;
}

/** Sections in schema order, each with its fields. */
export function groupSections(schema: ConfigField[]): { name: string; fields: ConfigField[] }[] {
  const out: { name: string; fields: ConfigField[] }[] = [];
  for (const field of schema) {
    const group = out.find((s) => s.name === field.section);
    if (group) group.fields.push(field);
    else out.push({ name: field.section, fields: [field] });
  }
  return out;
}

/** Client-side check of one edited value; `null` when fine. */
export function checkValue(field: ConfigField, value: unknown): string | null {
  const t = field.value_type;
  if (t.kind === "int" || t.kind === "float") {
    const text = String(value).trim();
    if (text === "") return "Enter a number";
    const n = Number(text);
    if (!Number.isFinite(n)) return "Not a number";
    if (t.kind === "int") {
      if (!Number.isInteger(n)) return "Must be a whole number";
      if (t.params.min != null && n < t.params.min) return `Minimum ${t.params.min}`;
      if (t.params.max != null && n > t.params.max) return `Maximum ${t.params.max}`;
    }
  }
  return null;
}

/** Nested partial update for `PUT /api/v1/config` from the edited paths. */
export function buildUpdate(schema: ConfigField[], draft: ConfigDraft): Record<string, unknown> {
  const root: Record<string, unknown> = {};
  for (const field of schema) {
    if (!(field.path in draft)) continue;
    let value = draft[field.path];
    if (field.value_type.kind === "int" || field.value_type.kind === "float") value = Number(String(value).trim());
    const parts = field.path.split(".");
    let cur = root;
    for (const part of parts.slice(0, -1)) {
      if (!isObject(cur[part])) cur[part] = {};
      cur = cur[part] as Record<string, unknown>;
    }
    cur[parts.at(-1)!] = value;
  }
  return root;
}

/** Server validation details (`[{ path, message }]`) by path. */
export function fieldErrors(details: unknown): Record<string, string> {
  const out: Record<string, string> = {};
  if (!Array.isArray(details)) return out;
  for (const d of details) {
    if (isObject(d) && typeof d.path === "string" && typeof d.message === "string") out[d.path] = d.message;
  }
  return out;
}
