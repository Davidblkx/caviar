import { useMemo, useState, type FormEvent } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Bug,
  Check,
  ChevronDown,
  ChevronUp,
  Download,
  ExternalLink,
  Play,
  RotateCcw,
  Square,
  StepForward,
  Upload,
  X,
} from "lucide-react";
import { api, call, errorMessage, filesForm, postForm } from "../../../api/client.ts";
import {
  asPrompt,
  asResults,
  asTrace,
  type DebugAdvanceAction,
  type DebugJob,
  type PromptField,
  type WaitingPrompt,
  type WorkflowDefinition,
} from "../../../api/types.ts";
import { Button, ErrorBanner, Field, JsonView, Spinner, inputClass, textareaClass } from "../../../components/ui.tsx";
import { FailedOutputText, latestFailedOutputs } from "../../../components/FailedOutput.tsx";
import FileDropZone from "../../../components/FileDropZone.tsx";
import StatusBadge from "../../../components/StatusBadge.tsx";
import { useToast } from "../../../components/Toast.tsx";
import { formatBytes } from "../../../lib/format.ts";
import { useDebounced } from "../../../lib/hooks.ts";
import { useRunExport } from "../../jobs/runExport.ts";
import { CreateTypeFromJsonButton } from "../../types/JsonImportDrawer.tsx";
import JsonTreeViewer from "./JsonTreeViewer.tsx";

type Tab = "output" | "next" | "events" | "workspace";

/** Collapsible bottom drawer inside Studio for stepping, inspecting outputs, and previewing next-node inputs. */
export default function DebugPanel({
  debugJob,
  definition,
  breakpoints,
  selectedNodeId,
  onFocusNode,
  onStopped,
}: {
  debugJob: DebugJob;
  definition: WorkflowDefinition;
  breakpoints: Set<string>;
  selectedNodeId: string | null;
  onFocusNode: (id: string) => void;
  onStopped: () => void;
}) {
  const toast = useToast();
  const { exporting, exportRun } = useRunExport();
  const queryClient = useQueryClient();
  const [collapsed, setCollapsed] = useState(false);
  const [tab, setTab] = useState<Tab>("output");
  const [manualInspect, setManualInspect] = useState<{ nodeId: string; stamp: string } | null>(null);
  const [relativePrefix, setRelativePrefix] = useState(false);
  const [bypassDedup, setBypassDedup] = useState(debugJob.bypass_dedup);
  const [suppressEvents, setSuppressEvents] = useState(debugJob.suppress_events);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [actionErrorState, setActionErrorState] = useState<{ error: unknown; stamp: string } | null>(null);

  const results = useMemo(() => asResults(debugJob.results), [debugJob.results]);
  const trace = useMemo(() => asTrace(debugJob.trace), [debugJob.trace]);
  const prompt = useMemo(() => asPrompt(debugJob.waiting_prompt), [debugJob.waiting_prompt]);
  const actionError =
    actionErrorState && actionErrorState.stamp === debugJob.updated_at ? actionErrorState.error : null;

  // Compute the next wired node LIVE from the current (possibly hot-edited) canvas definition.
  const liveNextNodeId = useMemo(() => {
    if (!debugJob.paused_node_id || !debugJob.paused_branch) return null;
    return definition.nodes?.[debugJob.paused_node_id]?.branches?.[debugJob.paused_branch] ?? null;
  }, [debugJob.paused_node_id, debugJob.paused_branch, definition]);

  // Nodes with no stored result whose failed/retried attempt recorded partial output.
  const failedOutputs = useMemo(() => {
    const all = latestFailedOutputs(trace);
    return Object.fromEntries(Object.entries(all).filter(([id]) => !results[id]));
  }, [trace, results]);
  const inspectable = (id: string | null | undefined): id is string => !!id && (!!results[id] || !!failedOutputs[id]);

  // Ordered list of executed node IDs (most recent execution order, deduplicated).
  const executedNodeIds = useMemo(() => {
    const ids: string[] = [];
    for (const entry of trace) {
      if ((results[entry.node_id] || failedOutputs[entry.node_id]) && !ids.includes(entry.node_id)) ids.push(entry.node_id);
    }
    for (const id of Object.keys(results)) {
      if (!ids.includes(id)) ids.push(id);
    }
    return ids;
  }, [trace, results, failedOutputs]);

  const activeInspectId =
    (manualInspect && manualInspect.stamp === debugJob.updated_at && inspectable(manualInspect.nodeId)
      ? manualInspect.nodeId
      : null) ??
    (inspectable(selectedNodeId) ? selectedNodeId : null) ??
    (inspectable(debugJob.paused_node_id) ? debugJob.paused_node_id : null) ??
    executedNodeIds[executedNodeIds.length - 1] ??
    null;

  // Live Next-Node Input Preview (debounced as the user edits downstream nodes in the inspector).
  const defJson = useMemo(() => JSON.stringify(definition), [definition]);
  const debouncedDefJson = useDebounced(defJson, 350);
  const canPreview = debugJob.status === "debug_paused" || debugJob.status === "failed";
  const previewTargetId = debugJob.status === "failed" ? debugJob.current_node_id : undefined;

  const previewQuery = useQuery({
    queryKey: ["debug", "preview", debugJob.id, debugJob.updated_at, previewTargetId ?? "next", debouncedDefJson],
    queryFn: () =>
      call(
        api.POST("/api/v1/debug/jobs/{id}/preview", {
          params: { path: { id: debugJob.id } },
          body: {
            definition: JSON.parse(debouncedDefJson) as WorkflowDefinition,
            node_id: previewTargetId,
          },
        }),
      ),
    enabled: !collapsed && canPreview && tab === "next",
    staleTime: 1000,
    placeholderData: (prev) => prev,
  });

  const advance = async (action: DebugAdvanceAction) => {
    setBusyAction(action);
    setActionErrorState(null);
    try {
      const updated = await call(
        api.POST("/api/v1/debug/jobs/{id}/advance", {
          params: { path: { id: debugJob.id } },
          body: {
            action,
            definition,
            breakpoints: [...breakpoints].sort(),
            bypass_dedup: bypassDedup,
            suppress_events: suppressEvents,
          },
        }),
      );
      queryClient.setQueryData(["debug", "job", debugJob.id], updated);
      void queryClient.invalidateQueries({ queryKey: ["debug", "job", debugJob.id] });
    } catch (e) {
      setActionErrorState({ error: e, stamp: debugJob.updated_at });
      toast({ kind: "error", message: errorMessage(e) });
    } finally {
      setBusyAction(null);
    }
  };

  const stop = async () => {
    setBusyAction("stop");
    try {
      await call(api.DELETE("/api/v1/debug/jobs/{id}", { params: { path: { id: debugJob.id } } }));
      queryClient.removeQueries({ queryKey: ["debug", "job", debugJob.id] });
      onStopped();
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
    } finally {
      setBusyAction(null);
    }
  };

  const isPaused = debugJob.status === "debug_paused";
  const isFailed = debugJob.status === "failed";
  const isWaitingUser = debugJob.status === "waiting_user";
  const canStepOrContinue = isPaused && !!liveNextNodeId && !busyAction;
  const canRerun = (isPaused || isFailed) && !busyAction;

  return (
    <section
      className="flex shrink-0 flex-col border-t border-strong bg-surface shadow-2xl"
      style={{ height: collapsed ? 42 : 300 }}
      aria-label="Debug panel"
    >
      {/* Controls bar */}
      <div className="flex h-[42px] shrink-0 items-center gap-2 border-b border-subtle bg-chrome px-3">
        <Bug className="size-4 shrink-0 text-accent-amber" aria-hidden />
        <StatusBadge status={debugJob.status} />

        <div className="flex min-w-0 items-center gap-1.5 text-[12px]">
          {isPaused && debugJob.paused_node_id && (
            <button
              type="button"
              onClick={() => onFocusNode(debugJob.paused_node_id!)}
              className="truncate text-primary hover:text-bright"
              title="Focus paused node"
            >
              After <code className="font-mono text-bright">{debugJob.paused_node_id}</code>
              {debugJob.paused_branch && (
                <span className="text-muted">
                  {" "}
                  · branch <code className="font-mono text-accent-amber">{debugJob.paused_branch}</code>
                </span>
              )}
            </button>
          )}
          {isFailed && (
            <span className="truncate text-accent-red">
              Failed on <code className="font-mono">{debugJob.current_node_id}</code>
            </span>
          )}
          {isWaitingUser && (
            <span className="truncate text-accent-amber">
              Waiting for your response on <code className="font-mono">{debugJob.current_node_id}</code>
            </span>
          )}
          {(debugJob.status === "ready" || debugJob.status === "running") && (
            <span className="truncate text-muted">
              Running <code className="font-mono text-bright">{debugJob.current_node_id}</code>…
            </span>
          )}
        </div>

        <div className="ml-auto flex shrink-0 items-center gap-1.5">
          <label
            className="hidden cursor-pointer items-center gap-1 rounded border border-subtle px-2 py-0.5 text-[11px] text-muted hover:text-bright xl:flex"
            title="Bypass deduplicate on next step"
          >
            <input
              type="checkbox"
              checked={bypassDedup}
              onChange={(e) => setBypassDedup(e.target.checked)}
              className="accent-[var(--accent-blue)]"
            />
            Bypass dedup
          </label>
          <label
            className="hidden cursor-pointer items-center gap-1 rounded border border-subtle px-2 py-0.5 text-[11px] text-muted hover:text-bright xl:flex"
            title="Suppress emitted events on next step"
          >
            <input
              type="checkbox"
              checked={suppressEvents}
              onChange={(e) => setSuppressEvents(e.target.checked)}
              className="accent-[var(--accent-blue)]"
            />
            Suppress events
          </label>

          <Button
            size="sm"
            variant="primary"
            icon={StepForward}
            busy={busyAction === "step"}
            disabled={!canStepOrContinue}
            title={
              liveNextNodeId
                ? `Run next node (${liveNextNodeId}) and pause`
                : isPaused
                  ? "Wire a node to this branch to step forward"
                  : "Wait for current step to pause"
            }
            onClick={() => void advance("step")}
          >
            Step
          </Button>
          <Button
            size="sm"
            icon={Play}
            busy={busyAction === "continue"}
            disabled={!canStepOrContinue}
            title={
              liveNextNodeId
                ? "Continue until next breakpoint or end"
                : isPaused
                  ? "Wire a node to this branch to continue"
                  : "Wait for current step to pause"
            }
            onClick={() => void advance("continue")}
          >
            Continue
          </Button>
          <Button
            size="sm"
            icon={RotateCcw}
            busy={busyAction === "rerun_current"}
            disabled={!canRerun}
            title="Clear this node's output and re-run it with your current edits"
            onClick={() => void advance("rerun_current")}
          >
            Re-run
          </Button>
          <Button
            size="sm"
            variant="ghost"
            icon={Download}
            busy={exporting}
            title="Download this run as JSON, with secrets removed"
            onClick={() => void exportRun(debugJob.id)}
          >
            Export JSON
          </Button>
          <Button
            size="sm"
            variant="danger"
            icon={Square}
            busy={busyAction === "stop"}
            disabled={!!busyAction && busyAction !== "stop"}
            title="Stop debug session and discard workspace (no history)"
            onClick={() => void stop()}
          >
            Stop
          </Button>
          <Button
            size="sm"
            variant="ghost"
            icon={collapsed ? ChevronUp : ChevronDown}
            onClick={() => setCollapsed((c) => !c)}
            aria-label={collapsed ? "Expand debug panel" : "Collapse debug panel"}
          />
        </div>
      </div>

      {!collapsed && (
        <div className="flex min-h-0 flex-1 flex-col">
          {/* Tabs bar */}
          <div className="flex shrink-0 items-center gap-1 border-b border-subtle bg-surface px-3 pt-1">
            <TabButton active={tab === "output"} onClick={() => setTab("output")}>
              Output
            </TabButton>
            <TabButton active={tab === "next"} onClick={() => setTab("next")}>
              Next Node Input
              {liveNextNodeId && <code className="ml-1 font-mono text-[10px] text-muted">({liveNextNodeId})</code>}
            </TabButton>
            <TabButton active={tab === "events"} onClick={() => setTab("events")}>
              Suppressed Events
              {debugJob.suppressed_events.length > 0 && (
                <span className="ml-1 rounded-full bg-accent-amber/20 px-1.5 text-[10px] text-accent-amber">
                  {debugJob.suppressed_events.length}
                </span>
              )}
            </TabButton>
            <TabButton active={tab === "workspace"} onClick={() => setTab("workspace")}>
              Workspace
              {debugJob.workspace_files.length > 0 && (
                <span className="ml-1 rounded-full bg-elevated px-1.5 text-[10px] text-muted">
                  {debugJob.workspace_files.length}
                </span>
              )}
            </TabButton>

            {isPaused && !liveNextNodeId && (
              <span className="ml-auto pb-1 text-[11px] text-accent-amber">
                Terminal branch — wire a new node to <code className="font-mono">{debugJob.paused_node_id}.{debugJob.paused_branch}</code> and click Step to keep going.
              </span>
            )}
          </div>

          {/* Body */}
          <div className="min-h-0 flex-1 overflow-auto p-3">
            {actionError !== null && (
              <div className="mb-3">
                <ErrorBanner error={actionError} />
              </div>
            )}

            {isFailed && debugJob.last_error && (
              <div className="mb-3 rounded border border-accent-red/40 bg-accent-red/10 p-2.5 text-[12px] text-accent-red">
                <p className="font-semibold">Step failed: {debugJob.last_error}</p>
                <p className="mt-0.5 text-[11px] text-primary">
                  Edit <code className="font-mono">{debugJob.current_node_id}</code> in the inspector, then click{" "}
                  <strong>Re-run</strong> to try again without re-running upstream nodes.
                </p>
              </div>
            )}

            {isWaitingUser && prompt && (
              <InlineDebugPrompt
                jobId={debugJob.id}
                prompt={prompt}
                onResumed={() => void queryClient.invalidateQueries({ queryKey: ["debug", "job", debugJob.id] })}
              />
            )}

            {tab === "output" && (
              <div className="flex flex-col gap-2">
                {executedNodeIds.length === 0 ? (
                  <p className="text-[12px] text-muted">No node outputs recorded yet.</p>
                ) : (
                  <>
                    <div className="flex flex-wrap items-center gap-1.5">
                      {executedNodeIds.map((id) => {
                        const isSelected = id === activeInspectId;
                        const isPausedHere = id === debugJob.paused_node_id;
                        return (
                          <button
                            key={id}
                            type="button"
                            onClick={() => {
                              setManualInspect({ nodeId: id, stamp: debugJob.updated_at });
                              onFocusNode(id);
                            }}
                            className={`flex items-center gap-1 rounded border px-2 py-0.5 font-mono text-[11px] transition-colors ${
                              isSelected
                                ? "border-accent-blue bg-accent-blue/15 text-bright"
                                : "border-subtle bg-elevated/50 text-muted hover:text-bright"
                            }`}
                          >
                            {isPausedHere && <span className="size-1.5 rounded-full bg-accent-amber" />}
                            {id}
                            {results[id] ? (
                              <span className="text-[10px] opacity-70">({results[id].branch})</span>
                            ) : (
                              <span
                                className={`rounded px-1 text-[10px] ${
                                  failedOutputs[id]?.outcome === "retry"
                                    ? "bg-accent-amber/20 text-accent-amber"
                                    : "bg-accent-red/20 text-accent-red"
                                }`}
                              >
                                {failedOutputs[id]?.outcome === "retry" ? "retrying" : "failed"}
                              </span>
                            )}
                          </button>
                        );
                      })}

                      {activeInspectId && results[activeInspectId] && (
                        <div className="ml-auto flex items-center gap-2 text-[11px] text-muted">
                          <CreateTypeFromJsonButton
                            value={results[activeInspectId].value}
                            suggestedName={activeInspectId}
                            workflowId={debugJob.workflow_id}
                            preferParsed
                          />
                          <span>Click any field to copy template:</span>
                          <button
                            type="button"
                            onClick={() => setRelativePrefix((r) => !r)}
                            className="rounded border border-subtle bg-elevated px-1.5 py-0.5 font-mono text-[10px] text-bright hover:bg-hover"
                            title="Switch between absolute node reference and previous-node shorthand"
                          >
                            {relativePrefix ? "{{$…}}" : `{{${activeInspectId}.…}}`}
                          </button>
                        </div>
                      )}
                    </div>

                    {activeInspectId && results[activeInspectId] && (
                      <JsonTreeViewer
                        value={results[activeInspectId].value}
                        rootRef={relativePrefix ? "$" : activeInspectId}
                      />
                    )}
                    {activeInspectId && !results[activeInspectId] && failedOutputs[activeInspectId] && (
                      <div className="flex flex-col gap-1.5">
                        <p className="text-[11px] text-accent-red">
                          Output of failed attempt {failedOutputs[activeInspectId].attempt}
                          {failedOutputs[activeInspectId].error ? `: ${failedOutputs[activeInspectId].error}` : ""}
                        </p>
                        <div className="self-end">
                          <CreateTypeFromJsonButton
                            value={failedOutputs[activeInspectId].output}
                            suggestedName={activeInspectId}
                            workflowId={debugJob.workflow_id}
                            preferParsed
                          />
                        </div>
                        <FailedOutputText output={failedOutputs[activeInspectId].output} />
                        <JsonTreeViewer value={failedOutputs[activeInspectId].output} rootRef={activeInspectId} />
                      </div>
                    )}
                  </>
                )}
              </div>
            )}

            {tab === "next" && (
              <div className="flex flex-col gap-2">
                {!canPreview ? (
                  <p className="text-[12px] text-muted">Next-node preview is available once the debug run pauses.</p>
                ) : previewQuery.isLoading && !previewQuery.data ? (
                  <Spinner label="Resolving templates…" />
                ) : previewQuery.error ? (
                  <ErrorBanner error={previewQuery.error} />
                ) : previewQuery.data ? (
                  previewQuery.data.node_id ? (
                    <>
                      <div className="flex items-center gap-2 text-[12px]">
                        <span className="text-muted">Resolved input for</span>
                        <button
                          type="button"
                          onClick={() => onFocusNode(previewQuery.data.node_id!)}
                          className="font-mono font-semibold text-accent-blue hover:underline"
                        >
                          {previewQuery.data.node_id}
                        </button>
                        {previewQuery.data.node_label && (
                          <span className="text-muted">({previewQuery.data.node_label})</span>
                        )}
                        {previewQuery.isFetching && <span className="text-[11px] text-muted">updating…</span>}
                      </div>
                      {previewQuery.data.error ? (
                        <div className="rounded border border-accent-red/40 bg-accent-red/10 p-2 font-mono text-[12px] text-accent-red">
                          {previewQuery.data.error}
                        </div>
                      ) : (
                        <JsonTreeViewer
                          value={previewQuery.data.resolved_input}
                          rootRef={previewQuery.data.node_id}
                          copyEnabled={false}
                        />
                      )}
                    </>
                  ) : (
                    <p className="text-[12px] text-muted">
                      No node is wired to branch{" "}
                      <code className="font-mono text-bright">{previewQuery.data.branch ?? "ok"}</code> yet. Drag a
                      node onto the canvas and connect it to preview its resolved inputs live.
                    </p>
                  )
                ) : null}
              </div>
            )}

            {tab === "events" && (
              <div className="flex flex-col gap-2">
                {debugJob.suppressed_events.length === 0 ? (
                  <p className="text-[12px] text-muted">
                    No events suppressed so far.
                    {suppressEvents
                      ? " Events emitted by nodes will appear here instead of starting other workflows."
                      : " Event suppression is currently off."}
                  </p>
                ) : (
                  debugJob.suppressed_events.map((ev, idx) => (
                    <div key={idx} className="rounded border border-subtle bg-elevated/40 p-2">
                      <div className="mb-1 flex items-center gap-2 text-[12px]">
                        <code className="rounded bg-accent-amber/15 px-1.5 py-0.5 font-mono text-[11px] text-accent-amber">
                          {ev.name}
                        </code>
                        <span className="text-muted">
                          from <code className="font-mono text-bright">{ev.node_id}</code>
                        </span>
                      </div>
                      <JsonView value={ev.data} className="max-h-36" />
                    </div>
                  ))
                )}
              </div>
            )}

            {tab === "workspace" && (
              <div className="flex flex-col gap-1.5">
                {debugJob.workspace_files.length === 0 ? (
                  <p className="text-[12px] text-muted">No files in this debug workspace yet.</p>
                ) : (
                  debugJob.workspace_files.map((f) => {
                    const encodedPath = f.rel_path.split("/").map(encodeURIComponent).join("/");
                    return (
                      <div
                        key={f.rel_path}
                        className="flex items-center gap-2 rounded border border-subtle bg-elevated/40 px-2.5 py-1.5 text-[12px]"
                      >
                        <code className="min-w-0 flex-1 truncate font-mono text-bright">{f.rel_path}</code>
                        <span className="shrink-0 font-mono text-[11px] text-muted">{formatBytes(f.size_bytes)}</span>
                        <a
                          href={`/api/v1/jobs/${debugJob.id}/workspace/${encodedPath}`}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="flex shrink-0 items-center gap-1 rounded border border-subtle px-2 py-0.5 text-[11px] text-accent-blue hover:bg-hover"
                        >
                          <Download className="size-3" aria-hidden /> Open
                        </a>
                      </div>
                    );
                  })
                )}
              </div>
            )}
          </div>
        </div>
      )}
    </section>
  );
}

function TabButton({
  active,
  onClick,
  children,
}: {
  active: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`flex items-center border-b-2 px-2.5 py-1.5 text-[12px] font-medium transition-colors ${
        active
          ? "border-accent-blue text-bright"
          : "border-transparent text-muted hover:text-bright"
      }`}
    >
      {children}
    </button>
  );
}

function safeUrl(raw: string): string | null {
  try {
    const parsed = new URL(raw);
    return parsed.protocol === "http:" || parsed.protocol === "https:" ? parsed.toString() : null;
  } catch {
    return null;
  }
}

function InlineDebugPrompt({
  jobId,
  prompt,
  onResumed,
}: {
  jobId: string;
  prompt: WaitingPrompt;
  onResumed: () => void;
}) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [note, setNote] = useState("");
  const [files, setFiles] = useState<File[]>([]);
  const fields = prompt.fields ?? [];
  const [values, setValues] = useState<Record<string, unknown>>(() =>
    Object.fromEntries(
      fields.map((f: PromptField) => [
        f.name,
        f.default !== undefined && f.default !== null ? f.default : f.field_type === "bool" ? false : "",
      ]),
    ),
  );

  const send = async (fn: () => Promise<unknown>, okMsg: string) => {
    setBusy(true);
    setError(null);
    try {
      await fn();
      toast({ kind: "success", message: okMsg });
      onResumed();
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  };

  const sendJson = (payload: Record<string, unknown>, okMsg: string) =>
    send(() => call(api.POST("/api/v1/jobs/{id}/resume", { params: { path: { id: jobId } }, body: payload })), okMsg);

  const submitInput = (e: FormEvent) => {
    e.preventDefault();
    const out: Record<string, unknown> = {};
    for (const f of fields) {
      const v = values[f.name];
      if (v === "" || v === undefined) continue;
      out[f.name] = f.field_type === "number" ? Number(v) : v;
    }
    void sendJson({ values: out }, "Submitted");
  };

  return (
    <div className="mb-3 flex flex-col gap-2.5 rounded border border-accent-amber/50 bg-accent-amber/10 p-3 text-[12px]">
      <div>
        <p className="font-semibold text-bright">{prompt.title}</p>
        {prompt.message && <p className="mt-0.5 max-h-60 overflow-y-auto whitespace-pre-wrap [overflow-wrap:anywhere] text-primary">{prompt.message}</p>}
      </div>

      {prompt.links && prompt.links.length > 0 && (
        <div className="flex flex-wrap gap-2">
          {prompt.links.map((l) => {
            const href = safeUrl(l.url);
            if (!href) return null;
            return (
              <a
                key={l.url}
                href={href}
                target="_blank"
                rel="noopener noreferrer"
                className="inline-flex max-w-full min-w-0 items-center gap-1 rounded border border-accent-blue/50 bg-accent-blue/10 px-2 py-0.5 text-[11px] text-accent-blue hover:bg-accent-blue/20"
              >
                <ExternalLink className="size-3 shrink-0" aria-hidden /> <span className="truncate">{l.label}</span>
              </a>
            );
          })}
        </div>
      )}

      {error !== null && <ErrorBanner error={error} />}

      {prompt.kind === "validation" && (
        <div className="flex flex-col gap-2">
          <textarea
            className={`${textareaClass} h-14 font-sans text-[12px]`}
            placeholder="Optional note…"
            value={note}
            onChange={(e) => setNote(e.target.value)}
          />
          <div className="flex gap-2">
            <Button
              size="sm"
              variant="success"
              icon={Check}
              busy={busy}
              onClick={() => void sendJson(note.trim() ? { approved: true, note: note.trim() } : { approved: true }, "Approved")}
            >
              Approve
            </Button>
            <Button
              size="sm"
              variant="danger"
              icon={X}
              disabled={busy}
              onClick={() => void sendJson(note.trim() ? { approved: false, note: note.trim() } : { approved: false }, "Rejected")}
            >
              Reject
            </Button>
          </div>
        </div>
      )}

      {prompt.kind === "input" && (
        <form onSubmit={submitInput} className="flex flex-col gap-2">
          <div className="grid grid-cols-1 gap-2 md:grid-cols-2">
            {fields.map((f) => {
              const set = (v: unknown) => setValues((all) => ({ ...all, [f.name]: v }));
              if (f.field_type === "bool") {
                return (
                  <label key={f.name} className="flex items-center gap-2">
                    <input
                      type="checkbox"
                      checked={values[f.name] === true}
                      onChange={(e) => set(e.target.checked)}
                      className="accent-[var(--accent-blue)]"
                    />
                    <span>{f.label}</span>
                  </label>
                );
              }
              return (
                <Field key={f.name} label={`${f.label}${f.required ? " *" : ""}`}>
                  {f.field_type === "select" ? (
                    <select className={inputClass} value={String(values[f.name] ?? "")} onChange={(e) => set(e.target.value)}>
                      <option value="">Select…</option>
                      {(f.options ?? []).map((opt) => (
                        <option key={opt} value={opt}>
                          {opt}
                        </option>
                      ))}
                    </select>
                  ) : (
                    <input
                      type={f.field_type === "number" ? "number" : "text"}
                      step="any"
                      required={f.required}
                      className={inputClass}
                      value={String(values[f.name] ?? "")}
                      onChange={(e) => set(e.target.value)}
                    />
                  )}
                </Field>
              );
            })}
          </div>
          <div className="flex gap-2">
            <Button size="sm" variant="primary" type="submit" busy={busy}>
              Submit
            </Button>
            <Button size="sm" disabled={busy} onClick={() => void sendJson({ cancelled: true }, "Cancelled")}>
              Cancel prompt
            </Button>
          </div>
        </form>
      )}

      {prompt.kind === "file_upload" && (
        <div className="flex flex-col gap-2">
          <FileDropZone
            files={files}
            onChange={setFiles}
            accept={prompt.accepted_extensions}
            multiple={prompt.allow_multiple_files}
          />
          <div className="flex gap-2">
            <Button
              size="sm"
              variant="primary"
              icon={Upload}
              busy={busy}
              disabled={files.length === 0}
              onClick={() =>
                void send(
                  () => postForm(`/api/v1/jobs/${jobId}/resume`, filesForm(files)),
                  `Uploaded ${files.length} file${files.length === 1 ? "" : "s"}`,
                )
              }
            >
              Upload & resume
            </Button>
            <Button size="sm" disabled={busy} onClick={() => void sendJson({ cancelled: true }, "Cancelled")}>
              Cancel prompt
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
