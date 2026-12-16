// Where and how variables and functions are inserted in the full editor. Pure functions:
// `doc` is the editor text and every position is a UTF-16 offset into it.

import type { ExpressionMode } from "../../../../api/types.ts";

export interface Insertion {
  text: string;
  /** Where the cursor goes, relative to the start of `text`. */
  cursorOffset: number;
}

/** Whether the cursor is inside an unclosed `{{` (same scan as the server's `parse_template`). */
export function isInsideTemplateBraces(doc: string, cursorPos: number): boolean {
  const text = doc.slice(0, cursorPos);
  let i = 0;
  for (;;) {
    const open = text.indexOf("{{", i);
    if (open < 0) return false;
    i = open + 2;
    let depth = 0;
    let inString = false;
    let closed = false;
    for (; i < text.length; i++) {
      const c = text[i];
      if (inString) {
        if (c === "\\") i++;
        else if (c === '"') inString = false;
      } else if (c === '"') inString = true;
      else if (c === "{") depth++;
      else if (c === "}" && depth > 0) depth--;
      else if (c === "}" && text[i + 1] === "}") {
        closed = true;
        i += 2;
        break;
      }
    }
    if (!closed) return true;
  }
}

/** Start of the JSON string literal's content the cursor is in, or `null` outside one. */
function jsonStringStart(doc: string, cursorPos: number): number | null {
  let start: number | null = null;
  for (let i = 0; i < cursorPos; i++) {
    if (doc[i] === "\\" && start !== null) i++;
    else if (doc[i] === '"') start = start === null ? i + 1 : null;
  }
  return start;
}

export function isInsideJsonString(doc: string, cursorPos: number): boolean {
  return jsonStringStart(doc, cursorPos) !== null;
}

/** `text` as it appears inside a JSON string literal. */
const jsonEscape = (text: string) => JSON.stringify(text).slice(1, -1);

/** Wraps `before|after` (`|` is the cursor) the way the surrounding text needs. */
function place(doc: string, from: number, before: string, after: string, mode: ExpressionMode, pad: string): Insertion {
  const at = (b: string, a: string): Insertion => ({ text: b + a, cursorOffset: b.length });
  const wrapped: [string, string] = [`{{${pad}${before}`, `${after}${pad}}}`];
  if (mode === "expression") return at(before, after);
  if (mode === "template") return isInsideTemplateBraces(doc, from) ? at(before, after) : at(...wrapped);

  const start = jsonStringStart(doc, from);
  if (start === null) return at(`"${jsonEscape(wrapped[0])}`, `${jsonEscape(wrapped[1])}"`);
  // Quotes inside the literal are escaped: unescape them so the template scan sees them.
  const literal = doc.slice(start, from).replace(/\\(["\\])/g, "$1");
  const [b, a] = isInsideTemplateBraces(literal, literal.length) ? [before, after] : wrapped;
  return at(jsonEscape(b), jsonEscape(a));
}

/** Inserts a reference; the cursor ends after it (and after any braces added around it). */
export function computeVarInsertion(doc: string, from: number, _to: number, varExpr: string, mode: ExpressionMode): Insertion {
  const { text } = place(doc, from, varExpr, "", mode, "");
  return { text, cursorOffset: text.length };
}

/** The selected text as a function argument, without its own `{{ }}` (and JSON quoting). */
function selectedArgument(doc: string, from: number, to: number, mode: ExpressionMode): string {
  let selected = doc.slice(from, to);
  if (mode === "json") {
    // `place` escapes for JSON again, so work on the plain text here.
    const literal = isInsideJsonString(doc, from) ? `"${selected}"` : selected;
    try {
      const parsed: unknown = JSON.parse(literal);
      if (typeof parsed === "string" && (literal !== selected || /^\s*\{\{.*\}\}\s*$/s.test(parsed))) selected = parsed;
    } catch {
      // Not a string literal: keep it as selected.
    }
  }
  const inner = /^\s*\{\{(.*)\}\}\s*$/s.exec(selected)?.[1];
  return inner !== undefined && !inner.includes("{{") ? inner.trim() : selected;
}

/** Inserts a call, around the selection if there is one, with the cursor before the `)`. */
export function computeFuncInsertion(doc: string, from: number, to: number, funcName: string, mode: ExpressionMode): Insertion {
  const arg = from < to ? selectedArgument(doc, from, to, mode) : "";
  return place(doc, from, `${funcName}(${arg}`, ")", mode, " ");
}

/** Converts a position in Unicode characters (as the server counts) to a UTF-16 offset. */
export function charToOffset(doc: string, chars: number): number {
  let offset = 0;
  for (const c of doc) {
    if (chars-- <= 0) break;
    offset += c.length;
  }
  return offset;
}
