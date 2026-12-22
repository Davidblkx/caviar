// Form controls for `await_input` prompt fields, shared by Action Needed and debug runs.

import type { PromptField } from "../api/types.ts";

/** `YYYY-MM-DD` for `<input type="date">`; blank if the value is not a date. */
function toDateInputValue(value: unknown): string {
  const s = typeof value === "string" ? value.trim() : "";
  return /^\d{4}-\d{2}-\d{2}/.test(s) ? s.slice(0, 10) : "";
}

/**
 * `YYYY-MM-DDTHH:mm` for `<input type="datetime-local">`; blank if the value is not a date
 * and time. Keeps the wall-clock time as written: the server sends defaults in
 * `general.timezone` and reads the answer in it, whatever the browser's time zone.
 */
function toDateTimeLocalValue(value: unknown): string {
  const s = typeof value === "string" ? value.trim() : "";
  return /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/.test(s) ? s.slice(0, 16) : "";
}

/** What the field's control shows before the person edits it. */
export function initialPromptValue(f: PromptField): unknown {
  switch (f.field_type) {
    case "bool":
      return f.default === true || f.default === "true";
    case "date":
      return toDateInputValue(f.default);
    case "datetime":
      return toDateTimeLocalValue(f.default);
    default:
      return f.default ?? "";
  }
}

/** `type` and `step` of the `<input>` for a field that is not a checkbox or select. */
export function promptInputProps(f: PromptField): { type: string; step?: string } {
  switch (f.field_type) {
    case "number":
      return { type: "number", step: "any" };
    case "date":
      return { type: "date" };
    case "datetime":
      return { type: "datetime-local" };
    default:
      return { type: "text" };
  }
}
