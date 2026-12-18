import { humanize } from "../lib/format.ts";

type Tone = "green" | "blue" | "amber" | "red" | "purple" | "cyan" | "muted";

/** Colors for every status the API returns: jobs, history, workflows, invoices, packages, events. */
const TONES: Record<string, Tone> = {
  // jobs
  ready: "cyan",
  running: "blue",
  debug_paused: "amber",
  waiting_user: "amber",
  waiting_retry: "purple",
  waiting_time: "purple",
  waiting_children: "blue",
  failed: "red",
  // history
  completed: "green",
  cancelled: "muted",
  // workflows
  active: "green",
  inactive: "muted",
  invalid: "red",
  // invoices
  undefined: "muted",
  unpaid: "amber",
  partially_paid: "cyan",
  paid: "green",
  overdue: "red",
  // packages
  ordered: "muted",
  shipped: "cyan",
  in_transit: "blue",
  out_for_delivery: "purple",
  delivered: "green",
  // events
  upcoming: "blue",
  attended: "green",
};

const CLASSES: Record<Tone, string> = {
  green: "bg-accent-green/15 text-accent-green border-accent-green/30",
  blue: "bg-accent-blue/15 text-accent-blue border-accent-blue/30",
  amber: "bg-accent-amber/15 text-accent-amber border-accent-amber/30",
  red: "bg-accent-red/15 text-accent-red border-accent-red/30",
  purple: "bg-accent-purple/15 text-accent-purple border-accent-purple/30",
  cyan: "bg-accent-cyan/15 text-accent-cyan border-accent-cyan/30",
  muted: "bg-elevated text-muted border-subtle",
};

/** Labels that differ from the humanized status. */
const LABELS: Record<string, string> = {
  debug_paused: "Paused",
  waiting_children: "Waiting for sub-jobs",
  unpaid: "Not Paid",
};

/** Human label for a status, as shown in badges, filters and selects. */
export const statusLabel = (status: string) => LABELS[status] ?? humanize(status);

export default function StatusBadge({ status, label }: { status: string; label?: string }) {
  const tone = TONES[status] ?? "muted";
  return (
    <span
      className={`inline-flex h-5 items-center gap-1 rounded-full border px-2 text-[11px] font-medium whitespace-nowrap ${CLASSES[tone]}`}
    >
      {(status === "running" || status === "waiting_children") && <span className="size-1.5 animate-pulse rounded-full bg-current" aria-hidden />}
      {label ?? statusLabel(status)}
    </span>
  );
}
