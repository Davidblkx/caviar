import { useEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { Search } from "lucide-react";
import type { NodeCatalogEntry } from "../../../api/types.ts";
import { useOverlayLayer } from "../../../components/overlay.ts";
import { inputCls } from "../../../components/ui.tsx";
import { CATEGORY_META, groupNodes } from "../studioContext.ts";

const WIDTH = 320;
const MAX_HEIGHT = 380;
const PADDING = 12;

/** Beside the anchor, kept on screen; without one, centered a little above the middle. */
function panelStyle(anchor: { x: number; y: number } | null): CSSProperties {
  const maxLeft = window.innerWidth - WIDTH - PADDING;
  const maxTop = window.innerHeight - MAX_HEIGHT - PADDING;
  return {
    width: WIDTH,
    maxHeight: MAX_HEIGHT,
    left: Math.max(PADDING, anchor ? Math.min(anchor.x + 8, maxLeft) : (window.innerWidth - WIDTH) / 2),
    top: anchor ? Math.max(PADDING, Math.min(anchor.y - 16, maxTop)) : Math.max(64, (window.innerHeight - MAX_HEIGHT) / 3),
  };
}

/** Searchable node list opened on the canvas; ↑/↓ and Enter pick, Escape closes. */
export default function NodePickerPopover({
  catalog,
  anchor,
  contextLabel,
  excludeStart = false,
  onSelect,
  onClose,
}: {
  catalog: NodeCatalogEntry[];
  /** Screen point to open beside, or `null` to center. */
  anchor: { x: number; y: number } | null;
  contextLabel?: string;
  /** Leave out `start`, which has no input to connect to. */
  excludeStart?: boolean;
  onSelect: (nodeKey: string) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const style = useMemo(() => panelStyle(anchor), [anchor]);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  useOverlayLayer(onClose);

  const groups = useMemo(
    () => groupNodes(excludeStart ? catalog.filter((n) => n.key !== "start") : catalog, query),
    [catalog, excludeStart, query],
  );
  // In visual order, so the arrow keys move across categories.
  const flat = useMemo(() => groups.flatMap((g) => g.nodes), [groups]);
  const indexByKey = useMemo(() => new Map(flat.map((n, i) => [n.key, i])), [flat]);
  const safeIndex = flat.length === 0 ? 0 : Math.min(activeIndex, flat.length - 1);
  const activeKey = flat[safeIndex]?.key;

  useEffect(() => input.current?.focus(), []);

  const move = (step: number) => {
    if (flat.length === 0) return;
    const next = (safeIndex + step + flat.length) % flat.length;
    setActiveIndex(next);
    list.current?.querySelector(`[data-node-key="${CSS.escape(flat[next]!.key)}"]`)?.scrollIntoView({ block: "nearest" });
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      move(e.key === "ArrowDown" ? 1 : -1);
    } else if (e.key === "Enter" && activeKey) {
      e.preventDefault();
      onSelect(activeKey);
    }
  };

  return createPortal(
    <div
      className="fixed inset-0 z-50"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={contextLabel ?? "Add node"}
        tabIndex={-1}
        onKeyDown={onKeyDown}
        style={style}
        className="absolute flex flex-col rounded-md border border-strong bg-surface shadow-2xl outline-none"
      >
        <div className="flex flex-col gap-1.5 border-b border-subtle p-2">
          {contextLabel && <p className="truncate px-0.5 text-[11px] text-muted" title={contextLabel}>{contextLabel}</p>}
          <div className="relative">
            <Search className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted" aria-hidden />
            <input
              ref={input}
              className={inputCls("pl-7")}
              placeholder="Search nodes"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setActiveIndex(0);
                list.current?.scrollTo({ top: 0 });
              }}
              role="combobox"
              aria-label="Search nodes"
              aria-expanded
              aria-controls="node-picker-list"
              aria-activedescendant={activeKey && `node-picker-${activeKey}`}
            />
          </div>
        </div>
        <div ref={list} id="node-picker-list" role="listbox" aria-label="Nodes" className="min-h-0 flex-1 overflow-auto p-1">
          {groups.map(({ category, nodes }) => {
            const meta = CATEGORY_META[category];
            const Icon = meta.icon;
            return (
              <div key={category} role="group" aria-label={meta.label} className="mb-1">
                <div className="px-1.5 py-1 text-[11px] font-semibold tracking-wide text-muted uppercase">{meta.label}</div>
                {nodes.map((n) => (
                  <button
                    key={n.key}
                    id={`node-picker-${n.key}`}
                    data-node-key={n.key}
                    type="button"
                    role="option"
                    tabIndex={-1}
                    aria-selected={n.key === activeKey}
                    onMouseMove={() => {
                      const idx = indexByKey.get(n.key);
                      if (idx !== undefined && idx !== safeIndex) setActiveIndex(idx);
                    }}
                    onClick={() => onSelect(n.key)}
                    className={`flex w-full items-start gap-2 rounded px-2 py-1.5 text-left ${n.key === activeKey ? "bg-hover" : ""}`}
                  >
                    <Icon className="mt-0.5 size-3.5 shrink-0" style={{ color: meta.color }} aria-hidden />
                    <span className="min-w-0 flex-1">
                      <span className="flex items-baseline gap-2">
                        <span className="truncate text-[12px] text-bright">{n.name}</span>
                        <span className="truncate font-mono text-[10px] text-muted">{n.key}</span>
                      </span>
                      <span className="block truncate text-[11px] text-muted">{n.description}</span>
                    </span>
                  </button>
                ))}
              </div>
            );
          })}
          {flat.length === 0 && <p className="p-3 text-xs text-muted">No node matches.</p>}
        </div>
        <div className="border-t border-subtle px-2.5 py-1.5 text-[10px] text-muted">↑↓ navigate · ↵ insert · Esc cancel</div>
      </div>
    </div>,
    document.body,
  );
}
