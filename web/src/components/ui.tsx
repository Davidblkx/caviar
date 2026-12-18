// Small shared building blocks in the Zed OneDark look (colors come from theme tokens).

import { useEffect, useId, useRef, type ButtonHTMLAttributes, type ReactNode } from "react";
import { AlertTriangle, Loader2, X, type LucideIcon } from "lucide-react";
import { errorMessage } from "../api/client.ts";
import { useOverlayLayer } from "./overlay.ts";

type Variant = "primary" | "secondary" | "danger" | "success" | "ghost";

const VARIANTS: Record<Variant, string> = {
  primary: "bg-accent-blue text-canvas hover:opacity-90",
  secondary: "border border-strong bg-elevated text-bright hover:bg-hover",
  danger: "bg-accent-red text-canvas hover:opacity-90",
  success: "bg-accent-green text-canvas hover:opacity-90",
  ghost: "text-primary hover:bg-hover hover:text-bright",
};

export function Button({
  variant = "secondary",
  size = "md",
  icon: Icon,
  busy,
  children,
  className = "",
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: Variant;
  size?: "sm" | "md";
  icon?: LucideIcon;
  busy?: boolean;
}) {
  const sizing = size === "sm" ? "h-7 px-2 text-xs gap-1.5" : "h-8 px-3 text-[13px] gap-2";
  return (
    <button
      type="button"
      {...rest}
      disabled={rest.disabled || busy}
      className={`inline-flex shrink-0 items-center justify-center rounded font-medium whitespace-nowrap transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${sizing} ${VARIANTS[variant]} ${className}`}
    >
      {busy ? (
        <Loader2 className="size-3.5 animate-spin" aria-hidden />
      ) : (
        Icon && <Icon className="size-3.5" aria-hidden />
      )}
      {children}
    </button>
  );
}

export function Card({
  title,
  actions,
  children,
  className = "",
  bodyClassName = "p-4",
}: {
  title?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  className?: string;
  bodyClassName?: string;
}) {
  return (
    <section className={`flex min-w-0 flex-col rounded-md border border-subtle bg-surface ${className}`}>
      {(title || actions) && (
        <header className="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-subtle px-4">
          <h2 className="truncate text-[13px] font-semibold text-bright">{title}</h2>
          {actions && <div className="flex items-center gap-2">{actions}</div>}
        </header>
      )}
      <div className={`min-h-0 min-w-0 flex-1 ${bodyClassName}`}>{children}</div>
    </section>
  );
}

export function Spinner({ label = "Loading…" }: { label?: string }) {
  return (
    <div className="flex items-center gap-2 p-4 text-muted" role="status">
      <Loader2 className="size-4 animate-spin" aria-hidden />
      <span>{label}</span>
    </div>
  );
}

export function ErrorBanner({ error, onRetry }: { error: unknown; onRetry?: () => void }) {
  return (
    <div
      role="alert"
      className="flex items-start gap-2 rounded border border-accent-red/40 bg-accent-red/10 p-3 text-sm text-accent-red"
    >
      <AlertTriangle className="mt-0.5 size-4 shrink-0" aria-hidden />
      <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{errorMessage(error)}</span>
      {onRetry && (
        <button type="button" onClick={onRetry} className="underline hover:no-underline">
          Retry
        </button>
      )}
    </div>
  );
}

export function EmptyState({ children }: { children: ReactNode }) {
  return <p className="p-4 text-center text-sm text-muted">{children}</p>;
}

const inputBase =
  "rounded border border-strong bg-canvas px-2.5 text-[13px] text-bright outline-none placeholder:text-muted focus:border-accent-blue disabled:opacity-60";

export const inputClass = `h-8 w-full ${inputBase}`;

/**
 * `inputClass` plus extra classes. The default height and full width are left out when
 * `extra` sets its own, since Tailwind does not let a later class override an earlier one.
 */
export function inputCls(extra: string): string {
  const height = /(^|\s)h-/.test(extra) ? "" : "h-8 ";
  const width = /(^|\s)(w-|flex-|min-w-)/.test(extra) ? "" : "w-full ";
  return `${height}${width}${inputBase} ${extra}`;
}

export const textareaClass =
  "w-full rounded border border-strong bg-canvas px-2.5 py-2 font-mono text-xs text-bright outline-none placeholder:text-muted focus:border-accent-blue";

export function Field({
  label,
  hint,
  error,
  children,
  required,
}: {
  label: ReactNode;
  hint?: ReactNode;
  error?: ReactNode;
  children: ReactNode;
  required?: boolean;
}) {
  return (
    <label className="flex min-w-0 flex-col gap-1 text-[13px]">
      <span className="text-muted">
        {label}
        {required && <span className="text-accent-red"> *</span>}
      </span>
      {children}
      {error ? (
        <span className="text-xs text-accent-red">{error}</span>
      ) : (
        hint && <span className="text-xs text-muted">{hint}</span>
      )}
    </label>
  );
}

export function Modal({
  title,
  onClose,
  children,
  footer,
  width = "max-w-lg",
}: {
  title: ReactNode;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  width?: string;
}) {
  const titleId = useId();
  const panel = useRef<HTMLDivElement>(null);
  useOverlayLayer(onClose);
  // Focus once on open (not on every parent re-render).
  useEffect(() => {
    panel.current?.focus();
  }, []);
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={panel}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={`flex max-h-[90vh] w-full flex-col rounded-md border border-strong bg-surface shadow-2xl outline-none ${width}`}
      >
        <header className="flex h-11 shrink-0 items-center justify-between border-b border-subtle px-4">
          <h2 id={titleId} className="font-semibold text-bright">
            {title}
          </h2>
          <button type="button" onClick={onClose} aria-label="Close" className="text-muted hover:text-bright">
            <X className="size-4" />
          </button>
        </header>
        <div className="min-h-0 flex-1 overflow-auto p-4">{children}</div>
        {footer && (
          <footer className="flex shrink-0 justify-end gap-2 border-t border-subtle px-4 py-3">{footer}</footer>
        )}
      </div>
    </div>
  );
}

export function Tabs<T extends string>({
  tabs,
  value,
  onChange,
  className = "",
}: {
  tabs: { id: T; label: ReactNode }[];
  value: T;
  onChange: (id: T) => void;
  className?: string;
}) {
  return (
    <div role="tablist" className={`flex gap-1 border-b border-subtle ${className}`}>
      {tabs.map((tab) => (
        <button
          key={tab.id}
          type="button"
          role="tab"
          aria-selected={tab.id === value}
          onClick={() => onChange(tab.id)}
          className={`-mb-px flex h-9 items-center gap-1.5 border-b-2 px-3 text-[13px] whitespace-nowrap transition-colors ${
            tab.id === value
              ? "border-accent-blue text-bright"
              : "border-transparent text-muted hover:text-bright"
          }`}
        >
          {tab.label}
        </button>
      ))}
    </div>
  );
}

/** A few mutually exclusive choices side by side. */
export function SegmentedControl<T extends string>({
  label,
  options,
  value,
  onChange,
}: {
  /** Accessible name of the group. */
  label: string;
  options: readonly { value: T; label: string }[];
  value: T;
  onChange: (value: T) => void;
}) {
  return (
    <div className="flex gap-1 self-start rounded border border-subtle bg-canvas p-0.5" role="group" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          aria-pressed={value === o.value}
          onClick={() => onChange(o.value)}
          className={`rounded px-3 py-1 text-[12px] ${value === o.value ? "bg-elevated font-medium text-bright" : "text-muted hover:text-bright"}`}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function JsonView({ value, className = "" }: { value: unknown; className?: string }) {
  const text = value === undefined ? "—" : JSON.stringify(value, null, 2);
  return (
    <pre
      className={`overflow-auto rounded border border-subtle bg-canvas p-3 font-mono text-xs leading-relaxed text-primary ${className}`}
    >
      {text}
    </pre>
  );
}

/** A thin horizontal progress bar; turns amber at 80% and red above 100%. */
/** Budget-style meter: green below 75 %, amber up to 100 %, red at or over the limit. */
export function ProgressBar({ percent, label }: { percent: number; label?: string }) {
  const color = percent >= 100 ? "bg-accent-red" : percent >= 75 ? "bg-accent-amber" : "bg-accent-green";
  return (
    <div
      className="h-1.5 w-full overflow-hidden rounded-full bg-elevated"
      role="meter"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(Math.min(100, Math.max(0, percent)))}
      aria-label={label}
    >
      <div className={`h-full rounded-full ${color}`} style={{ width: `${Math.min(100, Math.max(0, percent))}%` }} />
    </div>
  );
}
