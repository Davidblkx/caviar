import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { api, call, errorMessage } from "../../api/client.ts";
import type { RetryMode } from "../../api/types.ts";
import { useToast } from "../../components/Toast.tsx";

/** Retry / cancel / dismiss with toasts; `busy` names the action in flight. */
export function useJobActions() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [busy, setBusy] = useState<string | null>(null);

  const run = async (key: string, success: string, fn: () => Promise<unknown>): Promise<boolean> => {
    setBusy(key);
    try {
      await fn();
      toast({ kind: "success", message: success });
      return true;
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
      return false;
    } finally {
      setBusy(null);
      void queryClient.invalidateQueries({ queryKey: ["jobs"] });
      void queryClient.invalidateQueries({ queryKey: ["history"] });
    }
  };

  return {
    busy,
    retry: (id: string, mode: RetryMode) =>
      run(`${mode}:${id}`, mode === "step" ? "Retrying the failed step" : "Restarted on the latest workflow version", () =>
        call(api.POST("/api/v1/jobs/{id}/retry", { params: { path: { id } }, body: { mode } })),
      ),
    cancel: (id: string) =>
      window.confirm("Cancel this job? It is archived as cancelled and its workspace is deleted.")
        ? run(`cancel:${id}`, "Job cancelled", () => call(api.POST("/api/v1/jobs/{id}/cancel", { params: { path: { id } } })))
        : Promise.resolve(false),
    dismiss: (id: string) =>
      run(`dismiss:${id}`, "Moved to history", () =>
        call(api.POST("/api/v1/jobs/{id}/dismiss", { params: { path: { id } } })),
      ),
  };
}
