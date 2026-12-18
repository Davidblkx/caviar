import { useState } from "react";
import { formatDurationSeconds, formatSecondsReadout, parseDurationSeconds } from "../lib/duration.ts";
import { inputCls } from "./ui.tsx";

export interface DurationInputProps {
  /** Stored duration in integer seconds, or undefined when empty. */
  value: number | undefined;
  onChange: (seconds: number | undefined) => void;
  /** When false, clearing the input shows an error instead of emitting undefined. */
  allowEmpty?: boolean;
  disabled?: boolean;
  placeholder?: string;
  ariaLabel?: string;
  /** Extra classes for the input (e.g. "h-7" in compact grids). */
  inputClassName?: string;
}

function textFor(value: number | undefined): string {
  if (value === undefined) return "";
  // A stored value the helper cannot express (e.g. negative) is shown as it is.
  return Number.isInteger(value) && value >= 0 ? formatDurationSeconds(value) : String(value);
}

/** A duration typed as `30m`, `24h`, `1h 30m` or plain seconds, stored as seconds. */
export default function DurationInput({
  value,
  onChange,
  allowEmpty = true,
  disabled,
  placeholder,
  ariaLabel,
  inputClassName = "",
}: DurationInputProps) {
  const [text, setText] = useState(() => textFor(value));
  const [error, setError] = useState<string | null>(null);

  // Follow changes made elsewhere, but keep what was typed ("24h") when it already means `value`.
  const [seenValue, setSeenValue] = useState(value);
  if (value !== seenValue) {
    setSeenValue(value);
    const typed = parseDurationSeconds(text);
    if (!typed.ok || typed.seconds !== value) {
      setText(textFor(value));
      setError(null);
    }
  }

  const commit = (next: string) => {
    setText(next);
    const parsed = parseDurationSeconds(next);
    if (!parsed.ok) return setError(parsed.error);
    if (parsed.seconds === undefined && !allowEmpty) return setError("Enter a duration (e.g. 30s, 5m)");
    setError(null);
    onChange(parsed.seconds);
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
        onChange={(e) => commit(e.target.value)}
      />
      {error ? (
        <span className="text-[11px] text-accent-red">{error}</span>
      ) : (
        value !== undefined && (
          <span className="font-mono text-[11px] text-muted">{formatSecondsReadout(text, value)}</span>
        )
      )}
    </div>
  );
}
