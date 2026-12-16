import { useState } from "react";
import { errorMessage, fetchFile } from "../../api/client.ts";
import { useToast } from "../../components/Toast.tsx";
import { shortId } from "../../lib/format.ts";

/** The run as a JSON file, with secrets already removed by the server. */
export async function fetchRunExport(jobId: string): Promise<{ blob: Blob; filename: string }> {
  const { blob, filename } = await fetchFile(`/api/v1/jobs/${encodeURIComponent(jobId)}/export`);
  return { blob, filename: filename ?? `caviar-run-${shortId(jobId)}.json` };
}

function saveBlob(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  // Some browsers start reading the URL only after the click handler returns.
  window.setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

/** Downloads a run's JSON export; errors show as a toast. */
export function useRunExport() {
  const toast = useToast();
  const [exporting, setExporting] = useState(false);
  const exportRun = async (jobId: string) => {
    setExporting(true);
    try {
      const { blob, filename } = await fetchRunExport(jobId);
      saveBlob(blob, filename);
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
    } finally {
      setExporting(false);
    }
  };
  return { exporting, exportRun };
}
