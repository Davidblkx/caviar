import { useEffect, useId, useRef, type FormEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";
import { useOverlayLayer } from "./overlay.ts";

/**
 * Side panel form: slides over the right edge, full width on narrow screens. Escape or a
 * backdrop click closes it; the body is a form so Enter submits. Rendered into `document.body`
 * so it can open from inside a modal or another drawer (Escape then closes only this one).
 */
export default function Drawer({
  title,
  onClose,
  onSubmit,
  children,
  footer,
  width = "max-w-md",
}: {
  title: ReactNode;
  onClose: () => void;
  onSubmit?: () => void;
  children: ReactNode;
  footer?: ReactNode;
  width?: string;
}) {
  const titleId = useId();
  const panel = useRef<HTMLFormElement>(null);
  useOverlayLayer(onClose);
  // Focus once on open (not on every parent re-render).
  useEffect(() => {
    panel.current?.querySelector<HTMLElement>("input, select, textarea")?.focus();
  }, []);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    // React events bubble through portals: keep an outer drawer's form from submitting too.
    e.stopPropagation();
    onSubmit?.();
  };
  return createPortal(
    <div
      className="fixed inset-0 z-50 flex justify-end bg-black/50"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <form
        ref={panel}
        onSubmit={submit}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        noValidate
        className={`flex h-full w-full flex-col border-l border-strong bg-surface shadow-2xl ${width}`}
      >
        <header className="flex h-12 shrink-0 items-center justify-between border-b border-subtle px-4">
          <h2 id={titleId} className="font-semibold text-bright">
            {title}
          </h2>
          <button type="button" onClick={onClose} aria-label="Close" className="text-muted hover:text-bright">
            <X className="size-4" />
          </button>
        </header>
        <div className="min-h-0 flex-1 overflow-auto p-4">{children}</div>
        {footer && <footer className="flex shrink-0 justify-end gap-2 border-t border-subtle px-4 py-3">{footer}</footer>}
      </form>
    </div>,
    document.body,
  );
}
