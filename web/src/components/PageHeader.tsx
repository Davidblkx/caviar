import type { ReactNode } from "react";

/** Top bar of a page: title on the left, page actions on the right. */
export default function PageHeader({ title, actions }: { title: string; actions?: ReactNode }) {
  return (
    <header className="flex h-12 shrink-0 items-center justify-between border-b border-subtle bg-surface px-6">
      <h1 className="text-[15px] font-semibold text-bright">{title}</h1>
      {actions && <div className="flex items-center gap-2">{actions}</div>}
    </header>
  );
}

/** Placeholder body for pages implemented in later milestones. */
export function Placeholder({ milestone, children }: { milestone: string; children: ReactNode }) {
  return (
    <div className="p-6">
      <div className="rounded border border-dashed border-strong bg-surface p-6 text-muted">
        <p>{children}</p>
        <p className="mt-2 font-mono text-xs">Arrives in {milestone}.</p>
      </div>
    </div>
  );
}
