import { useState } from "react";
import { Bug } from "lucide-react";
import { api, call, filesForm, postForm } from "../../../api/client.ts";
import type { DebugJob, StartDebugRequest, WorkflowDefinition } from "../../../api/types.ts";
import { Button, ErrorBanner, Modal } from "../../../components/ui.tsx";
import FileDropZone from "../../../components/FileDropZone.tsx";
import { useRunInput } from "../../types/RunInputEditor.tsx";

/** Starts an interactive Studio debug session against the current (possibly unsaved) graph. */
export default function DebugRunModal({
  workflowId,
  workflowName,
  inputTypeId,
  definition,
  breakpoints,
  onStarted,
  onClose,
}: {
  workflowId: string;
  workflowName: string;
  inputTypeId?: string | null;
  definition: WorkflowDefinition;
  breakpoints: Set<string>;
  onStarted: (job: DebugJob) => void;
  onClose: () => void;
}) {
  const { input, error: inputError, editor } = useRunInput(inputTypeId, workflowId, 6);
  const [files, setFiles] = useState<File[]>([]);
  const [bypassDedup, setBypassDedup] = useState(true);
  const [suppressEvents, setSuppressEvents] = useState(true);
  // Default to step mode when no breakpoints are set so the user can inspect right away.
  const [stepMode, setStepMode] = useState(breakpoints.size === 0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  async function start() {
    setBusy(true);
    setError(null);
    try {
      const options: StartDebugRequest = {
        input,
        definition,
        breakpoints: [...breakpoints].sort(),
        step_mode: stepMode,
        bypass_dedup: bypassDedup,
        suppress_events: suppressEvents,
      };
      const job: DebugJob = files.length
        ? await postForm<DebugJob>(`/api/v1/workflows/${workflowId}/debug`, filesForm(files, "options", options))
        : await call(api.POST("/api/v1/workflows/{id}/debug", { params: { path: { id: workflowId } }, body: options }));
      onStarted(job);
      onClose();
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={`Debug ${workflowName}`}
      onClose={onClose}
      width="max-w-xl"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" icon={Bug} busy={busy} disabled={!!inputError} onClick={() => void start()}>
            Start debug run
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <p className="text-[12px] text-muted">
          Runs your current canvas draft (no need to save or activate) without writing to job history.
          {breakpoints.size > 0
            ? ` ${breakpoints.size} breakpoint${breakpoints.size === 1 ? "" : "s"} active.`
            : " Click the red dot on any node to add breakpoints."}
        </p>

        {error !== null && <ErrorBanner error={error} />}

        <div className="flex flex-col gap-2 rounded border border-subtle bg-elevated/40 p-3 text-[13px]">
          <label className="flex cursor-pointer items-start gap-2">
            <input
              type="checkbox"
              checked={bypassDedup}
              onChange={(e) => setBypassDedup(e.target.checked)}
              className="mt-0.5 size-4 accent-[var(--accent-blue)]"
            />
            <span>
              <span className="font-medium text-bright">Bypass deduplicate</span>
              <span className="block text-[11px] text-muted">
                Treat previously seen keys as new and do not write to <code className="font-mono">dedup_keys</code>.
              </span>
            </span>
          </label>
          <label className="flex cursor-pointer items-start gap-2">
            <input
              type="checkbox"
              checked={suppressEvents}
              onChange={(e) => setSuppressEvents(e.target.checked)}
              className="mt-0.5 size-4 accent-[var(--accent-blue)]"
            />
            <span>
              <span className="font-medium text-bright">Suppress emitted events</span>
              <span className="block text-[11px] text-muted">
                Capture emitted events for inspection instead of starting downstream workflows.
              </span>
            </span>
          </label>
          <label className="flex cursor-pointer items-start gap-2">
            <input
              type="checkbox"
              checked={stepMode}
              onChange={(e) => setStepMode(e.target.checked)}
              className="mt-0.5 size-4 accent-[var(--accent-amber)]"
            />
            <span>
              <span className="font-medium text-bright">Pause after every node (step mode)</span>
              <span className="block text-[11px] text-muted">
                Inspect each step one by one, even on nodes without a red breakpoint dot.
              </span>
            </span>
          </label>
        </div>

        {editor}
        <div className="flex flex-col gap-1 text-[13px]">
          <span className="text-muted">Files ($input.files)</span>
          <FileDropZone files={files} onChange={setFiles} />
        </div>
      </div>
    </Modal>
  );
}
