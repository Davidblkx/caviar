import { useState } from "react";
import {
  formatDurationHours,
  formatDurationSeconds,
  formatHoursReadout,
  formatSecondsReadout,
  parseDurationHours,
  parseDurationSeconds,
} from "../lib/duration.ts";
import { inputCls } from "./ui.tsx";

export type DurationUnit = "seconds" | "hours";

type Parsed = { ok: true; value: number | undefined } | { ok: false; error: string };

const UNITS: Record<
  DurationUnit,
  {
    parse: (raw: string) => Parsed;
    format: (value: number) => string;
    readout: (raw: string, value: number) => string;
    emptyError: string;
  }
> = {
  seconds: {
    parse: (raw) => {
      const parsed = parseDurationSeconds(raw);
      return parsed.ok ? { ok: true, value: parsed.seconds } : parsed;
    },
    format: formatDurationSeconds,
    readout: formatSecondsReadout,
    emptyError: "Enter a duration (e.g. 30s, 5m)",
  },
  hours: {
    parse: (raw) => {
      const parsed = parseDurationHours(raw);
      return parsed.ok ? { ok: true, value: parsed.hours } : parsed;
    },
    format: formatDurationHours,
    readout: formatHoursReadout,
    emptyError: "Enter a duration (e.g. 12h, 3d, 1w)",
  },
};

export interface DurationInputProps {
  /** Stored duration as an integer number of `unit`, or undefined when empty. */
  value: number | undefined;
  onChange: (value: number | undefined) => void;
  /** What `value` counts. Hours accept whole hours, days and weeks only. */
  unit?: DurationUnit;
  /** When false, clearing the input shows an error instead of emitting undefined. */
  allowEmpty?: boolean;
  disabled?: boolean;
  placeholder?: string;
  ariaLabel?: string;
  /** Extra classes for the input (e.g. "h-7" in compact grids). */
  inputClassName?: string;
}

function textFor(value: number | undefined, unit: DurationUnit): string {
  if (value === undefined) return "";
  // A stored value the helper cannot express (e.g. negative) is shown as it is.
  return Number.isInteger(value) && value >= 0 ? UNITS[unit].format(value) : String(value);
}

/** A duration typed as `30m`, `24h`, `1h 30m` or a plain number, stored in `unit`. */
export default function DurationInput({
  value,
  onChange,
  unit = "seconds",
  allowEmpty = true,
  disabled,
  placeholder,
  ariaLabel,
  inputClassName = "",
}: DurationInputProps) {
  const [text, setText] = useState(() => textFor(value, unit));
  const [error, setError] = useState<string | null>(null);

  // Follow changes made elsewhere, but keep what was typed ("24h") when it already means `value`.
  const [seenValue, setSeenValue] = useState(value);
  // What was stored when editing began, put back while the text is invalid.
  const [focusValue, setFocusValue] = useState(value);
  if (value !== seenValue) {
    setSeenValue(value);
    const typed = UNITS[unit].parse(text);
    if (!typed.ok || typed.value !== value) {
      setText(textFor(value, unit));
      setError(null);
      setFocusValue(value);
    }
  }

  const commit = (next: string) => {
    setText(next);
    const parsed = UNITS[unit].parse(next);
    if (!parsed.ok) {
      setError(parsed.error);
      // Typing "30m" as hours passes through a valid "30", which must not stay stored.
      if (value !== focusValue) {
        setSeenValue(focusValue);
        onChange(focusValue);
      }
      return;
    }
    if (parsed.value === undefined && !allowEmpty) return setError(UNITS[unit].emptyError);
    setError(null);
    onChange(parsed.value);
  };

  return (
    <div className="flex min-w-0 flex-col gap-1">
      <input
        type="text"
        spellCheck={false}
        autoComplete="off"
        className={inputCls(`font-mono ${error ? "border-accent-red" : ""} ${inputClassName}`)}
        value={text}
        disabled={disabled}
        placeholder={placeholder}
        aria-label={ariaLabel}
        aria-invalid={!!error}
        onFocus={() => setFocusValue(value)}
        onChange={(e) => commit(e.target.value)}
      />
      {error ? (
        <span className="text-[11px] text-accent-red">{error}</span>
      ) : (
        value !== undefined && (
          <span className="font-mono text-[11px] text-muted">{UNITS[unit].readout(text, value)}</span>
        )
      )}
    </div>
  );
}
