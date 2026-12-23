// Short names for generated schemas, plus the shapes of JSON the API passes through
// untyped (job prompts, traces and node results are stored as JSON by the engine).

import type { components } from "./schema";

type S = components["schemas"];

export type JobStatus = S["JobStatus"];
export type HistoryStatus = S["HistoryStatus"];
export type JobSummary = S["JobSummaryDto"];
export type JobDetail = S["JobDetailDto"];
export type JobList = S["JobListResponse"];
export type HistoryEntry = S["HistoryEntryDto"];
export type HistoryDetail = S["HistoryDetailDto"];
export type RetryMode = S["RetryMode"];
export type WorkspaceFile = S["WorkspaceFileDto"];
export type DedupEntry = S["DedupEntryDto"];
export type DedupScopeSummary = S["DedupScopeSummaryDto"];

export type Workflow = S["WorkflowDto"];
export type WorkflowSummary = S["WorkflowSummaryDto"];
export type WorkflowInput = S["WorkflowInput"];
export type WorkflowFolder = S["WorkflowFolderDto"];
export type WorkflowFolderInput = S["WorkflowFolderInput"];
export type TypeFolder = S["TypeFolderDto"];
export type TypeFolderInput = S["TypeFolderInput"];
export type WorkflowNode = S["WorkflowNodeDto"];
export type WorkflowDefinition = S["WorkflowDefinitionDto"];
export type WorkflowStatus = S["WorkflowStatus"];
export type ValidationIssue = S["ValidationIssue"];
export type RetryPolicy = S["RetryPolicyDto"];

export type NodeCatalogEntry = S["NodeCatalogEntryDto"];
export type NodeBranch = S["NodeBranchDto"];
export type NodeField = S["NodeFieldDto"];
export type NodeFieldType = S["NodeFieldTypeDto"];

export type GitHubStatus = S["GitHubStatusDto"];
export type GitHubIssueKind = S["GitHubIssueKind"];
export type CreateGitHubIssueRequest = S["CreateGitHubIssueRequest"];
export type CreateGitHubIssueResponse = S["CreateGitHubIssueResponse"];

export type ExprFunction = S["ExprFunctionDto"];
export type ExpressionMode = S["ExpressionModeDto"];
export type ExpectedJsonKind = S["ExpectedJsonKindDto"];
export type ValidateExpressionRequest = S["ValidateExpressionRequest"];
export type ValidateExpressionResponse = S["ValidateExpressionResponse"];
export type NodeCategory = S["NodeCategoryDto"];
export type EventCatalogEntry = S["EventCatalogEntryDto"];

export type CustomType = S["CustomTypeDto"];
export type CustomTypeInput = S["CustomTypeInput"];
export type CustomTypeKind = S["CustomTypeKind"];
export type BatchCreateTypeItem = S["BatchCreateTypeItem"];
export type BatchCreateTypesRequest = S["BatchCreateTypesRequest"];
export type TypeFieldSpec = S["TypeFieldSpec"];
export type TypeFieldKind = S["TypeFieldKind"];

export type FinanceSummary = S["FinanceSummaryDto"];
export type BudgetStatus = S["BudgetStatusDto"];
export type Package = S["PackageDto"];
export type PackageStatus = S["PackageStatus"];
export type TicketEvent = S["TicketEventDto"];
export type EventTicket = S["EventTicketDto"];
export type EventTicketInput = S["EventTicketInput"];
export type EventCategory = S["EventCategory"];
export type TicketEventStatus = S["TicketEventStatus"];
export type TicketKind = S["TicketKind"];
export type CreateTicketEventRequest = S["CreateTicketEventRequest"];
export type InvoiceStatus = S["InvoiceStatus"];

export type AuthMe = S["AuthMeResponse"];
export type ApiToken = S["ApiTokenDto"];
export type TokenScope = S["TokenScope"];
export type ConfigResponse = S["ConfigResponse"];
export type ConfigField = S["ConfigFieldSchemaDto"];
export type ProtonStatus = S["ProtonBridgeStatus"];
export type UploadedFile = S["UploadedFileDto"];
export type SseEvent = S["SseEvent"];

export type DebugJob = S["DebugJobDto"];
export type DebugAdvanceAction = S["DebugAdvanceAction"];
export type DebugAdvanceRequest = S["DebugAdvanceRequest"];
export type DebugPreviewRequest = S["DebugPreviewRequest"];
export type DebugPreviewResponse = S["DebugPreviewResponse"];
export type StartDebugRequest = S["StartDebugRequest"];
export type SuppressedEvent = S["SuppressedEventDto"];

/** `job.waiting_prompt`: what a paused job asks of the user. */
export interface WaitingPrompt {
  kind: "validation" | "input" | "file_upload";
  title: string;
  message: string;
  links?: { label: string; url: string }[];
  fields?: PromptField[];
  accepted_extensions?: string[];
  allow_multiple_files?: boolean;
  details?: unknown;
}

export interface PromptField {
  name: string;
  label: string;
  field_type: "text" | "number" | "bool" | "select" | "date" | "datetime";
  required?: boolean;
  options?: string[];
  default?: unknown;
}

/** One node execution in `job.trace`. */
export interface TraceEntry {
  node_id: string;
  node_key: string;
  attempt: number;
  started_at: string;
  finished_at: string;
  duration_ms: number;
  outcome: "next" | "complete" | "wait_user" | "wait_until" | "retry" | "fail" | "waiting_children";
  branch?: string | null;
  error?: string | null;
  /** Partial output of a `retry`/`fail` attempt (e.g. an unparseable LLM reply). */
  output?: unknown;
}

/** `job.results`: the latest output of each node that ran, by node id. */
export type NodeResults = Record<string, { branch: string; value: unknown }>;

export function asTrace(value: unknown): TraceEntry[] {
  return Array.isArray(value) ? (value as TraceEntry[]) : [];
}

export function asResults(value: unknown): NodeResults {
  return value && typeof value === "object" && !Array.isArray(value) ? (value as NodeResults) : {};
}

export function asPrompt(value: unknown): WaitingPrompt | null {
  return value && typeof value === "object" && "kind" in value ? (value as WaitingPrompt) : null;
}

export type AssistModelOption = S["AssistModelOptionDto"];
export type AssistModelsResponse = S["AssistModelsResponse"];
export type AssistChatMessage = S["AssistChatMessageDto"];
export type AssistExpressionRequest = S["AssistExpressionRequest"];
export type AssistExpressionResponse = S["AssistExpressionResponse"];
