import { useState } from "react";
import { Check, ChevronDown, ChevronRight, Copy } from "lucide-react";
import { useToast } from "../../../components/Toast.tsx";
import { joinRefPath } from "../debugUtils.ts";

/**
 * Interactive collapsible JSON tree for inspecting a node's runtime output.
 * Clicking any key or value copies its Caviar `{{ ... }}` reference to the clipboard.
 */
export default function JsonTreeViewer({
  value,
  rootRef,
  copyEnabled = true,
}: {
  value: unknown;
  rootRef: string;
  copyEnabled?: boolean;
}) {
  const toast = useToast();
  const [copiedPath, setCopiedPath] = useState<string | null>(null);

  const copyRef = (segments: (string | number)[]) => {
    if (!copyEnabled) return;
    const expr = `{{${joinRefPath(rootRef, segments)}}}`;
    void navigator.clipboard.writeText(expr).then(
      () => {
        setCopiedPath(expr);
        toast({ kind: "success", message: `Copied ${expr}` });
        window.setTimeout(() => setCopiedPath((prev) => (prev === expr ? null : prev)), 1500);
      },
      () => {
        toast({ kind: "error", message: "Could not copy to clipboard" });
      },
    );
  };

  return (
    <div className="rounded border border-subtle bg-canvas p-2 font-mono text-[12px] leading-relaxed">
      <TreeNode
        label={null}
        value={value}
        segments={[]}
        depth={0}
        rootRef={rootRef}
        copyEnabled={copyEnabled}
        copiedPath={copiedPath}
        onCopy={copyRef}
      />
    </div>
  );
}

function TreeNode({
  label,
  value,
  segments,
  depth,
  rootRef,
  copyEnabled,
  copiedPath,
  onCopy,
}: {
  label: string | number | null;
  value: unknown;
  segments: (string | number)[];
  depth: number;
  rootRef: string;
  copyEnabled: boolean;
  copiedPath: string | null;
  onCopy: (segments: (string | number)[]) => void;
}) {
  const isArr = Array.isArray(value);
  const isObj = typeof value === "object" && value !== null && !isArr;
  const isContainer = isArr || isObj;
  const entries: [string | number, unknown][] = isArr
    ? value.map((v, i) => [i, v])
    : isObj
      ? Object.entries(value as Record<string, unknown>)
      : [];
  const [open, setOpen] = useState(depth < 2 && entries.length <= 25);

  const expr = `{{${joinRefPath(rootRef, segments)}}}`;
  const isCopied = copiedPath === expr;

  return (
    <div>
      <div className="group flex items-baseline gap-1.5 rounded px-1 py-0.5 hover:bg-hover/60">
        {isContainer && entries.length > 0 ? (
          <button
            type="button"
            onClick={() => setOpen((o) => !o)}
            className="flex size-4 shrink-0 items-center justify-center text-muted hover:text-bright"
            aria-label={open ? "Collapse" : "Expand"}
          >
            {open ? <ChevronDown className="size-3" /> : <ChevronRight className="size-3" />}
          </button>
        ) : (
          <span className="inline-block size-4 shrink-0" />
        )}

        {label !== null && (
          <span className="shrink-0 text-accent-cyan">
            {typeof label === "number" ? `[${label}]` : label}
            <span className="text-muted">:</span>
          </span>
        )}

        {isContainer ? (
          <span className="text-muted">
            {isArr
              ? entries.length === 0
                ? "[]"
                : `Array(${entries.length})`
              : entries.length === 0
                ? "{}"
                : `{${entries.length} ${entries.length === 1 ? "key" : "keys"}}`}
          </span>
        ) : (
          <PrimitiveValue value={value} />
        )}

        {copyEnabled && (
          <button
            type="button"
            onClick={() => onCopy(segments)}
            className={`ml-auto flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[10px] transition-opacity ${
              isCopied
                ? "bg-accent-green/20 text-accent-green opacity-100"
                : "text-muted opacity-0 group-hover:opacity-100 hover:bg-elevated hover:text-bright"
            }`}
            title={`Copy ${expr}`}
          >
            {isCopied ? <Check className="size-3" /> : <Copy className="size-3" />}
            <span>{isCopied ? "Copied" : expr}</span>
          </button>
        )}
      </div>

      {isContainer && open && entries.length > 0 && (
        <div className="ml-3 border-l border-subtle/70 pl-2">
          {entries.map(([key, child]) => (
            <TreeNode
              key={String(key)}
              label={key}
              value={child}
              segments={[...segments, key]}
              depth={depth + 1}
              rootRef={rootRef}
              copyEnabled={copyEnabled}
              copiedPath={copiedPath}
              onCopy={onCopy}
            />
          ))}
        </div>
      )}
    </div>
  );
}

function PrimitiveValue({ value }: { value: unknown }) {
  if (value === null) return <span className="text-muted italic">null</span>;
  if (typeof value === "boolean") return <span className="text-accent-purple">{String(value)}</span>;
  if (typeof value === "number") return <span className="text-accent-amber">{String(value)}</span>;
  if (typeof value === "string") {
    return <span className="break-all whitespace-pre-wrap text-accent-green">{JSON.stringify(value)}</span>;
  }
  return <span className="text-primary">{String(value)}</span>;
}
