// Live updates from `GET /api/v1/stream`: each event invalidates the cached queries it
// affects, so every screen refreshes itself.

import { useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useToast } from "../components/Toast.tsx";

export type StreamStatus = "connecting" | "connected" | "reconnecting";

interface JobEvent {
  job_id: string;
  workflow_id: string;
  is_debug?: boolean;
}

const MAX_RETRY_MS = 30_000;
const BATCH_MS = 150;

export function useEventStream(): StreamStatus {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [status, setStatus] = useState<StreamStatus>("connecting");

  useEffect(() => {
    let source: EventSource | null = null;
    let timer: number | undefined;
    let delay = 1000;
    let missedEvents = false;

    // A running job emits bursts of events. Each invalidation cancels the refetch already
    // in flight, so coalesce a burst into one refetch per query prefix.
    const pending = new Set<string>();
    let flushTimer: number | undefined;
    const invalidate = (prefix: string) => {
      pending.add(prefix);
      flushTimer ??= window.setTimeout(() => {
        flushTimer = undefined;
        for (const key of pending) void queryClient.invalidateQueries({ queryKey: [key] });
        pending.clear();
      }, BATCH_MS);
    };
    // `["jobs"]` covers every job's detail query too.
    const invalidateJob = () => {
      invalidate("jobs");
      invalidate("history");
    };

    const connect = () => {
      const es = new EventSource("/api/v1/stream", { withCredentials: true });
      source = es;

      es.onopen = () => {
        setStatus("connected");
        delay = 1000;
        // Whatever changed while disconnected was not announced: refetch everything.
        if (missedEvents) void queryClient.invalidateQueries();
        missedEvents = false;
      };

      es.onerror = () => {
        setStatus("reconnecting");
        missedEvents = true;
        if (es.readyState === EventSource.CLOSED) {
          // The browser gave up (e.g. the session expired): check the session, retry later.
          es.close();
          void queryClient.invalidateQueries({ queryKey: ["auth", "me"] });
          timer = window.setTimeout(connect, delay);
          delay = Math.min(delay * 2, MAX_RETRY_MS);
        }
      };

      const on = <T,>(name: string, handle: (data: T) => void) => {
        es.addEventListener(name, (event) => {
          try {
            handle(JSON.parse((event as MessageEvent<string>).data) as T);
          } catch {
            // Ignore malformed events.
          }
        });
      };

      const handleJobEvent = (e: JobEvent) => {
        if (e.is_debug) {
          invalidate("debug");
        } else {
          invalidateJob();
        }
      };
      on<JobEvent>("job.updated", handleJobEvent);
      on<JobEvent>("job.step", handleJobEvent);
      on<JobEvent>("job.archived", invalidateJob);
      on<JobEvent & { title: string }>("job.waiting_user", (e) => {
        invalidateJob();
        toast({
          kind: "info",
          message: `Waiting for you: ${e.title}`,
          link: { to: "/action-needed", label: "Open Action Needed" },
        });
      });
      on<{ domain: string }>("domain.changed", (e) => {
        invalidate(e.domain);
      });
      // The server dropped events for this client: refetch everything shown.
      on<unknown>("resync", () => void queryClient.invalidateQueries());
    };

    connect();
    return () => {
      window.clearTimeout(timer);
      window.clearTimeout(flushTimer);
      source?.close();
    };
  }, [queryClient, toast]);

  return status;
}
