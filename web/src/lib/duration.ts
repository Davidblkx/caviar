// Durations typed as `30m`, `24h` or `1h 30m`, stored as integer seconds.

/** 100 years: keeps absurd inputs from overflowing server timestamps. */
export const MAX_DURATION_SECS = 3_155_760_000;

export type ParseDurationResult = { ok: true; seconds: number | undefined } | { ok: false; error: string };

const UNITS: [names: string[], seconds: number][] = [
  [["s", "sec", "secs", "second", "seconds"], 1],
  [["m", "min", "mins", "minute", "minutes"], 60],
  [["h", "hr", "hrs", "hour", "hours"], 3600],
  [["d", "day", "days"], 86_400],
  [["w", "wk", "wks", "week", "weeks"], 604_800],
];
const UNIT_SECONDS = new Map(UNITS.flatMap(([names, seconds]) => names.map((n) => [n, seconds] as const)));

const PLAIN_SECONDS = /^\d+$/;
const DURATION = /^(?:\d+(?:\.\d+)?\s*[a-z]+\s*)+$/i;
const TOKEN = /(\d+(?:\.\d+)?)\s*([a-z]+)/gi;

const SYNTAX_ERROR = { ok: false, error: "Use e.g. 30s, 15m, 24h, 7d, 1h 30m, or seconds" } as const;

/** Parses shorthand or plain seconds. An empty string is valid and means "not set". */
export function parseDurationSeconds(raw: string): ParseDurationResult {
  const text = raw.trim();
  if (text === "") return { ok: true, seconds: undefined };

  let total = 0;
  if (PLAIN_SECONDS.test(text)) {
    total = Number(text);
  } else {
    if (!DURATION.test(text)) return SYNTAX_ERROR;
    for (const [, amount, unit] of text.matchAll(TOKEN)) {
      const multiplier = UNIT_SECONDS.get(unit?.toLowerCase() ?? "");
      if (multiplier === undefined) return SYNTAX_ERROR;
      total += Number(amount) * multiplier;
    }
  }
  const seconds = Math.round(total);
  if (!Number.isFinite(seconds) || seconds > MAX_DURATION_SECS) return { ok: false, error: "Duration is too large" };
  return { ok: true, seconds };
}

/** `5400` → `1h 30m`. The result parses back to the same number of seconds. */
export function formatDurationSeconds(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return "0s";
  let rest = Math.trunc(seconds);
  const parts: string[] = [];
  for (const [unit, size] of [
    ["d", 86_400],
    ["h", 3600],
    ["m", 60],
    ["s", 1],
  ] as const) {
    const n = Math.floor(rest / size);
    if (n > 0) parts.push(`${n}${unit}`);
    rest %= size;
  }
  return parts.join(" ") || "0s";
}

/** What `raw` was understood as: `24h` → `= 86,400 s`, `86400` → `= 1d · 86,400 s`. */
export function formatSecondsReadout(raw: string, seconds: number): string {
  const count = `${seconds.toLocaleString("en-US")} s`;
  return PLAIN_SECONDS.test(raw.trim()) && seconds >= 60
    ? `= ${formatDurationSeconds(seconds)} · ${count}`
    : `= ${count}`;
}
