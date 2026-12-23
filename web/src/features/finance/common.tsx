import { inputClass } from "../../components/ui.tsx";
import type { Category, FinanceUser } from "./financeData.ts";

/** `Shared` (no user) or one household user. */
export function UserSelect({
  users,
  value,
  onChange,
  id,
  ariaLabel,
}: {
  users: FinanceUser[];
  value: string | null | undefined;
  onChange: (userId: string | null) => void;
  id?: string;
  ariaLabel?: string;
}) {
  return (
    <select id={id} aria-label={ariaLabel} className={inputClass} value={value ?? ""} onChange={(e) => onChange(e.target.value || null)}>
      <option value="">Shared</option>
      {users.map((u) => (
        <option key={u.id} value={u.id}>
          {u.name}
        </option>
      ))}
    </select>
  );
}

export function UserLabel({ users, id }: { users: Map<string, FinanceUser>; id: string | null | undefined }) {
  if (!id) return <span className="text-muted">Shared</span>;
  return <span>{users.get(id)?.name ?? "Unknown user"}</span>;
}

/** A category name with its color; text stays in theme colors for contrast. */
export function CategoryPill({ category, fallback = "Uncategorized" }: { category?: Category | null; fallback?: string }) {
  if (!category) return <span className="text-xs text-muted">{fallback}</span>;
  return (
    <span className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-subtle bg-elevated px-2 py-0.5 text-[11px] text-primary">
      <span
        className="size-2 shrink-0 rounded-full border border-strong"
        style={{ backgroundColor: category.color ?? "transparent" }}
        aria-hidden
      />
      {category.icon && <span aria-hidden>{category.icon}</span>}
      <span className="truncate">{category.name}</span>
    </span>
  );
}

export function Pill({ children, tone = "muted" }: { children: React.ReactNode; tone?: "muted" | "blue" | "green" | "amber" | "red" | "purple" }) {
  const tones = {
    muted: "border-subtle text-muted",
    blue: "border-accent-blue/50 text-accent-blue",
    green: "border-accent-green/50 text-accent-green",
    amber: "border-accent-amber/50 text-accent-amber",
    red: "border-accent-red/50 text-accent-red",
    purple: "border-accent-purple/50 text-accent-purple",
  };
  return <span className={`inline-flex items-center rounded-full border px-2 py-0.5 text-[11px] whitespace-nowrap ${tones[tone]}`}>{children}</span>;
}

export const confirmDelete = (what: string) => window.confirm(`Delete ${what}? This cannot be undone.`);

/** A field that only applies once ticked. */
export function OptIn({
  label,
  checked,
  onChange,
  disabledReason,
  children,
}: {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabledReason?: string;
  children: React.ReactNode;
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <label className={`flex items-center gap-2 text-[13px] ${disabledReason ? "cursor-not-allowed text-muted" : "cursor-pointer text-bright"}`}>
        <input
          type="checkbox"
          checked={checked}
          disabled={!!disabledReason}
          onChange={(e) => onChange(e.target.checked)}
          className="accent-[var(--accent-blue)]"
        />
        {label}
      </label>
      {disabledReason && <p className="pl-5 text-xs text-accent-amber">{disabledReason}</p>}
      {checked && !disabledReason && <div className="flex flex-col gap-1 pl-5">{children}</div>}
    </div>
  );
}
