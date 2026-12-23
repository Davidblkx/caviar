// Query hooks and cache keys. Keys start with the domain the SSE stream invalidates:
// "jobs", "history", "finance", "packages", "tickets".

import { useMemo } from "react";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { api, call } from "./client.ts";
import type { EventCategory, HistoryStatus, JobStatus, PackageStatus, TicketEventStatus, WorkflowSummary } from "./types.ts";

export interface JobFilter {
  status?: JobStatus;
  workflow_id?: string;
  limit?: number;
  offset?: number;
}

export function useJobs(filter: JobFilter = {}) {
  return useQuery({
    queryKey: ["jobs", "list", filter],
    queryFn: () => call(api.GET("/api/v1/jobs", { params: { query: filter } })),
    placeholderData: keepPreviousData,
  });
}

/** Every job waiting for the user (Action Needed queue and the sidebar badge). */
export function useWaitingJobs() {
  return useJobs({ status: "waiting_user", limit: 500 });
}

export function useJob(id: string | undefined) {
  return useQuery({
    queryKey: ["jobs", id],
    queryFn: () => call(api.GET("/api/v1/jobs/{id}", { params: { path: { id: id! } } })),
    enabled: !!id,
  });
}

/** Child jobs of a job's `for_each` steps (refreshed by SSE job events). */
export function useJobChildren(id: string | undefined, poll = false) {
  return useQuery({
    queryKey: ["jobs", id, "children"],
    queryFn: () => call(api.GET("/api/v1/jobs/{id}/children", { params: { path: { id: id! } } })),
    enabled: !!id,
    refetchInterval: poll ? 10_000 : false,
  });
}

export interface HistoryFilter {
  status?: HistoryStatus;
  workflow_id?: string;
  limit?: number;
  offset?: number;
}

export function useHistory(filter: HistoryFilter = {}) {
  return useQuery({
    queryKey: ["history", "list", filter],
    queryFn: () => call(api.GET("/api/v1/history", { params: { query: filter } })),
    placeholderData: keepPreviousData,
  });
}

export function useHistoryEntry(id: string | undefined) {
  return useQuery({
    queryKey: ["history", id],
    queryFn: () => call(api.GET("/api/v1/history/{id}", { params: { path: { id: id! } } })),
    enabled: !!id,
  });
}

export function useFinanceSummary(month?: string) {
  return useQuery({
    queryKey: ["finance", "summary", month ?? "current"],
    queryFn: () => call(api.GET("/api/v1/finance/summary", { params: { query: { month } } })),
  });
}

export interface PackageFilter {
  status?: PackageStatus;
  active_only?: boolean;
  limit?: number;
}

export function usePackages(filter: PackageFilter = {}) {
  return useQuery({
    queryKey: ["packages", "list", filter],
    queryFn: () => call(api.GET("/api/v1/packages", { params: { query: filter } })),
  });
}

export interface TicketEventFilter {
  status?: TicketEventStatus;
  category?: EventCategory;
  upcoming_only?: boolean;
  user_id?: string;
  shared_only?: boolean;
  search?: string;
  limit?: number;
  offset?: number;
}

/** Events (concerts, trips, …) with their tickets. */
export function useTicketEvents(filter: TicketEventFilter = {}) {
  return useQuery({
    queryKey: ["tickets", "events", filter],
    queryFn: () => call(api.GET("/api/v1/tickets/events", { params: { query: filter } })),
  });
}

/** One event, for links to events outside the loaded list. */
export function useTicketEvent(id: string | null) {
  return useQuery({
    queryKey: ["tickets", "event", id],
    queryFn: () => call(api.GET("/api/v1/tickets/events/{id}", { params: { path: { id: id! } } })),
    enabled: !!id,
  });
}

export function useWorkflows() {
  return useQuery({
    queryKey: ["workflows"],
    queryFn: () => call(api.GET("/api/v1/workflows")),
  });
}

/** Workflows by id, or `undefined` until they are loaded. */
export function useWorkflowsById(): Map<string, WorkflowSummary> | undefined {
  const { data } = useWorkflows();
  return useMemo(() => data && new Map(data.map((w) => [w.id, w])), [data]);
}

export function useWorkflow(id: string | undefined) {
  return useQuery({
    queryKey: ["workflows", id],
    queryFn: () => call(api.GET("/api/v1/workflows/{id}", { params: { path: { id: id! } } })),
    enabled: !!id,
  });
}

export function useNodeCatalog() {
  return useQuery({
    queryKey: ["catalog", "nodes"],
    queryFn: () => call(api.GET("/api/v1/nodes/catalog")),
    staleTime: Infinity,
  });
}

export function useExpressionFunctions() {
  return useQuery({
    queryKey: ["catalog", "expression-functions"],
    queryFn: () => call(api.GET("/api/v1/expressions/functions")),
    staleTime: Infinity,
  });
}

export const ASSIST_MODELS_KEY = ["expressions", "assist", "models"];

/** Models of the expression assistant (they depend on the API keys in Settings). */
export function useAssistModels() {
  return useQuery({
    queryKey: ASSIST_MODELS_KEY,
    queryFn: () => call(api.GET("/api/v1/expressions/assist/models")),
    staleTime: 30_000,
  });
}

export function useEventCatalog() {
  return useQuery({
    queryKey: ["catalog", "events"],
    queryFn: () => call(api.GET("/api/v1/events/catalog")),
    staleTime: Infinity,
  });
}

/** Every workflow folder (a flat list; `parent_id` gives the tree). */
export function useWorkflowFolders() {
  return useQuery({
    queryKey: ["workflow-folders"],
    queryFn: () => call(api.GET("/api/v1/workflow-folders")),
  });
}
