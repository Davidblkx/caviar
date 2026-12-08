import { useState } from "react";
import { Link } from "react-router-dom";
import { Check, Copy, ExternalLink, FileText, PackageCheck, Pencil, Trash2 } from "lucide-react";
import type { Package, PackageStatus } from "../../api/types.ts";
import StatusBadge from "../../components/StatusBadge.tsx";
import { Button, inputCls } from "../../components/ui.tsx";
import { formatDate, formatDateTime, humanize } from "../../lib/format.ts";
import { Pill, UserLabel } from "../finance/common.tsx";
import type { FinanceUser } from "../finance/financeData.ts";
import { STATUSES, isActive, safeUrl } from "./packageModel.ts";

/** One package: what it is, where it is, and the quick actions. */
export default function PackageCardOrRow({
  pkg,
  users,
  today,
  busy,
  onStatus,
  onEdit,
  onDelete,
}: {
  pkg: Package;
  users: Map<string, FinanceUser>;
  today: string;
  busy: string | null;
  onStatus: (status: PackageStatus) => void;
  onEdit: () => void;
  onDelete: () => void;
}) {
  const url = safeUrl(pkg.url);
  const late = isActive(pkg) && !!pkg.expected_delivery && pkg.expected_delivery < today;
  return (
    <li className="flex flex-col gap-3 rounded-md border border-subtle bg-surface p-4 min-[1280px]:flex-row min-[1280px]:items-center">
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <span className="truncate text-[14px] font-medium text-bright">{pkg.description}</span>
          <Pill tone="blue">{pkg.provider}</Pill>
          <StatusBadge status={pkg.status} />
        </div>
        <div className="mt-1.5 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted">
          {pkg.tracking_id && <TrackingId id={pkg.tracking_id} />}
          {url && (
            <a href={url} target="_blank" rel="noopener noreferrer" className="inline-flex items-center gap-1 text-accent-blue hover:underline">
              <ExternalLink className="size-3" aria-hidden /> Track
            </a>
          )}
          {pkg.delivered_at ? (
            <span title={formatDateTime(pkg.delivered_at)}>Delivered {formatDate(pkg.delivered_at)}</span>
          ) : (
            pkg.expected_delivery && (
              <span className={late ? "text-accent-amber" : ""}>
                Expected {formatDate(pkg.expected_delivery)}
                {late && " (late)"}
              </span>
            )
          )}
          {pkg.invoice_id && (
            <Link to={`/finance?tab=invoices&invoice=${pkg.invoice_id}`} className="inline-flex items-center gap-1 hover:text-accent-blue">
              <FileText className="size-3" aria-hidden /> Invoice
            </Link>
          )}
          <UserLabel users={users} id={pkg.user_id} />
        </div>
        {pkg.notes && <p className="mt-1.5 line-clamp-2 text-xs text-primary">{pkg.notes}</p>}
      </div>
      <div className="flex flex-wrap items-center gap-1.5">
        <select
          className={inputCls("h-7 w-40 text-[12px]")}
          value={pkg.status}
          disabled={busy === `status:${pkg.id}`}
          onChange={(e) => onStatus(e.target.value as PackageStatus)}
          aria-label={`Status of ${pkg.description}`}
        >
          {STATUSES.map((s) => <option key={s} value={s}>{humanize(s)}</option>)}
        </select>
        {isActive(pkg) && (
          <Button size="sm" variant="success" icon={PackageCheck} busy={busy === `delivered:${pkg.id}`} onClick={() => onStatus("delivered")}>
            Mark delivered
          </Button>
        )}
        <Button size="sm" variant="ghost" icon={Pencil} onClick={onEdit} aria-label={`Edit ${pkg.description}`} />
        <Button size="sm" variant="ghost" icon={Trash2} busy={busy === `delete:${pkg.id}`} onClick={onDelete} className="hover:text-accent-red" aria-label={`Delete ${pkg.description}`} />
      </div>
    </li>
  );
}

function TrackingId({ id }: { id: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <span className="inline-flex items-center gap-1">
      <code className="font-mono text-primary">{id}</code>
      <button
        type="button"
        onClick={() =>
          void navigator.clipboard.writeText(id).then(
            () => {
              setCopied(true);
              window.setTimeout(() => setCopied(false), 1500);
            },
            () => setCopied(false),
          )
        }
        className="text-muted hover:text-accent-blue"
        aria-label={`Copy tracking id ${id}`}
        title="Copy"
      >
        {copied ? <Check className="size-3 text-accent-green" /> : <Copy className="size-3" />}
      </button>
    </span>
  );
}
