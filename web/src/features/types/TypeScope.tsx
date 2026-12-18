import { SegmentedControl } from "../../components/ui.tsx";

/** Whether a type belongs to one workflow or is shared by all. */
export type TypeScope = "local" | "global";

const SCOPES: { value: TypeScope; label: string }[] = [
  { value: "local", label: "This workflow" },
  { value: "global", label: "Global" },
];

/** Chooses who can use a new type. */
export function ScopeToggle({ value, onChange }: { value: TypeScope; onChange: (scope: TypeScope) => void }) {
  return (
    <div className="flex flex-wrap items-center gap-2">
      <SegmentedControl label="Scope" options={SCOPES} value={value} onChange={onChange} />
      <span className="text-[11px] text-muted">
        {value === "local" ? "Only visible in this workflow, and deleted with it." : "Shared by every workflow."}
      </span>
    </div>
  );
}

/** Marks a type that is local to the workflow being edited. */
export function LocalBadge() {
  return (
    <span className="rounded-full border border-subtle bg-elevated px-2 py-0.5 text-[10px] font-semibold tracking-wide text-accent-green uppercase">
      This workflow
    </span>
  );
}
