// Marks a `for_each` child job in job lists.

import { CornerDownRight } from "lucide-react";

export default function SubJobBadge({ index }: { index?: number | null }) {
  return (
    <span
      className="mr-1.5 inline-flex items-center gap-0.5 rounded border border-subtle bg-elevated px-1 align-[1px] text-[10px] font-medium text-muted"
      title="Sub-job started by a for_each step"
    >
      <CornerDownRight className="size-2.5" aria-hidden />
      Sub-job{index != null && <span className="font-mono"> #{index + 1}</span>}
    </span>
  );
}
