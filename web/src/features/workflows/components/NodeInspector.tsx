import { useRef, useState } from "react";
import { AlertTriangle, BookOpen, ChevronDown, ChevronRight, ExternalLink, Trash2 } from "lucide-react";
import type { NodeCatalogEntry, NodeField, RetryPolicy, ValidationIssue, WorkflowSummary } from "../../../api/types.ts";
import DurationInput from "../../../components/DurationInput.tsx";
import { Button, inputClass, inputCls } from "../../../components/ui.tsx";
import { Link } from "react-router-dom";
import { useWorkflows } from "../../../api/queries.ts";
import InlineTypeFieldsEditor, { isShortType } from "../../types/InlineTypeFieldsEditor.tsx";
import TypePicker from "../../types/TypePicker.tsx";
import { typeQualifiedName, type TypesById } from "../../types/typeModel.ts";
import { useCustomTypes, useTypeFoldersById, useTypesById } from "../../types/typesApi.ts";
import { CATEGORY_META, useStudio } from "../studioContext.ts";
import { LLM_NODE_KEYS, isValidNodeId, type StudioNode, type StudioNodeData } from "../graphUtils.ts";
import AwaitInputFieldsEditor from "./AwaitInputFieldsEditor.tsx";
import DecisionQuestionsEditor from "./DecisionQuestionsEditor.tsx";
import { ExpressionInput, FieldEditor } from "./FieldEditors.tsx";
import TransformFieldsEditor from "./TransformFieldsEditor.tsx";
import SwitchCaseEditor, { readCases } from "./SwitchCaseEditor.tsx";
import type { PickerScope } from "./VariablePickerPopover.tsx";

const NODE_DOCS_BASE = "https://github.com/Davidblkx/caviar/blob/main/docs/nodes";

/** IMAP folders every Proton Mail Bridge account has. */
const PROTON_FOLDERS = ["INBOX", "All Mail", "Archive", "Sent", "Starred", "Drafts", "Spam", "Trash"];

/** Right-hand panel: everything about the selected node. */
export default function NodeInspector({
  workflowId,
  node,
  entry,
  issues,
  scope,
  takenIds,
  onChange,
  onRename,
  onRenameBranch,
  onDelete,
}: {
  /** The workflow being edited (a `for_each` must not run it again). */
  workflowId: string;
  node: StudioNode;
  entry: NodeCatalogEntry | undefined;
  issues: ValidationIssue[];
  scope: PickerScope;
  takenIds: Set<string>;
  onChange: (patch: Partial<StudioNodeData>) => void;
  onRename: (newId: string) => void;
  onRenameBranch: (from: string, to: string) => void;
  onDelete: () => void;
}) {
  const types = useCustomTypes(workflowId);
  const typesById = useTypesById(workflowId);
  const meta = entry ? CATEGORY_META[entry.category] : null;
  const Icon = meta?.icon;
  const setInput = (name: string, value: unknown) => {
    const input = { ...node.data.input };
    if (value === undefined) delete input[name];
    else input[name] = value;
    onChange({ input });
  };

  return (
    <div className="flex flex-col gap-4 p-4">
      <header className="flex items-start gap-2">
        {Icon && <Icon className="mt-0.5 size-4 shrink-0" style={{ color: meta.color }} aria-hidden />}
        <div className="min-w-0">
          <h2 className="font-semibold text-bright">{entry?.name ?? node.data.node_key}</h2>
          <p className="text-[12px] leading-snug text-muted">
            {entry?.description ?? `Unknown node \`${node.data.node_key}\`: it is not in this server's catalog.`}
          </p>
          {entry && (
            <a
              href={`${NODE_DOCS_BASE}/${encodeURIComponent(entry.key)}.md`}
              target="_blank"
              rel="noopener noreferrer"
              className="mt-1.5 inline-flex items-center gap-1 text-[11px] font-medium text-accent-blue hover:underline"
            >
              <BookOpen className="size-3" aria-hidden />
              Docs & examples
              <ExternalLink className="size-2.5 opacity-80" aria-hidden />
            </a>
          )}
        </div>
      </header>

      {issues.length > 0 && (
        <ul className="flex flex-col gap-1 rounded border border-accent-red/40 bg-accent-red/10 p-2 text-[12px] text-accent-red">
          {issues.map((issue, i) => (
            <li key={i} className="flex gap-1.5">
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" aria-hidden />
              <span>
                {issue.field && <code className="font-mono">{issue.field}: </code>}
                {issue.message}
              </span>
            </li>
          ))}
        </ul>
      )}

      <div className="grid grid-cols-2 gap-3">
        <NodeIdField key={node.id} id={node.id} taken={takenIds} onRename={onRename} />
        <label className="flex flex-col gap-1 text-[12px]">
          <span className="text-muted">Label</span>
          <input
            className={inputClass}
            value={node.data.label ?? ""}
            placeholder={entry?.name}
            onChange={(e) => onChange({ label: e.target.value || undefined })}
          />
        </label>
      </div>

      {/* Gemini enforces its type through the `output_type_id` input instead. */}
      {node.data.node_key !== "gemini" && (
        <OutputTypeField
          workflowId={workflowId}
          value={node.data.output_type_id ?? null}
          typesById={typesById}
          llm={LLM_NODE_KEYS.has(node.data.node_key)}
          onChange={(output_type_id) => onChange({ output_type_id })}
        />
      )}

      {entry && entry.inputs.length > 0 && (
        <section className="flex flex-col gap-3">
          <h3 className="text-[11px] font-semibold tracking-wide text-muted uppercase">Inputs</h3>
          {entry.inputs.map((field) =>
            entry.key === "switch" && field.name === "cases" ? (
              <SwitchCaseEditor
                key={`${node.id}:cases`}
                cases={readCases(node.data.input.cases)}
                onChange={(cases) => setInput("cases", cases)}
                onRenameBranch={onRenameBranch}
                scope={scope}
              />
            ) : (entry.key === "for_each" || entry.key === "invoke_workflow") && field.name === "workflow_id" ? (
              <StructuredOrRaw
                key={`${node.id}:workflow_id`}
                field={field}
                value={node.data.input.workflow_id}
                onChange={(v) => setInput("workflow_id", v)}
                scope={scope}
                hint={entry.key === "for_each" ? "run once per element" : "workflow to run"}
              >
                <SubWorkflowPicker
                  value={typeof node.data.input.workflow_id === "string" ? node.data.input.workflow_id : ""}
                  currentId={workflowId}
                  typeNames={typesById}
                  onChange={(id) => setInput("workflow_id", id || undefined)}
                />
              </StructuredOrRaw>
            ) : (entry.key === "proton_mail_reader" || entry.key === "proton_mail_download") && field.name === "folder" ? (
              <StructuredOrRaw
                key={`${node.id}:folder`}
                field={field}
                value={node.data.input.folder}
                onChange={(v) => setInput("folder", v)}
                scope={scope}
                hint="Proton Bridge IMAP folder"
              >
                <ProtonFolderPicker value={node.data.input.folder} onChange={(v) => setInput("folder", v)} scope={scope} />
              </StructuredOrRaw>
            ) : entry.key === "for_each" && field.name === "on_item_error" ? (
              <StructuredOrRaw
                key={`${node.id}:on_item_error`}
                field={field}
                value={node.data.input.on_item_error}
                onChange={(v) => setInput("on_item_error", v)}
                scope={scope}
                hint="when a sub-job fails"
              >
                {(() => {
                  const raw = typeof node.data.input.on_item_error === "string" ? node.data.input.on_item_error : "";
                  const known = raw === "" || raw === "fail_fast" || raw === "collect_all";
                  return (
                    <select
                      className={inputClass}
                      value={known ? raw || "fail_fast" : "__custom__"}
                      onChange={(e) => setInput("on_item_error", e.target.value === "fail_fast" ? undefined : e.target.value)}
                      aria-label="on_item_error"
                    >
                      {!known && (
                        <option value="__custom__" disabled>
                          {raw.includes("{{") ? `Template: ${raw}` : `Custom: ${raw}`}
                        </option>
                      )}
                      <option value="fail_fast">Fail fast (stop on first error)</option>
                      <option value="collect_all">Collect all (continue on errors)</option>
                    </select>
                  );
                })()}
              </StructuredOrRaw>
            ) : (entry.key === "finance_create_invoice" || entry.key === "finance_update_invoice") && field.name === "status" ? (
              <StructuredOrRaw
                key={`${node.id}:status`}
                field={field}
                value={node.data.input.status}
                onChange={(v) => setInput("status", v)}
                scope={scope}
                hint="manual invoice status"
                rawLabel="{{ }}"
              >
                {(() => {
                  const raw = typeof node.data.input.status === "string" ? node.data.input.status : "";
                  const known = raw === "" || raw === "undefined" || raw === "unpaid" || raw === "paid" || raw === "cancelled";
                  return (
                    <select
                      className={inputClass}
                      value={known ? raw : "__custom__"}
                      onChange={(e) => setInput("status", e.target.value || undefined)}
                      aria-label="status"
                    >
                      {!known && (
                        <option value="__custom__" disabled>
                          {raw.includes("{{") ? `Template: ${raw}` : `Custom: ${raw}`}
                        </option>
                      )}
                      <option value="">
                        {entry.key === "finance_create_invoice" ? "Default (undefined)" : "Keep existing"}
                      </option>
                      <option value="undefined">Undefined</option>
                      <option value="unpaid">Not Paid (unpaid)</option>
                      <option value="paid">Paid</option>
                      <option value="cancelled">Cancelled</option>
                    </select>
                  );
                })()}
              </StructuredOrRaw>
            ) : entry.key === "gemini" && field.name === "output_type_id" ? (
              <StructuredOrRaw
                key={`${node.id}:output_type_id`}
                field={field}
                value={node.data.input.output_type_id}
                onChange={(v) => {
                  // Keep `node.data.output_type_id` in sync even when edited in raw mode.
                  const input = { ...node.data.input };
                  if (v === undefined) delete input.output_type_id;
                  else input.output_type_id = v;
                  const synced = typeof v === "string" && typesById.has(v) ? v : null;
                  onChange({ input, output_type_id: synced });
                }}
                scope={scope}
                hint="enforced JSON schema"
              >
                <OutputTypeField
                  workflowId={workflowId}
                  value={typeof node.data.input.output_type_id === "string" ? node.data.input.output_type_id || null : null}
                  typesById={typesById}
                  llm
                  hideLabel
                  onChange={(id) => {
                    // Keep the node's output type in step for parsed.… variable hints.
                    const input = { ...node.data.input };
                    if (id) input.output_type_id = id;
                    else delete input.output_type_id;
                    onChange({ input, output_type_id: id });
                  }}
                />
              </StructuredOrRaw>
            ) : entry.key === "transform" && field.name === "fields" ? (
              <StructuredOrRaw
                key={`${node.id}:fields:${node.data.output_type_id ?? ""}`}
                field={field}
                value={node.data.input.fields}
                onChange={(v) => setInput("fields", v)}
                scope={scope}
                hint="output key → template or expression"
              >
                <TransformFieldsEditor
                  key={`${node.data.output_type_id ?? ""}:${node.data.output_type_id ? (typesById.get(node.data.output_type_id)?.updated_at ?? "") : ""}`}
                  value={node.data.input.fields}
                  onChange={(v) => setInput("fields", v)}
                  scope={scope}
                  outputTypeId={node.data.output_type_id}
                  typesById={typesById}
                  evalExpressions={node.data.input.eval_expressions === true}
                  hasBase={isConfigured(node.data.input.base)}
                />
              </StructuredOrRaw>
            ) : (entry.key === "transform" && field.name === "base") || (entry.key === "merge" && field.name === "value") ? (
              <PassThroughField
                key={`${node.id}:${field.name}`}
                field={field}
                value={node.data.input[field.name]}
                onChange={(v) => setInput(field.name, v)}
                scope={scope}
                placeholder={entry.key === "merge" ? "{{$}} (default) or {{$parsed ?? $}}" : "{{$}} or {{$parsed ?? $}}"}
                evalExpressions={entry.key === "transform" && node.data.input.eval_expressions === true}
              />
            ) : entry.key === "gemini_decision" && field.name === "questions" ? (
              <StructuredOrRaw
                key={`${node.id}:questions`}
                field={field}
                value={node.data.input.questions}
                onChange={(v) => setInput("questions", v)}
                scope={scope}
                hint="answered in one pass"
              >
                <DecisionQuestionsEditor
                  workflowId={workflowId}
                  value={node.data.input.questions}
                  onChange={(v) => setInput("questions", v)}
                  scope={scope}
                />
              </StructuredOrRaw>
            ) : entry.key === "await_input" && field.name === "fields" ? (
              <StructuredOrRaw
                key={`${node.id}:fields`}
                field={field}
                value={node.data.input.fields}
                onChange={(v) => setInput("fields", v)}
                scope={scope}
                hint="Form shown in Action Needed"
              >
                <AwaitInputFieldsEditor
                  value={node.data.input.fields}
                  onChange={(v) => setInput("fields", v)}
                  scope={scope}
                  types={types.data ?? []}
                  boundTypeId={node.data.output_type_id}
                  onBindType={(output_type_id, fields) =>
                    onChange(
                      fields
                        ? { output_type_id, input: { ...node.data.input, fields } }
                        : { output_type_id },
                    )
                  }
                />
              </StructuredOrRaw>
            ) : (
              <FieldEditor
                key={`${node.id}:${field.name}`}
                field={field}
                value={node.data.input[field.name]}
                onChange={(v) => setInput(field.name, v)}
                scope={scope}
              />
            ),
          )}
        </section>
      )}

      {entry && (
        <RetrySection
          key={node.id}
          defaults={entry.default_retry_policy}
          value={node.data.retry_override ?? null}
          onChange={(retry_override) => onChange({ retry_override })}
        />
      )}

      <Button variant="ghost" icon={Trash2} onClick={onDelete} className="self-start text-accent-red">
        Delete node
      </Button>
    </div>
  );
}

/** Whether an input is set: not missing, null or blank (like the server's check). */
const isConfigured = (value: unknown) =>
  typeof value === "string" ? value.trim() !== "" : value !== undefined && value !== null;

/** A value passed through whole: `transform.base` or `merge.value`. Usually a reference. */
function PassThroughField({
  field,
  value,
  onChange,
  scope,
  placeholder,
  evalExpressions,
}: {
  field: NodeField;
  value: unknown;
  onChange: (v: unknown) => void;
  scope: PickerScope;
  placeholder: string;
  /** Text without `{{ }}` is a bare expression. */
  evalExpressions: boolean;
}) {
  const text = typeof value === "string" ? value : value === undefined || value === null ? "" : JSON.stringify(value);
  return (
    <StructuredOrRaw
      field={field}
      value={value}
      onChange={onChange}
      scope={scope}
      hint="passed through"
      startRaw={isConfigured(value) && typeof value !== "string"}
    >
      <ExpressionInput
        value={text}
        onChange={(v) => onChange(v || undefined)}
        scope={scope}
        placeholder={placeholder}
        ariaLabel={field.name}
        mode={evalExpressions && !text.includes("{{") ? "expression" : "template"}
      />
      <p className="text-[11px] leading-snug text-muted">{field.description}</p>
    </StructuredOrRaw>
  );
}

/** A standard mailbox folder, or any other one (or a template) as text. */
function ProtonFolderPicker({
  value,
  onChange,
  scope,
}: {
  value: unknown;
  onChange: (folder: string | undefined) => void;
  scope: PickerScope;
}) {
  const raw = typeof value === "string" ? value : "";
  // Stays on once chosen, so that typing a standard name does not close the input.
  const [chosen, setChosen] = useState(false);
  const custom = chosen || (raw !== "" && !PROTON_FOLDERS.includes(raw));
  const box = useRef<HTMLDivElement>(null);
  return (
    <div ref={box} className="flex flex-col gap-1.5">
      <select
        className={inputClass}
        value={custom ? "__custom__" : raw || "INBOX"}
        onChange={(e) => {
          const next = e.target.value;
          setChosen(next === "__custom__");
          onChange(next === "__custom__" || next === "INBOX" ? undefined : next);
          if (next === "__custom__") requestAnimationFrame(() => box.current?.querySelector("textarea")?.focus());
        }}
        aria-label="folder"
      >
        {PROTON_FOLDERS.map((f) => (
          <option key={f} value={f}>
            {f === "INBOX" ? "INBOX (default)" : f}
          </option>
        ))}
        <option value="__custom__">Custom folder / label…</option>
      </select>
      {custom && (
        <ExpressionInput
          value={raw}
          onChange={(v) => onChange(v || undefined)}
          scope={scope}
          placeholder="Folders/Work, Labels/Receipts or {{reader.folder}}"
          ariaLabel="Custom folder"
        />
      )}
    </div>
  );
}

/** Picks the sub-workflow of a `for_each` or `invoke_workflow` (never the workflow being edited). */
function SubWorkflowPicker({
  value,
  currentId,
  typeNames,
  onChange,
}: {
  value: string;
  currentId: string;
  typeNames: TypesById;
  onChange: (id: string) => void;
}) {
  const workflows = useWorkflows();
  const foldersById = useTypeFoldersById();
  // Another workflow's local type is not in `typeNames`, but the summary names it.
  const typeLabel = (w: WorkflowSummary | undefined) => {
    const t = w?.input_type_id ? typeNames.get(w.input_type_id) : undefined;
    return t ? typeQualifiedName(t, foldersById) : w?.input_type_name;
  };
  const choices = (workflows.data ?? []).filter((w) => w.id !== currentId);
  const templated = value.includes("{{");
  const chosen = choices.find((w) => w.id === value);
  const missing = !!value && !templated && workflows.isSuccess && !chosen;
  const expected = typeLabel(chosen);
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-2">
        <select
          className={inputClass}
          value={templated ? "" : value}
          onChange={(e) => onChange(e.target.value)}
          aria-label="Sub-workflow"
        >
          <option value="">{templated ? `Template: ${value}` : "— choose a workflow —"}</option>
          {missing && <option value={value}>{value === currentId ? "This workflow (not allowed)" : "Deleted workflow"}</option>}
          {choices.map((w) => {
            const typeName = typeLabel(w);
            return (
              <option key={w.id} value={w.id}>
                {w.name}
                {typeName ? ` (${typeName})` : ""}
                {w.status === "invalid" ? " — invalid" : ""}
              </option>
            );
          })}
        </select>
        {workflows.isSuccess && value && !templated && !missing && (
          <Link
            to={`/workflows/${value}`}
            className="shrink-0 text-[11px] whitespace-nowrap text-accent-blue hover:underline"
          >
            Open sub-workflow
          </Link>
        )}
      </div>
      {expected && (
        <span className="text-[11px] text-muted">
          Expects input type: <span className="text-primary">{expected}</span>
        </span>
      )}
      {missing && (
        <span className="text-[11px] text-accent-red">
          {value === currentId
            ? "A workflow cannot run itself as a sub-workflow."
            : "This workflow no longer exists: choose another."}
        </span>
      )}
    </div>
  );
}

/** The node's optional Complex Type output, for downstream variable hints. */
function OutputTypeField({
  workflowId,
  value,
  typesById,
  llm,
  hideLabel = false,
  onChange,
}: {
  workflowId: string;
  value: string | null;
  typesById: TypesById;
  llm: boolean;
  hideLabel?: boolean;
  onChange: (id: string | null) => void;
}) {
  const { onOpenTypeEditor } = useStudio();
  const templated = !!value && value.includes("{{");
  const selectedType = value && !templated ? typesById.get(value) : undefined;
  const missing = !!value && !templated && typesById.size > 0 && !selectedType;
  return (
    <div className="flex flex-col gap-1 text-[12px]">
      {!hideLabel && <span className="text-muted">Output type</span>}
      <TypePicker
        workflowId={workflowId}
        value={templated ? null : value}
        onChange={onChange}
        emptyLabel={templated ? `Template: ${value}` : "None"}
        ariaLabel="Output type"
      />
      {selectedType && (
        <InlineTypeFieldsEditor
          key={selectedType.id}
          type={selectedType}
          typesById={typesById}
          defaultOpen={llm && isShortType(selectedType)}
          onOpenFullEditor={onOpenTypeEditor && (() => onOpenTypeEditor({ mode: "edit", typeId: selectedType.id }))}
          onOpenNestedType={onOpenTypeEditor && ((typeId) => onOpenTypeEditor({ mode: "edit", typeId }))}
        />
      )}
      <span className="text-[11px] leading-snug text-muted">
        {missing
          ? "This type was deleted: choose another or None."
          : llm
            ? "Describes the parsed reply: downstream nodes get parsed.… hints."
            : "Describes the output: downstream nodes get its fields as variable hints."}
      </span>
    </div>
  );
}

/** A structured editor with a switch to the plain JSON editor. */
function StructuredOrRaw({
  field,
  value,
  onChange,
  scope,
  hint,
  rawLabel = "raw JSON",
  startRaw = false,
  children,
}: {
  field: NodeField;
  value: unknown;
  onChange: (v: unknown) => void;
  scope: PickerScope;
  hint: string;
  /** Text of the button that switches to the plain editor. */
  rawLabel?: string;
  /** Open in the plain editor, for a value the structured one cannot show. */
  startRaw?: boolean;
  children: React.ReactNode;
}) {
  const [raw, setRaw] = useState(startRaw);
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate text-[12px] text-bright" title={field.description}>
          {field.name}
          {field.required && <span className="text-accent-red"> *</span>}
          <span className="ml-1.5 text-[10px] text-muted">{hint}</span>
        </span>
        <button
          type="button"
          onClick={() => setRaw((r) => !r)}
          className="rounded px-1 font-mono text-[10px] text-muted hover:bg-hover hover:text-bright"
        >
          {raw ? "fields" : rawLabel}
        </button>
      </div>
      {raw ? (
        <FieldEditor field={{ ...field, description: "" }} value={value} onChange={onChange} scope={scope} />
      ) : (
        children
      )}
    </div>
  );
}

function NodeIdField({ id, taken, onRename }: { id: string; taken: Set<string>; onRename: (id: string) => void }) {
  const [draft, setDraft] = useState(id);
  const error =
    draft === id
      ? null
      : !isValidNodeId(draft)
        ? "Letters, digits, _ or -; must not start with a digit."
        : taken.has(draft)
          ? "Another node already has this id."
          : null;
  const commit = () => {
    if (draft !== id && !error) onRename(draft);
    else if (error) setDraft(id);
  };
  return (
    <label className="flex flex-col gap-1 text-[12px]">
      <span className="text-muted">Node id</span>
      <input
        className={`${inputClass} font-mono ${error ? "border-accent-red" : ""}`}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
          if (e.key === "Escape") setDraft(id);
        }}
        aria-invalid={!!error}
        title="Referenced by templates as {{node_id.field}}: renaming does not update them."
      />
      {error && <span className="text-[11px] text-accent-red">{error}</span>}
    </label>
  );
}

const RETRY_FIELDS: { key: keyof RetryPolicy; label: string; step: number; isDuration?: boolean }[] = [
  { key: "max_attempts", label: "Retries", step: 1 },
  { key: "base_delay_secs", label: "Base delay", step: 1, isDuration: true },
  { key: "backoff_multiplier", label: "Backoff ×", step: 0.1 },
  { key: "max_delay_secs", label: "Max delay", step: 1, isDuration: true },
];

/** `max_attempts` counts retries after the first attempt. */
function retries(n: number): string {
  return n === 0 ? "no retries" : `${n} ${n === 1 ? "retry" : "retries"}`;
}

function RetrySection({
  defaults,
  value,
  onChange,
}: {
  defaults: RetryPolicy;
  value: RetryPolicy | null;
  onChange: (value: RetryPolicy | null) => void;
}) {
  const [open, setOpen] = useState(value !== null);
  const policy = value ?? defaults;
  return (
    <section className="rounded border border-subtle">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="flex h-8 w-full items-center gap-1.5 px-2 text-[11px] font-semibold tracking-wide text-muted uppercase hover:text-bright"
        aria-expanded={open}
      >
        {open ? <ChevronDown className="size-3" /> : <ChevronRight className="size-3" />}
        Retry policy
        <span className="ml-auto font-mono font-normal normal-case">
          {value ? "override" : `default · ${retries(defaults.max_attempts)}`}
        </span>
      </button>
      {open && (
        <div className="flex flex-col gap-2 border-t border-subtle p-2">
          <label className="flex items-center gap-2 text-[12px]">
            <input
              type="checkbox"
              checked={value !== null}
              onChange={(e) => onChange(e.target.checked ? { ...defaults } : null)}
              className="accent-[var(--accent-blue)]"
            />
            Override the node's default
          </label>
          <div className="grid grid-cols-2 gap-2">
            {RETRY_FIELDS.map(({ key, label, step, isDuration }) => (
              <label key={key} className="flex flex-col gap-1 text-[11px] text-muted">
                {label}
                {isDuration ? (
                  <DurationInput
                    // Remounted by the checkbox, so an invalid draft does not outlive the override.
                    key={value === null ? "default" : "override"}
                    value={policy[key]}
                    allowEmpty={false}
                    disabled={value === null}
                    inputClassName="h-7"
                    ariaLabel={label}
                    onChange={(secs) => {
                      if (value && secs !== undefined) onChange({ ...value, [key]: secs });
                    }}
                  />
                ) : (
                  <input
                    type="number"
                    min={0}
                    step={step}
                    disabled={value === null}
                    className={inputCls("h-7 font-mono")}
                    value={policy[key]}
                    onChange={(e) => {
                      const n = Number(e.target.value);
                      if (value && !Number.isNaN(n)) onChange({ ...value, [key]: n });
                    }}
                  />
                )}
              </label>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}
