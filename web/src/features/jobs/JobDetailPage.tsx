import { useState, type ReactNode } from "react";
import { Link, Navigate, useNavigate, useParams } from "react-router-dom";
import {
  Archive,
  ArrowLeft,
  Ban,
  Bell,
  ChevronDown,
  ChevronUp,
  Download,
  Info,
  Maximize2,
  Minimize2,
  RefreshCw,
  RotateCcw,
  type LucideIcon,
} from "lucide-react";
import { ApiError } from "../../api/client.ts";
import { useHistoryEntry, useJob, useJobChildren, useNodeCatalog, useWorkflows } from "../../api/queries.ts";
import { asResults, asTrace, type NodeResults, type TraceEntry, type WorkflowDefinition } from "../../api/types.ts";
import { FailedOutputText } from "../../components/FailedOutput.tsx";
import StatusBadge from "../../components/StatusBadge.tsx";
import { Button, EmptyState, ErrorBanner, JsonView, Spinner, Tabs } from "../../components/ui.tsx";
import { durationBetween, formatDateTime, formatDuration, humanize, shortId } from "../../lib/format.ts";
import { useMediaQuery } from "../../lib/hooks.ts";
import { useNow } from "../../lib/useNow.ts";
import TraceCanvas, { asDefinition } from "./TraceCanvas.tsx";
import SubJobsPanel, { latestBatches } from "./SubJobsPanel.tsx";
import WorkspaceFilesPanel from "./WorkspaceFilesPanel.tsx";
import { CreateTypeFromJsonButton } from "../types/JsonImportDrawer.tsx";
import { useJobActions } from "./jobActions.ts";
import { useRunExport } from "./runExport.ts";

/** One shape for live jobs and archived history entries. */
interface JobView {
  id: string;
  live: boolean;
  status: string;
  workflowId: string;
  workflowName: string;
  triggerKind: string;
  triggerSource: string;
  correlationId: string;
  startedAt: string;
  endedAt: string | null;
  updatedAt: string;
  lastError: string | null;
  currentNodeId: string | null;
  attempt: number | null;
  input: unknown;
  output: unknown;
  trace: TraceEntry[];
  results: NodeResults;
  snapshot: WorkflowDefinition | null;
  /** Set for a `for_each` child job. */
  parent: { jobId: string; nodeId: string | null; index: number | null } | null;
}

const parentOf = (e: { parent_job_id?: string | null; parent_node_id?: string | null; item_index?: number | null }) =>
  e.parent_job_id ? { jobId: e.parent_job_id, nodeId: e.parent_node_id ?? null, index: e.item_index ?? null } : null;

export default function JobDetailPage({ source }: { source: "job" | "history" }) {
  const { id } = useParams();
  const job = useJob(source === "job" ? id : undefined);
  const history = useHistoryEntry(source === "history" ? id : undefined);
  const query = source === "job" ? job : history;

  // A live job that finishes leaves the queue: follow it into history.
  if (source === "job" && job.error instanceof ApiError && job.error.status === 404) {
    return <Navigate to={`/history/${id}`} replace />;
  }
  if (query.error) return <div className="p-6"><ErrorBanner error={query.error} onRetry={() => void query.refetch()} /></div>;

  let view: JobView | null = null;
  if (source === "job" && job.data) {
    const d = job.data;
    view = {
      id: d.job.id,
      live: true,
      status: d.job.status,
      workflowId: d.job.workflow_id,
      workflowName: d.job.workflow_name,
      triggerKind: d.job.trigger_kind,
      triggerSource: d.job.trigger_source,
      correlationId: d.job.correlation_id,
      startedAt: d.job.created_at,
      // A failed job sits in the queue until retried or dismissed: it stopped running.
      endedAt: d.job.status === "failed" ? d.job.updated_at : null,
      updatedAt: d.job.updated_at,
      lastError: d.job.last_error ?? null,
      currentNodeId: d.job.current_node_id,
      attempt: d.job.attempt,
      input: d.input,
      output: undefined,
      trace: asTrace(d.trace),
      results: asResults(d.results),
      snapshot: asDefinition(d.workflow_snapshot),
      parent: parentOf(d.job),
    };
  } else if (source === "history" && history.data) {
    const d = history.data;
    view = {
      id: d.entry.id,
      live: false,
      status: d.entry.status,
      workflowId: d.entry.workflow_id,
      workflowName: d.entry.workflow_name,
      triggerKind: d.entry.trigger_kind,
      triggerSource: d.entry.trigger_source,
      correlationId: d.entry.correlation_id,
      startedAt: d.entry.started_at,
      endedAt: d.entry.finished_at,
      updatedAt: d.entry.finished_at,
      lastError: d.entry.last_error ?? null,
      currentNodeId: null,
      attempt: null,
      input: d.input,
      output: d.output,
      trace: asTrace(d.trace),
      results: asResults(d.results),
      snapshot: asDefinition(d.workflow_snapshot),
      parent: parentOf(d.entry),
    };
  }
  if (!view) return <Spinner />;
  return <JobDetail key={view.id} view={view} />;
}

/** The run's workflow, unless it was deleted: types created from its data belong to it. */
function useOwnerId(view: JobView): string | undefined {
  const workflows = useWorkflows();
  return workflows.data?.find((w) => w.id === view.workflowId)?.id;
}

type Tab = "step" | "io" | "files" | "children";

/** How the canvas and the details panel share the height when stacked (below 1280px). */
type PanelState = "split" | "expanded" | "collapsed";

function JobDetail({ view }: { view: JobView }) {
  const navigate = useNavigate();
  const catalog = useNodeCatalog();
  const ownerId = useOwnerId(view);
  const now = useNow(5_000);
  const { busy, retry, cancel, dismiss } = useJobActions();
  const { exporting, exportRun } = useRunExport();
  const lastNode = view.trace.at(-1)?.node_id ?? view.currentNodeId;
  const [selected, setSelected] = useState<string | null>(lastNode);
  const waiting = view.status === "waiting_children";
  const [tab, setTab] = useState<Tab>(waiting ? "children" : "step");
  const wide = useMediaQuery("(min-width: 1280px)");
  const [headerExpanded, setHeaderExpanded] = useState(false);
  const [panel, setPanel] = useState<PanelState>("split");
  // Side by side, both are always fully shown.
  const layout: PanelState = wide ? "split" : panel;
  const childrenQuery = useJobChildren(view.id, waiting);
  const children = childrenQuery.data ?? [];
  const current = latestBatches(children);
  const childrenDone = current.filter((c) => ["completed", "failed", "cancelled"].includes(c.status)).length;

  const duration = durationBetween(view.startedAt, view.endedAt ?? now);
  const tabs: { id: Tab; label: string }[] = [
    { id: "step", label: "Step trace" },
    { id: "io", label: "Job I/O" },
    ...(waiting || children.length
      ? [{ id: "children" as const, label: children.length ? `Sub-jobs ${childrenDone}/${current.length}` : "Sub-jobs" }]
      : []),
    ...(view.live ? [{ id: "files" as const, label: "Workspace files" }] : []),
  ];

  /** Shows a tab, reopening a collapsed panel. */
  const showTab = (next: Tab) => {
    setTab(next);
    if (panel === "collapsed") setPanel("split");
  };

  const details: ReactNode = (
    <>
      <div className="flex flex-wrap gap-x-3 text-[11px] text-muted">
        <span className="font-mono" title={view.id}>job {shortId(view.id)}</span>
        <Link to={`/workflows/${view.workflowId}`} className="hover:text-accent-blue">workflow</Link>
        <span>
          {humanize(view.triggerKind)}
          {view.triggerSource && view.triggerSource !== view.triggerKind && <span className="font-mono"> · {view.triggerSource}</span>}
        </span>
        <span className="font-mono" title="Correlation id">corr {shortId(view.correlationId)}</span>
        <span>started {formatDateTime(view.startedAt)}</span>
        <span>{view.endedAt ? "took" : "running for"} {formatDuration(duration)}</span>
      </div>
      {view.parent && (
        <div className="mt-1 inline-flex items-center gap-1 rounded border border-subtle bg-elevated px-1.5 py-0.5 text-[11px] text-muted">
          Sub-job{view.parent.index != null && ` #${view.parent.index + 1}`} of parent job
          <Link to={`/jobs/${view.parent.jobId}`} className="font-mono text-accent-blue hover:underline" title={view.parent.jobId}>
            {shortId(view.parent.jobId)}
          </Link>
          {view.parent.nodeId && <span className="font-mono">({view.parent.nodeId})</span>}
        </div>
      )}
    </>
  );

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="flex flex-wrap items-center gap-x-2 gap-y-1.5 border-b border-subtle bg-surface px-3 py-1.5 min-[1280px]:gap-x-4 min-[1280px]:gap-y-2 min-[1280px]:px-4 min-[1280px]:py-2.5">
        <Button variant="ghost" size="sm" icon={ArrowLeft} onClick={() => navigate(view.live ? "/jobs" : "/jobs?tab=history")} aria-label="Back to jobs" />
        <div className="min-w-0 max-[1279px]:flex-1 max-[1279px]:basis-48">
          <div className="flex items-center gap-2">
            <h1 className="truncate font-semibold text-bright">{view.workflowName}</h1>
            <StatusBadge status={view.status} />
            {!wide && (
              <>
                <span className="shrink-0 font-mono text-[11px] text-muted" title={view.endedAt ? "Duration" : "Running for"}>
                  {formatDuration(duration)}
                </span>
                <button
                  type="button"
                  onClick={() => setHeaderExpanded((open) => !open)}
                  aria-expanded={headerExpanded}
                  aria-controls="run-details"
                  aria-label="Toggle run details"
                  title={headerExpanded ? "Hide run details" : "Show run details"}
                  className="flex h-7 shrink-0 items-center gap-0.5 rounded px-1 text-muted hover:bg-hover hover:text-bright"
                >
                  <Info className="size-3.5" />
                  {headerExpanded ? <ChevronUp className="size-3" /> : <ChevronDown className="size-3" />}
                </button>
              </>
            )}
          </div>
          {wide && details}
        </div>
        <div className="ml-auto flex flex-wrap gap-1.5">
          {view.status === "waiting_user" && (
            <Button size="sm" variant="primary" icon={Bell} onClick={() => navigate("/action-needed")}>Resolve</Button>
          )}
          {view.live && view.status === "failed" && (
            <>
              <Button size="sm" icon={RotateCcw} busy={busy === `step:${view.id}`} onClick={() => void retry(view.id, "step")}>Retry step</Button>
              <Button size="sm" icon={RefreshCw} busy={busy === `latest:${view.id}`} onClick={() => void retry(view.id, "latest")}>Restart latest</Button>
              <Button size="sm" icon={Archive} busy={busy === `dismiss:${view.id}`} onClick={() => void dismiss(view.id)}>Dismiss</Button>
            </>
          )}
          {view.live && ["ready", "waiting_retry", "waiting_time", "waiting_user", "waiting_children"].includes(view.status) && (
            <Button size="sm" variant="ghost" icon={Ban} busy={busy === `cancel:${view.id}`} onClick={() => void cancel(view.id)}>Cancel</Button>
          )}
          <Button
            size="sm"
            variant="ghost"
            icon={Download}
            busy={exporting}
            title={wide ? "Download this run as JSON, with secrets removed" : "Export JSON (secrets removed)"}
            aria-label="Export JSON"
            onClick={() => void exportRun(view.id)}
          >
            {wide && "Export JSON"}
          </Button>
        </div>
        {!wide && headerExpanded && (
          <div id="run-details" className="w-full border-t border-subtle pt-1.5 pb-0.5">
            {details}
          </div>
        )}
      </header>
      {view.lastError && (
        <div className="shrink-0 border-b border-subtle px-3 py-1.5 max-[1279px]:max-h-20 max-[1279px]:overflow-auto min-[1280px]:px-4 min-[1280px]:py-2">
          <ErrorBanner error={new Error(view.lastError)} />
        </div>
      )}

      <div className={wide ? "grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)_460px]" : "flex min-h-0 flex-1 flex-col"}>
        <div className={wide ? "relative border-r border-subtle" : CANVAS_LAYOUT[layout]}>
          {!view.snapshot ? (
            <EmptyState>This job was archived before workflow snapshots were kept.</EmptyState>
          ) : !catalog.data ? (
            <Spinner />
          ) : (
            <TraceCanvas
              snapshot={view.snapshot}
              trace={view.trace}
              results={view.results}
              live={view.live && view.currentNodeId ? { status: view.status, currentNodeId: view.currentNodeId } : null}
              catalog={catalog.data}
              selected={selected}
              onSelect={(id) => {
                setSelected(id);
                showTab("step");
              }}
            />
          )}
        </div>
        <aside
          className={`flex flex-col bg-surface ${layout === "collapsed" ? "shrink-0 border-t border-subtle" : wide ? "min-h-0" : "min-h-0 flex-1"}`}
        >
          {wide ? (
            <Tabs tabs={tabs} value={tab} onChange={showTab} className="px-3" />
          ) : (
            <div className="flex shrink-0 items-center gap-1 border-b border-subtle pr-2">
              <Tabs tabs={tabs} value={tab} onChange={showTab} className="min-w-0 flex-1 overflow-x-auto overflow-y-hidden border-b-0 px-3" />
              <PanelButton
                icon={layout === "expanded" ? Minimize2 : Maximize2}
                label={layout === "expanded" ? "Restore split view" : "Expand details panel"}
                onClick={() => setPanel(layout === "expanded" ? "split" : "expanded")}
              />
              <PanelButton
                icon={layout === "collapsed" ? ChevronUp : ChevronDown}
                label={layout === "collapsed" ? "Show details panel" : "Collapse details panel"}
                onClick={() => setPanel(layout === "collapsed" ? "split" : "collapsed")}
              />
            </div>
          )}
          <div className={layout === "collapsed" ? "hidden" : "min-h-0 flex-1 overflow-auto p-4"}>
            {tab === "step" && <StepPanel view={view} selected={selected} onSelect={setSelected} />}
            {tab === "io" && (
              <div className="flex flex-col gap-4">
                <section>
                  <div className="mb-1 flex items-center justify-between gap-2">
                    <h3 className="text-[11px] font-semibold tracking-wide text-muted uppercase">Input ($input)</h3>
                    <CreateTypeFromJsonButton workflowId={ownerId} value={view.input} suggestedName={`${view.workflowName}_input`} />
                  </div>
                  <JsonView value={view.input} className="max-h-80" />
                </section>
                <section>
                  <div className="mb-1 flex items-center justify-between gap-2">
                    <h3 className="text-[11px] font-semibold tracking-wide text-muted uppercase">Output</h3>
                    {!view.live && <CreateTypeFromJsonButton workflowId={ownerId} value={view.output} suggestedName={`${view.workflowName}_output`} />}
                  </div>
                  {view.live ? <p className="text-xs text-muted">Available once the job completes.</p> : <JsonView value={view.output} className="max-h-80" />}
                </section>
              </div>
            )}
            {tab === "files" && view.live && <WorkspaceFilesPanel jobId={view.id} />}
            {tab === "children" && (childrenQuery.isLoading ? <Spinner /> : <SubJobsPanel jobs={children} />)}
          </div>
        </aside>
      </div>
    </div>
  );
}

/** The canvas pane when stacked above the details panel. */
const CANVAS_LAYOUT: Record<PanelState, string> = {
  split: "relative max-h-[360px] min-h-[160px] shrink-0 basis-[40%] border-b border-subtle",
  // Unlike `hidden`, this keeps the canvas laid out at its width.
  expanded: "relative h-0 shrink-0 overflow-hidden",
  collapsed: "relative min-h-0 flex-1",
};

function PanelButton({ icon: Icon, label, onClick }: { icon: LucideIcon; label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-label={label}
      title={label}
      className="flex size-7 shrink-0 items-center justify-center rounded text-muted hover:bg-hover hover:text-bright"
    >
      <Icon className="size-3.5" />
    </button>
  );
}

const OUTCOME_TONE: Record<string, string> = {
  next: "text-accent-green",
  complete: "text-accent-green",
  wait_user: "text-accent-amber",
  wait_until: "text-accent-purple",
  retry: "text-accent-purple",
  fail: "text-accent-red",
  waiting_children: "text-accent-blue",
};

function StepPanel({ view, selected, onSelect }: { view: JobView; selected: string | null; onSelect: (id: string) => void }) {
  const ownerId = useOwnerId(view);
  const node = selected ? view.snapshot?.nodes?.[selected] : undefined;
  const steps = view.trace.filter((s) => s.node_id === selected);
  const result = selected ? view.results[selected] : undefined;
  // Without a stored result, fall back to the latest failed attempt's partial output.
  const failed = result ? undefined : steps.findLast((s) => s.output !== undefined && s.output !== null);
  return (
    <div className="flex flex-col gap-4">
      <section>
        <h3 className="mb-1 text-[11px] font-semibold tracking-wide text-muted uppercase">Steps ({view.trace.length})</h3>
        {view.trace.length === 0 ? (
          <p className="text-xs text-muted">No step has run yet.</p>
        ) : (
          <ol className="flex flex-col rounded border border-subtle">
            {view.trace.map((s, i) => (
              <li key={i}>
                <button
                  type="button"
                  onClick={() => onSelect(s.node_id)}
                  className={`flex w-full items-center gap-2 px-2.5 py-1.5 text-left text-[12px] hover:bg-hover ${s.node_id === selected ? "bg-elevated" : ""}`}
                >
                  <span className="w-5 shrink-0 text-right font-mono text-[10px] text-muted">{i + 1}</span>
                  <span className="min-w-0 flex-1 truncate font-mono text-bright">{s.node_id}</span>
                  <span className={`font-mono text-[11px] ${OUTCOME_TONE[s.outcome] ?? ""}`}>{s.branch ?? s.outcome}</span>
                  <span className="w-14 shrink-0 text-right font-mono text-[11px] text-muted">{formatDuration(s.duration_ms)}</span>
                </button>
              </li>
            ))}
          </ol>
        )}
      </section>

      {selected && (
        <section className="flex flex-col gap-3">
          <h3 className="text-[11px] font-semibold tracking-wide text-muted uppercase">
            Node <code className="font-mono normal-case text-bright">{selected}</code>
            {node && <span className="ml-1 font-mono normal-case">({node.node_key})</span>}
          </h3>
          {steps.length === 0 ? (
            <p className="text-xs text-muted">This node did not run.</p>
          ) : (
            <ul className="flex flex-col gap-1.5">
              {steps.map((s, i) => (
                <li key={i} className="rounded border border-subtle bg-canvas p-2 text-[12px]">
                  <div className="flex flex-wrap gap-x-3">
                    <span className={OUTCOME_TONE[s.outcome]}>{humanize(s.outcome)}</span>
                    {s.branch && <span>branch <code className="font-mono text-bright">{s.branch}</code></span>}
                    <span className="text-muted">attempt {s.attempt}</span>
                    <span className="font-mono text-muted">{formatDuration(s.duration_ms)}</span>
                    <span className="text-muted">{formatDateTime(s.started_at)}</span>
                  </div>
                  {s.error && <p className="mt-1 break-words text-accent-red">{s.error}</p>}
                  {s.output !== undefined && s.output !== null && (
                    <details className="mt-1.5" open={s === failed}>
                      <summary className="cursor-pointer text-[11px] text-muted select-none hover:text-bright">Failed output</summary>
                      <div className="mt-1 flex flex-col gap-1.5">
                        <div className="self-end">
                          <CreateTypeFromJsonButton workflowId={ownerId} value={s.output} suggestedName={s.node_id} preferParsed />
                        </div>
                        <FailedOutputText output={s.output} />
                        <JsonView value={s.output} className="max-h-60" />
                      </div>
                    </details>
                  )}
                </li>
              ))}
            </ul>
          )}
          <div>
            <div className="mb-1 flex items-center justify-between gap-2">
              <h4 className="text-[11px] text-muted">
                {failed ? (
                  <span className="text-accent-red">Output (failed attempt {failed.attempt})</span>
                ) : (
                  <>Output{result ? <> · branch <code className="font-mono">{result.branch}</code></> : null}</>
                )}
              </h4>
              {result ? (
                <CreateTypeFromJsonButton workflowId={ownerId} value={result.value} suggestedName={selected} preferParsed />
              ) : (
                failed && <CreateTypeFromJsonButton workflowId={ownerId} value={failed.output} suggestedName={selected} preferParsed />
              )}
            </div>
            {result ? (
              <JsonView value={result.value} className="max-h-72" />
            ) : failed ? (
              <div className="flex flex-col gap-1.5">
                <FailedOutputText output={failed.output} />
                <JsonView value={failed.output} className="max-h-72" />
              </div>
            ) : (
              <p className="text-xs text-muted">No output recorded.</p>
            )}
          </div>
          {node && (
            <div>
              <h4 className="mb-1 text-[11px] text-muted">Configured input (templates unresolved)</h4>
              <JsonView value={node.input ?? {}} className="max-h-60" />
            </div>
          )}
        </section>
      )}
    </div>
  );
}
