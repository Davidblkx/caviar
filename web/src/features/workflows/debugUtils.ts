// Client-only breakpoint persistence, live variable extraction, and canvas overlays
// for interactive Studio debugging.

import { asResults, type DebugJob } from "../../api/types.ts";
import type { StudioNode } from "./graphUtils.ts";
import type { NodeOverlay } from "./studioContext.ts";

const STORAGE_PREFIX = "caviar.breakpoints.";
const MAX_EXTRACTED_VARS = 80;
const MAX_EXTRACT_DEPTH = 4;

export function loadBreakpoints(workflowId: string): Set<string> {
  try {
    const raw = window.localStorage.getItem(`${STORAGE_PREFIX}${workflowId}`);
    if (!raw) return new Set();
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((v): v is string => typeof v === "string"));
  } catch {
    return new Set();
  }
}

export function saveBreakpoints(workflowId: string, breakpoints: Set<string>): void {
  try {
    const list = [...breakpoints].sort();
    if (list.length === 0) {
      window.localStorage.removeItem(`${STORAGE_PREFIX}${workflowId}`);
    } else {
      window.localStorage.setItem(`${STORAGE_PREFIX}${workflowId}`, JSON.stringify(list));
    }
  } catch {
    // Ignore storage quota / private mode failures.
  }
}

/** Formats a Caviar template reference path like `triage.parsed.items.0.vendor` or `$amount`. */
export function joinRefPath(root: string, segments: (string | number)[]): string {
  if (segments.length === 0) return root;
  let acc = root;
  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    if (typeof seg === "number") {
      acc = `${acc}.${seg}`;
      continue;
    }
    const ident = /^[A-Za-z_][A-Za-z0-9_]*$/.test(seg);
    const formatted = ident ? seg : JSON.stringify(seg);
    if (i === 0 && acc === "$" && ident) {
      acc = `$${formatted}`;
    } else {
      acc = `${acc}.${formatted}`;
    }
  }
  return acc;
}

export interface LiveVar {
  expr: string;
  type: string;
  preview: string;
}

function valueType(v: unknown): string {
  if (v === null) return "null";
  if (Array.isArray(v)) return `array[${v.length}]`;
  if (typeof v === "number") return Number.isInteger(v) ? "int" : "float";
  if (typeof v === "object") return "map";
  return typeof v;
}

export function shortPreview(v: unknown): string {
  if (v === null) return "null";
  if (typeof v === "string") return v.length > 44 ? JSON.stringify(`${v.slice(0, 41)}…`) : JSON.stringify(v);
  if (typeof v === "number" || typeof v === "boolean") return String(v);
  if (Array.isArray(v)) return `[${v.length} item${v.length === 1 ? "" : "s"}]`;
  if (typeof v === "object") {
    const keys = Object.keys(v as Record<string, unknown>);
    return `{${keys.slice(0, 3).join(", ")}${keys.length > 3 ? ", …" : ""}}`;
  }
  return "";
}

/** Walks an observed runtime JSON value and produces clickable `{{ ... }}` reference paths. */
export function extractRuntimeVars(root: string, value: unknown): LiveVar[] {
  const out: LiveVar[] = [];
  const walk = (current: unknown, segments: (string | number)[], depth: number) => {
    if (out.length >= MAX_EXTRACTED_VARS || depth > MAX_EXTRACT_DEPTH) return;
    if (current === null || typeof current !== "object") return;

    if (Array.isArray(current)) {
      if (current.length > 0 && depth < MAX_EXTRACT_DEPTH) {
        const first = current[0];
        const nextSegs = [...segments, 0];
        out.push({
          expr: joinRefPath(root, nextSegs),
          type: valueType(first),
          preview: shortPreview(first),
        });
        walk(first, nextSegs, depth + 1);
      }
      return;
    }

    for (const [key, child] of Object.entries(current as Record<string, unknown>)) {
      if (out.length >= MAX_EXTRACTED_VARS) break;
      const nextSegs = [...segments, key];
      out.push({
        expr: joinRefPath(root, nextSegs),
        type: valueType(child),
        preview: shortPreview(child),
      });
      if (child !== null && typeof child === "object" && depth < MAX_EXTRACT_DEPTH) {
        walk(child, nextSegs, depth + 1);
      }
    }
  };

  walk(value, [], 0);
  return out;
}

/** Builds per-node visual overlays on the Studio canvas while a debug session is active. */
export function buildDebugOverlay(debugJob: DebugJob | null, nodes: StudioNode[]): Map<string, NodeOverlay> | undefined {
  if (!debugJob) return undefined;
  const results = asResults(debugJob.results);
  const map = new Map<string, NodeOverlay>();

  for (const node of nodes) {
    const id = node.id;
    const res = results[id];

    if (debugJob.status === "debug_paused" && debugJob.paused_node_id === id) {
      map.set(id, {
        state: "paused",
        label: debugJob.finished ? `done · ${res?.branch ?? "end"}` : `paused · ${res?.branch ?? "ok"}`,
      });
    } else if (debugJob.status === "waiting_user" && debugJob.current_node_id === id) {
      map.set(id, { state: "waiting", label: "waiting input" });
    } else if (debugJob.status === "failed" && debugJob.current_node_id === id) {
      map.set(id, { state: "failed", label: "failed" });
    } else if ((debugJob.status === "running" || debugJob.status === "ready") && debugJob.current_node_id === id) {
      map.set(id, { state: "running", label: debugJob.status });
    } else if (res) {
      map.set(id, { state: "completed", label: res.branch });
    } else {
      map.set(id, { state: "unreached" });
    }
  }
  return map;
}
