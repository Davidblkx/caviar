// Durations typed as `30m`, `24h` or `1h 30m`, stored as integer seconds, or as whole hours
// (`12h`, `3d`, `1w`) stored as integer hours.

/** 100 years: keeps absurd inputs from overflowing server timestamps. */
export const MAX_DURATION_SECS = 3_155_760_000;

export const MAX_DURATION_HOURS = Math.floor(MAX_DURATION_SECS / 3600);

export type ParseDurationResult = { ok: true; seconds: number | undefined } | { ok: false; error: string };
export type ParseDurationHoursResult = { ok: true; hours: number | undefined } | { ok: false; error: string };

const UNITS: [names: string[], seconds: number][] = [
  [["s", "sec", "secs", "second", "seconds"], 1],
  [["m", "min", "mins", "minute", "minutes"], 60],
  [["h", "hr", "hrs", "hour", "hours"], 3600],
  [["d", "day", "days"], 86_400],
  [["w", "wk", "wks", "week", "weeks"], 604_800],
];
const UNIT_SECONDS = new Map(UNITS.flatMap(([names, seconds]) => names.map((n) => [n, seconds] as const)));
const UNIT_HOURS = new Map([...UNIT_SECONDS].filter(([, s]) => s >= 3600).map(([name, s]) => [name, s / 3600]));

const PLAIN_INT = /^\d+$/;
const DURATION = /^(?:\d+(?:\.\d+)?\s*[a-z]+\s*)+$/i;
const TOKEN = /(\d+(?:\.\d+)?)\s*([a-z]+)/gi;

const SYNTAX_ERROR = { ok: false, error: "Use e.g. 30s, 15m, 24h, 7d, 1h 30m, or seconds" } as const;
const HOURS_SYNTAX_ERROR = { ok: false, error: "Use whole hours, days or weeks (e.g. 12h, 3d, 1w)" } as const;
const TOO_LARGE = { ok: false, error: "Duration is too large" } as const;

/** Adds up a plain integer or shorthand tokens. `null` when the text or one of its units is not accepted. */
function sumDuration(text: string, units: Map<string, number>): number | null {
  if (PLAIN_INT.test(text)) return Number(text);
  if (!DURATION.test(text)) return null;
  let total = 0;
  for (const [, amount, unit] of text.matchAll(TOKEN)) {
    const multiplier = units.get(unit?.toLowerCase() ?? "");
    if (multiplier === undefined) return null;
    total += Number(amount) * multiplier;
  }
  return total;
}

/** `[["d", 24], ["h", 1]]` and `36` → `1d 12h`. */
function formatParts(value: number, units: readonly (readonly [unit: string, size: number])[]): string {
  let rest = Math.trunc(value);
  const parts: string[] = [];
  for (const [unit, size] of units) {
    const n = Math.floor(rest / size);
    if (n > 0) parts.push(`${n}${unit}`);
    rest %= size;
  }
  return parts.join(" ");
}

/** Parses shorthand or plain seconds. An empty string is valid and means "not set". */
export function parseDurationSeconds(raw: string): ParseDurationResult {
  const text = raw.trim();
  if (text === "") return { ok: true, seconds: undefined };

  const total = sumDuration(text, UNIT_SECONDS);
  if (total === null) return SYNTAX_ERROR;
  const seconds = Math.round(total);
  if (!Number.isFinite(seconds) || seconds > MAX_DURATION_SECS) return TOO_LARGE;
  return { ok: true, seconds };
}

/** Parses shorthand or plain hours. Minutes, seconds and fractions of an hour are errors, never rounded. */
export function parseDurationHours(raw: string): ParseDurationHoursResult {
  const text = raw.trim();
  if (text === "") return { ok: true, hours: undefined };

  const total = sumDuration(text, UNIT_HOURS);
  if (total === null) return HOURS_SYNTAX_ERROR;
  const hours = Math.round(total);
  if (!Number.isFinite(hours) || hours > MAX_DURATION_HOURS) return TOO_LARGE;
  // The tolerance only absorbs float error: 0.7d + 0.3d is a whole day.
  if (Math.abs(total - hours) > 1e-9) return { ok: false, error: "Use whole hours (e.g. 12h, 3d, 1w)" };
  return { ok: true, hours };
}

/** `5400` → `1h 30m`. The result parses back to the same number of seconds. */
export function formatDurationSeconds(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return "0s";
  const units = [
    ["d", 86_400],
    ["h", 3600],
    ["m", 60],
    ["s", 1],
  ] as const;
  return formatParts(seconds, units) || "0s";
}

/** `36` → `1d 12h`. The result parses back to the same number of hours. */
export function formatDurationHours(hours: number): string {
  if (!Number.isFinite(hours) || hours <= 0) return "0h";
  const units = [
    ["d", 24],
    ["h", 1],
  ] as const;
  return formatParts(hours, units) || "0h";
}

/** What `raw` was understood as: `24h` → `= 86,400 s`, `86400` → `= 1d · 86,400 s`. */
export function formatSecondsReadout(raw: string, seconds: number): string {
  const count = `${seconds.toLocaleString("en-US")} s`;
  return PLAIN_INT.test(raw.trim()) && seconds >= 60
    ? `= ${formatDurationSeconds(seconds)} · ${count}`
    : `= ${count}`;
}

/** What `raw` was understood as: `3d` → `= 72 h`, `72` → `= 3d · 72 h`. */
export function formatHoursReadout(raw: string, hours: number): string {
  const count = `${hours.toLocaleString("en-US")} h`;
  return PLAIN_INT.test(raw.trim()) && hours >= 24 ? `= ${formatDurationHours(hours)} · ${count}` : `= ${count}`;
}
