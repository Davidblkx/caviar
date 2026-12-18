import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Play } from "lucide-react";
import { api, call, filesForm, postForm } from "../../../api/client.ts";
import type { JobSummary } from "../../../api/types.ts";
import { Button, ErrorBanner, Modal } from "../../../components/ui.tsx";
import FileDropZone from "../../../components/FileDropZone.tsx";
import { useToast } from "../../../components/Toast.tsx";
import { useRunInput } from "../../types/RunInputEditor.tsx";

/**
 * Runs a workflow now with `$input` (a typed form when the workflow has an input type, or
 * raw JSON) and uploaded files (`$input.files`).
 */
export default function ManualRunModal({
  workflowId,
  workflowName,
  inputTypeId,
  onClose,
}: {
  workflowId: string;
  workflowName: string;
  inputTypeId?: string | null;
  onClose: () => void;
}) {
  const toast = useToast();
  const queryClient = useQueryClient();
  const { input, error: inputError, editor } = useRunInput(inputTypeId, workflowId);
  const [files, setFiles] = useState<File[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  async function run() {
    setBusy(true);
    setError(null);
    try {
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
          <Button variant="primary" icon={Play} busy={busy} disabled={!!inputError} onClick={() => void run()}>
            Run now
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {error !== null && <ErrorBanner error={error} />}
        {editor}
        <div className="flex flex-col gap-1 text-[13px]">
          <span className="text-muted">Files ($input.files)</span>
          <FileDropZone files={files} onChange={setFiles} />
        </div>
      </div>
    </Modal>
  );
}
