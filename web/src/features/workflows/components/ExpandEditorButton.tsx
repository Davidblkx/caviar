import { lazy, Suspense, useState } from "react";
import { Maximize2 } from "lucide-react";
import type { ExpressionEditorModalProps } from "./ExpressionEditorModal.tsx";

// CodeMirror is only downloaded when an editor is first opened.
const ExpressionEditorModal = lazy(() => import("./ExpressionEditorModal.tsx"));

/** Opens a field in the full editor; sits next to the `{ } Var` picker. */
export default function ExpandEditorButton(props: Omit<ExpressionEditorModalProps, "onClose">) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="flex h-6 shrink-0 items-center rounded border border-subtle px-1.5 text-muted hover:bg-hover hover:text-bright"
        title="Open in full editor"
        aria-label="Open full editor"
      >
        <Maximize2 className="size-3" aria-hidden />
      </button>
      {open && (
        <Suspense fallback={null}>
          <ExpressionEditorModal {...props} onClose={() => setOpen(false)} />
        </Suspense>
      )}
    </>
  );
}
