import { useEffect, useRef } from "react";
import { Plus, Workflow, X } from "lucide-react";

export interface WorkflowTab {
  id: string;
  title: string;
  dirty: boolean;
}

const TAB = "flex h-full shrink-0 items-center border-x text-[12px] transition-colors";
const ACTIVE = "border-subtle bg-surface text-bright";
const INACTIVE = "border-transparent text-muted hover:bg-hover hover:text-bright";

/** The open workflows, after a fixed tab for the workflow list. */
export default function WorkflowTabBar({
  tabs,
  activeId,
  onSelect,
  onClose,
}: {
  tabs: WorkflowTab[];
  /** The open workflow shown, or null for the list. */
  activeId: string | null;
  onSelect: (id: string | null) => void;
  onClose: (id: string) => void;
}) {
  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => {
    bar.current?.querySelector("[aria-selected='true']")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [activeId]);

  return (
    <div className="flex h-9 shrink-0 items-center border-b border-subtle bg-chrome px-2">
      <div ref={bar} role="tablist" aria-label="Open workflows" className="flex h-full min-w-0 items-center gap-0.5 overflow-x-auto">
        <button
          type="button"
          role="tab"
          aria-selected={activeId === null}
          onClick={() => onSelect(null)}
          title="All workflows (Alt+[ and Alt+] switch tabs)"
          className={`${TAB} gap-1.5 px-3 font-medium ${activeId === null ? ACTIVE : INACTIVE}`}
        >
          <Workflow className="size-3.5" aria-hidden /> Workflows
        </button>
        {tabs.map((t) => (
          <div
            key={t.id}
            className={`${TAB} group ${t.id === activeId ? ACTIVE : INACTIVE}`}
            // Middle click closes, without starting the browser's autoscroll.
            onMouseDown={(e) => {
              if (e.button === 1) e.preventDefault();
            }}
            onAuxClick={(e) => {
              if (e.button === 1) onClose(t.id);
            }}
          >
            <button
              type="button"
              role="tab"
              aria-selected={t.id === activeId}
              onClick={() => onSelect(t.id)}
              title={t.title}
              className="flex h-full max-w-52 items-center gap-1.5 pl-3"
            >
              <span className="truncate">{t.title}</span>
              {t.dirty && <span className="size-1.5 shrink-0 rounded-full bg-accent-amber" role="img" aria-label="unsaved changes" />}
            </button>
            <button
              type="button"
              onClick={() => onClose(t.id)}
              aria-label={`Close ${t.title}`}
              title={t.id === activeId ? "Close tab (Alt+W)" : "Close tab"}
              className="mx-1 flex size-5 items-center justify-center rounded text-muted hover:bg-elevated hover:text-bright"
            >
              <X className="size-3" />
            </button>
          </div>
        ))}
      </div>
      <button
        type="button"
        onClick={() => onSelect(null)}
        aria-label="Open another workflow"
        title="Open another workflow"
        className="ml-1 flex size-6 shrink-0 items-center justify-center rounded text-muted hover:bg-hover hover:text-bright"
      >
        <Plus className="size-3.5" />
      </button>
    </div>
  );
}
