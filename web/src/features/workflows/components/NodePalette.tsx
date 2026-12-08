import { useMemo, useState } from "react";
import { ChevronDown, ChevronRight, Search } from "lucide-react";
import type { NodeCatalogEntry } from "../../../api/types.ts";
import { CATEGORY_META, CATEGORY_ORDER } from "../studioContext.ts";
import { inputClass } from "../../../components/ui.tsx";

export const NODE_DRAG_TYPE = "application/x-caviar-node";

/** Node catalog grouped by category: drag onto the canvas, or click to add. */
export default function NodePalette({
  catalog,
  onAdd,
}: {
  catalog: NodeCatalogEntry[];
  onAdd: (key: string) => void;
}) {
  const [query, setQuery] = useState("");
  const [closed, setClosed] = useState<Set<string>>(new Set());

  const groups = useMemo(() => {
    const q = query.trim().toLowerCase();
    return CATEGORY_ORDER.map((category) => ({
      category,
      nodes: catalog
        .filter((n) => n.category === category)
        .filter((n) => !q || `${n.name} ${n.key} ${n.description}`.toLowerCase().includes(q))
        .sort((a, b) => a.name.localeCompare(b.name)),
    })).filter((g) => g.nodes.length > 0);
  }, [catalog, query]);

  return (
    <div className="flex h-full flex-col">
      <div className="relative border-b border-subtle p-2">
        <Search className="pointer-events-none absolute top-1/2 left-4 size-3.5 -translate-y-1/2 text-muted" aria-hidden />
        <input
          className={`${inputClass} pl-7`}
          placeholder="Search nodes"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          aria-label="Search nodes"
        />
      </div>
      <div className="min-h-0 flex-1 overflow-auto p-1">
        {groups.map(({ category, nodes }) => {
          const meta = CATEGORY_META[category];
          const isOpen = query.trim() !== "" || !closed.has(category);
          return (
            <section key={category} className="mb-1">
              <button
                type="button"
                className="flex h-7 w-full items-center gap-1.5 rounded px-1.5 text-[11px] font-semibold tracking-wide text-muted uppercase hover:text-bright"
                onClick={() =>
                  setClosed((s) => {
                    const next = new Set(s);
                    if (next.has(category)) next.delete(category);
                    else next.add(category);
                    return next;
                  })
                }
                aria-expanded={isOpen}
              >
                {isOpen ? <ChevronDown className="size-3" /> : <ChevronRight className="size-3" />}
                {meta.label}
                <span className="ml-auto font-mono font-normal">{nodes.length}</span>
              </button>
              {isOpen &&
                nodes.map((n) => {
                  const Icon = meta.icon;
                  return (
                    <button
                      key={n.key}
                      type="button"
                      draggable
                      onDragStart={(e) => {
                        e.dataTransfer.setData(NODE_DRAG_TYPE, n.key);
                        e.dataTransfer.effectAllowed = "move";
                      }}
                      onClick={() => onAdd(n.key)}
                      title={`${n.description}\n\nDrag onto the canvas or click to add.`}
                      className="flex w-full cursor-grab items-center gap-2 rounded px-2 py-1.5 text-left hover:bg-hover active:cursor-grabbing"
                    >
                      <Icon className="size-3.5 shrink-0" style={{ color: meta.color }} aria-hidden />
                      <span className="min-w-0 flex-1">
                        <span className="block truncate text-[12px] text-bright">{n.name}</span>
                        <span className="block truncate font-mono text-[10px] text-muted">{n.key}</span>
                      </span>
                    </button>
                  );
                })}
            </section>
          );
        })}
        {groups.length === 0 && <p className="p-3 text-xs text-muted">No node matches.</p>}
      </div>
    </div>
  );
}
