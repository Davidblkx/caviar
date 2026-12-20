import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { CheckCircle2, Info, X, XCircle } from "lucide-react";
import { guardLinkClick } from "../lib/navigationGuard.ts";

type ToastKind = "info" | "success" | "error";

export interface ToastInput {
  kind?: ToastKind;
  message: ReactNode;
  /** Optional in-app link, e.g. `{ to: "/action-needed", label: "Open" }`. */
  link?: { to: string; label: string };
  /** Milliseconds before it disappears; errors stay longer. */
  duration?: number;
}

interface ToastItem extends ToastInput {
  id: number;
}

const ToastContext = createContext<((toast: ToastInput) => void) | null>(null);

const ICONS = { info: Info, success: CheckCircle2, error: XCircle };
const TONES = { info: "text-accent-blue", success: "text-accent-green", error: "text-accent-red" };

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const nextId = useRef(1);

  const dismiss = useCallback((id: number) => setToasts((all) => all.filter((t) => t.id !== id)), []);

  const push = useCallback(
    (toast: ToastInput) => {
      const id = nextId.current++;
      setToasts((all) => [...all.slice(-4), { ...toast, id }]);
      const duration = toast.duration ?? (toast.kind === "error" ? 8000 : 5000);
      window.setTimeout(() => dismiss(id), duration);
    },
    [dismiss],
  );

  const value = useMemo(() => push, [push]);
  return (
    <ToastContext.Provider value={value}>
      {children}
      <div className="pointer-events-none fixed right-4 bottom-4 z-[60] flex w-80 flex-col gap-2" aria-live="polite">
        {toasts.map((t) => {
          const kind = t.kind ?? "info";
          const Icon = ICONS[kind];
          return (
            <div
              key={t.id}
              className="pointer-events-auto flex items-start gap-2 rounded-md border border-strong bg-elevated p-3 text-[13px] text-bright shadow-xl"
            >
              <Icon className={`mt-0.5 size-4 shrink-0 ${TONES[kind]}`} aria-hidden />
              <div className="min-w-0 flex-1">
                <div className="break-words">{t.message}</div>
                {t.link && (
                  <Link
                    to={t.link.to}
                    onClick={(e) => {
                      if (guardLinkClick(e, t.link?.to ?? "")) dismiss(t.id);
                    }}
                    className="mt-1 inline-block text-accent-blue hover:underline"
                  >
                    {t.link.label}
                  </Link>
                )}
              </div>
              <button type="button" onClick={() => dismiss(t.id)} aria-label="Dismiss" className="text-muted hover:text-bright">
                <X className="size-3.5" />
              </button>
            </div>
          );
        })}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast(): (toast: ToastInput) => void {
  const ctx = useContext(ToastContext);
  if (!ctx) throw new Error("useToast must be used inside <ToastProvider>");
  return ctx;
}
