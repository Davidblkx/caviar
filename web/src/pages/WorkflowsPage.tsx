import { lazy, Suspense, useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { useLocation, useMatch, useNavigate } from "react-router-dom";
import { useWorkflows } from "../api/queries.ts";
import WorkflowList from "../features/workflows/WorkflowList.tsx";
import WorkflowTabBar from "../features/workflows/components/WorkflowTabBar.tsx";
import { loadTabs, neighbour, saveTabs, withTab } from "../features/workflows/openTabs.ts";
import { Spinner } from "../components/ui.tsx";
import { setNavigationGuard } from "../lib/navigationGuard.ts";

// The studio pulls in React Flow: load it only when a workflow is opened.
const WorkflowStudioPage = lazy(() => import("../features/workflows/WorkflowStudioPage.tsx"));

/**
 * The workflow list and the workflows open in Studio, as tabs. The URL says which one shows;
 * the others stay mounted, with their unsaved changes and canvas position.
 */
export default function WorkflowsPage() {
  const navigate = useNavigate();
  const location = useLocation();
  const activeId = useMatch("/workflows/:id")?.params.id ?? null;
  const workflows = useWorkflows();

  const [tabs, setTabs] = useState(loadTabs);
  /** The tabs shown so far, with how old the list was then. Others, from the session, are not mounted yet. */
  const [openedAt, setOpenedAt] = useState<Record<string, number>>({});
  const [dirtyById, setDirtyById] = useState<Record<string, boolean>>({});
  const [titles, setTitles] = useState<Record<string, string>>({});
  /** Where the list was (its folder), to go back there. */
  const [listSearch, setListSearch] = useState("");
  if (activeId === null && location.search !== listSearch) setListSearch(location.search);

  // Opens the tab when the URL changes to it, not whenever it is missing: while a tab is being
  // closed the URL still points at it.
  const [shownId, setShownId] = useState<string | null>(null);
  if (activeId !== shownId) {
    setShownId(activeId);
    if (activeId) {
      setTabs((all) => withTab(all, activeId, (id) => !!dirtyById[id]));
      setOpenedAt((all) => (activeId in all ? all : { ...all, [activeId]: workflows.dataUpdatedAt }));
    }
  }

  useEffect(() => saveTabs(tabs), [tabs]);

  const setDirty = useCallback(
    (id: string, dirty: boolean) => setDirtyById((all) => (!!all[id] === dirty ? all : { ...all, [id]: dirty })),
    [],
  );
  const setTitle = useCallback((id: string, title: string) => setTitles((all) => (all[id] === title ? all : { ...all, [id]: title })), []);

  const titleOf = (id: string) => {
    const listed = workflows.data?.find((w) => w.id === id)?.name;
    return (titles[id] ?? listed) || (workflows.isSuccess ? "Untitled" : "Loading…");
  };

  const select = (id: string | null) => navigate(id ? `/workflows/${id}` : `/workflows${listSearch}`);

  const discard = (ids: string[]) => {
    const without = <T,>(all: Record<string, T>) => Object.fromEntries(Object.entries(all).filter(([id]) => !ids.includes(id)));
    setTabs((all) => all.filter((id) => !ids.includes(id)));
    setOpenedAt(without);
    setDirtyById(without);
    setTitles(without);
  };
  const closeTab = (id: string) => {
    if (dirtyById[id] && !window.confirm(`Discard unsaved changes in "${titleOf(id)}"?`)) return;
    if (id === activeId) select(neighbour(tabs, id));
    discard([id]);
  };
  // Stable, so typing a workflow's name does not render every open studio again.
  const latestCloseTab = useRef(closeTab);
  useEffect(() => {
    latestCloseTab.current = closeTab;
  });
  const closeFromStudio = useCallback((id: string) => latestCloseTab.current(id), []);

  // Close the tabs of deleted workflows. A list older than the tab may miss one just created.
  const [goneId, setGoneId] = useState<string | null>(null);
  const gone =
    workflows.isSuccess && !workflows.isFetching
      ? tabs.filter((id) => !dirtyById[id] && (openedAt[id] ?? 0) < workflows.dataUpdatedAt && !workflows.data.some((w) => w.id === id))
      : [];
  if (gone.length > 0) {
    discard(gone);
    if (activeId && gone.includes(activeId)) setGoneId(activeId);
  }
  const leaveGone = useEffectEvent(() => {
    if (goneId !== null && goneId === activeId) select(null);
  });
  useEffect(() => leaveGone(), [goneId]);

  const anyDirty = Object.values(dirtyById).some(Boolean);
  useEffect(() => {
    if (!anyDirty) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", warn);
    const removeGuard = setNavigationGuard({
      within: "/workflows",
      confirm: () => window.confirm("You have unsaved changes in open workflow tabs. Discard them and leave?"),
    });
    return () => {
      window.removeEventListener("beforeunload", warn);
      removeGuard();
    };
  }, [anyDirty]);

  // Alt+] and Alt+[ go through the list and the tabs; Alt+W closes the one shown. (Browsers
  // keep Ctrl+Tab and Ctrl+W for themselves.) Physical keys, as layouts move the brackets.
  const onKeyDown = useEffectEvent((e: KeyboardEvent) => {
    if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || tabs.length === 0) return;
    if (document.querySelector("[aria-modal='true']")) return;
    const step = e.code === "BracketRight" || e.key === "]" ? 1 : e.code === "BracketLeft" || e.key === "[" ? -1 : 0;
    if (step !== 0) {
      e.preventDefault();
      const stops = [null, ...tabs];
      select(stops[(stops.indexOf(activeId) + step + stops.length) % stops.length] ?? null);
    } else if (activeId && e.key.toLowerCase() === "w") {
      e.preventDefault();
      closeTab(activeId);
    }
  });
  useEffect(() => {
    const handler = (e: KeyboardEvent) => onKeyDown(e);
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {tabs.length > 0 && (
        <WorkflowTabBar
          tabs={tabs.map((id) => ({ id, title: titleOf(id), dirty: !!dirtyById[id] }))}
          activeId={activeId}
          onSelect={select}
          onClose={closeTab}
        />
      )}
      <div className="relative flex min-h-0 flex-1 flex-col">
        {activeId === null && (
          <div className="flex min-h-0 flex-1 flex-col overflow-auto">
            <WorkflowList />
          </div>
        )}
        {tabs
          .filter((id) => id in openedAt)
          .map((id) => (
            // Hidden tabs keep their size, which React Flow needs to keep the viewport. It also
            // makes its nodes visible and clickable inline: `opacity` and `inert` still win.
            <div
              key={id}
              inert={id !== activeId}
              className={id === activeId ? "flex min-h-0 flex-1 flex-col" : "invisible absolute inset-0 flex flex-col overflow-hidden opacity-0"}
            >
              <Suspense fallback={<Spinner label="Loading studio…" />}>
                <WorkflowStudioPage
                  workflowId={id}
                  isActive={id === activeId}
                  onDirtyChange={setDirty}
                  onTitleChange={setTitle}
                  onClose={closeFromStudio}
                />
              </Suspense>
            </div>
          ))}
      </div>
    </div>
  );
}
