import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Play } from "lucide-react";
import { api, call, errorMessage, filesForm, postForm } from "../../../api/client.ts";
import type { JobSummary } from "../../../api/types.ts";
import { Button, ErrorBanner, Field, Modal, textareaClass } from "../../../components/ui.tsx";
import FileDropZone from "../../../components/FileDropZone.tsx";
import { useToast } from "../../../components/Toast.tsx";

/** Runs a workflow now with optional JSON `$input` and uploaded files (`$input.files`). */
export default function ManualRunModal({
  workflowId,
  workflowName,
  onClose,
}: {
  workflowId: string;
  workflowName: string;
  onClose: () => void;
}) {
  const toast = useToast();
  const queryClient = useQueryClient();
  const [json, setJson] = useState("{\n  \n}");
  const [files, setFiles] = useState<File[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  let parsed: unknown = {};
  let jsonError: string | null = null;
  if (json.trim()) {
    try {
      parsed = JSON.parse(json);
      if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) jsonError = "Input must be a JSON object";
    } catch (e) {
      jsonError = errorMessage(e);
    }
  }

  async function run() {
    setBusy(true);
    setError(null);
    try {
      const input = parsed as Record<string, unknown>;
      const job: JobSummary = files.length
        ? await postForm<JobSummary>(`/api/v1/workflows/${workflowId}/run`, filesForm(files, "input", input))
        : await call(api.POST("/api/v1/workflows/{id}/run", { params: { path: { id: workflowId } }, body: { input } }));
      void queryClient.invalidateQueries({ queryKey: ["jobs"] });
      toast({ kind: "success", message: `Started ${workflowName}`, link: { to: `/jobs/${job.id}`, label: "View job" } });
      onClose();
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={`Run ${workflowName}`}
      onClose={onClose}
      width="max-w-xl"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" icon={Play} busy={busy} disabled={!!jsonError} onClick={() => void run()}>
            Run now
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {error !== null && <ErrorBanner error={error} />}
        <Field label="Input ($input)" hint="JSON object available to every node as {{$input.…}}." error={jsonError}>
          <textarea
            className={`${textareaClass} h-32`}
            value={json}
            onChange={(e) => setJson(e.target.value)}
            spellCheck={false}
          />
        </Field>
        <div className="flex flex-col gap-1 text-[13px]">
          <span className="text-muted">Files ($input.files)</span>
          <FileDropZone files={files} onChange={setFiles} />
        </div>
      </div>
    </Modal>
  );
}
