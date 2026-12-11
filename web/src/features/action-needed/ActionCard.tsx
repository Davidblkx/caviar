import { useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { useQueryClient } from "@tanstack/react-query";
import { Check, ChevronDown, ChevronRight, ExternalLink, Upload, X } from "lucide-react";
import { ApiError, api, call, filesForm, postForm } from "../../api/client.ts";
import { useJob } from "../../api/queries.ts";
import { asPrompt, type JobSummary, type PromptField, type WaitingPrompt } from "../../api/types.ts";
import { Button, Card, ErrorBanner, Field, JsonView, Spinner, inputClass, textareaClass } from "../../components/ui.tsx";
import FileDropZone from "../../components/FileDropZone.tsx";
import { useToast } from "../../components/Toast.tsx";
import { relativeTime, shortId } from "../../lib/format.ts";

/** One paused job: its prompt and the controls to answer it. */
export default function ActionCard({ job, now }: { job: JobSummary; now: number }) {
  const detail = useJob(job.id);
  const prompt = asPrompt(detail.data?.waiting_prompt);
  const queryClient = useQueryClient();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [answered, setAnswered] = useState(false);

  const resume = async (send: () => Promise<unknown>, done: string) => {
    setBusy(true);
    setError(null);
    try {
      await send();
      setAnswered(true);
      toast({ kind: "success", message: done });
      void queryClient.invalidateQueries({ queryKey: ["jobs"] });
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  };
  const resumeJson = (payload: Record<string, unknown>, done: string) =>
    resume(() => call(api.POST("/api/v1/jobs/{id}/resume", { params: { path: { id: job.id } }, body: payload })), done);
  const cancel = () => resumeJson({ cancelled: true }, "Cancelled");

  // A node re-prompts with `details.error` when the previous answer was invalid.
  const details = prompt?.details;
  const retryError =
    details && typeof details === "object" && "error" in details && typeof details.error === "string"
      ? details.error
      : null;

  // Hide the card once answered, or once the job moved on elsewhere (resolved in
  // another tab, cancelled, archived), without waiting for the list to refetch.
  const gone =
    (detail.error instanceof ApiError && detail.error.status === 404) ||
    (detail.data !== undefined && detail.data.job.status !== "waiting_user");
  if (answered || gone) return null;

  return (
    <Card
      title={
        <span className="flex items-center gap-2">
          <span className="truncate">{prompt?.title ?? job.waiting_title ?? "Waiting for you"}</span>
        </span>
      }
      actions={
        <span className="flex items-center gap-2 text-[11px] text-muted">
          <Link to={`/jobs/${job.id}`} className="font-mono hover:text-accent-blue">
            {shortId(job.id)}
          </Link>
          · waiting {relativeTime(job.updated_at, now).replace(" ago", "")}
        </span>
      }
    >
      <div className="flex min-w-0 flex-col gap-3">
        <p className="text-xs [overflow-wrap:anywhere] text-muted">
          <span className="text-primary">{job.workflow_name}</span> · node{" "}
          <code className="font-mono">{job.current_node_id}</code>
        </p>
        {detail.error ? (
          <ErrorBanner error={detail.error} />
        ) : !prompt ? (
          <Spinner />
        ) : (
          <>
            {prompt.message && <p className="max-h-96 overflow-y-auto text-[13px] whitespace-pre-wrap [overflow-wrap:anywhere] text-bright">{prompt.message}</p>}
            {prompt.links && prompt.links.length > 0 && (
              <div className="flex min-w-0 flex-wrap gap-2">
                {prompt.links.map((l) => (
                  <a
                    key={l.url}
                    href={l.url}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="inline-flex h-8 max-w-full min-w-0 items-center gap-1.5 rounded border border-accent-blue/50 bg-accent-blue/10 px-3 text-[13px] text-accent-blue hover:bg-accent-blue/20"
                  >
                    <ExternalLink className="size-3.5 shrink-0" aria-hidden /> <span className="truncate">{l.label}</span>
                  </a>
                ))}
              </div>
            )}
            {retryError && <ErrorBanner error={new Error(retryError)} />}
            {details !== undefined && details !== null && <DetailsViewer details={details} />}
            {error !== null && <ErrorBanner error={error} />}
            {prompt.kind === "validation" && (
              <ValidationForm busy={busy} onAnswer={(approved, note) => void resumeJson(note ? { approved, note } : { approved }, approved ? "Approved" : "Rejected")} />
            )}
            {prompt.kind === "input" && (
              <InputForm prompt={prompt} busy={busy} onSubmit={(values) => void resumeJson({ values }, "Submitted")} onCancel={() => void cancel()} />
            )}
            {prompt.kind === "file_upload" && (
              <UploadForm
                prompt={prompt}
                busy={busy}
                onUpload={(files) =>
                  void resume(() => postForm(`/api/v1/jobs/${job.id}/resume`, filesForm(files)), `Uploaded ${files.length} file${files.length === 1 ? "" : "s"}`)
                }
                onCancel={() => void cancel()}
              />
            )}
          </>
        )}
      </div>
    </Card>
  );
}

function DetailsViewer({ details }: { details: unknown }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="min-w-0">
      <button type="button" onClick={() => setOpen((o) => !o)} className="flex items-center gap-1 text-xs text-muted hover:text-bright" aria-expanded={open}>
        {open ? <ChevronDown className="size-3" /> : <ChevronRight className="size-3" />} Details
      </button>
      {open && <JsonView value={details} className="mt-1 max-h-64" />}
    </div>
  );
}

function ValidationForm({ busy, onAnswer }: { busy: boolean; onAnswer: (approved: boolean, note: string) => void }) {
  const [note, setNote] = useState("");
  return (
    <div className="flex flex-col gap-2">
      <Field label="Note (optional)">
        <textarea className={`${textareaClass} h-16 font-sans text-[13px]`} value={note} onChange={(e) => setNote(e.target.value)} />
      </Field>
      <div className="flex gap-2">
        <Button variant="success" icon={Check} busy={busy} onClick={() => onAnswer(true, note.trim())}>
          Approve
        </Button>
        <Button variant="danger" icon={X} disabled={busy} onClick={() => onAnswer(false, note.trim())}>
          Reject
        </Button>
      </div>
    </div>
  );
}

function initialValue(f: PromptField): unknown {
  if (f.default !== undefined && f.default !== null) return f.default;
  return f.field_type === "bool" ? false : "";
}

function InputForm({
  prompt,
  busy,
  onSubmit,
  onCancel,
}: {
  prompt: WaitingPrompt;
  busy: boolean;
  onSubmit: (values: Record<string, unknown>) => void;
  onCancel: () => void;
}) {
  const fields = prompt.fields ?? [];
  const [values, setValues] = useState<Record<string, unknown>>(() =>
    Object.fromEntries(fields.map((f) => [f.name, initialValue(f)])),
  );
  const [touched, setTouched] = useState(false);
  const missing = fields.filter((f) => f.required && f.field_type !== "bool" && (values[f.name] === "" || values[f.name] === undefined));

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setTouched(true);
    if (missing.length) return;
    const out: Record<string, unknown> = {};
    for (const f of fields) {
      const v = values[f.name];
      if (v === "" || v === undefined) continue;
      out[f.name] = f.field_type === "number" ? Number(v) : v;
    }
    onSubmit(out);
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-3">
      <div className="grid grid-cols-1 gap-3 min-[1280px]:grid-cols-2">
        {fields.map((f) => {
          const err = touched && missing.includes(f) ? "Required" : undefined;
          const set = (v: unknown) => setValues((all) => ({ ...all, [f.name]: v }));
          if (f.field_type === "bool") {
            return (
              <label key={f.name} className="flex items-center gap-2 text-[13px]">
                <input type="checkbox" checked={values[f.name] === true} onChange={(e) => set(e.target.checked)} className="size-4 accent-[var(--accent-blue)]" />
                {f.label}
              </label>
            );
          }
          return (
            <Field key={f.name} label={f.label} required={f.required} error={err}>
              {f.field_type === "select" ? (
                <select className={inputClass} value={String(values[f.name] ?? "")} onChange={(e) => set(e.target.value)}>
                  <option value="">Choose…</option>
                  {(f.options ?? []).map((o) => (
                    <option key={o} value={o}>
                      {o}
                    </option>
                  ))}
                </select>
              ) : (
                <input
                  className={inputClass}
                  type={f.field_type === "number" ? "number" : "text"}
                  step="any"
                  value={String(values[f.name] ?? "")}
                  onChange={(e) => set(e.target.value)}
                />
              )}
            </Field>
          );
        })}
      </div>
      <div className="flex gap-2">
        <Button type="submit" variant="primary" icon={Check} busy={busy}>
          Submit
        </Button>
        <Button onClick={onCancel} disabled={busy}>
          Cancel
        </Button>
      </div>
    </form>
  );
}

function UploadForm({
  prompt,
  busy,
  onUpload,
  onCancel,
}: {
  prompt: WaitingPrompt;
  busy: boolean;
  onUpload: (files: File[]) => void;
  onCancel: () => void;
}) {
  const [files, setFiles] = useState<File[]>([]);
  return (
    <div className="flex flex-col gap-3">
      <FileDropZone
        files={files}
        onChange={setFiles}
        accept={prompt.accepted_extensions}
        multiple={prompt.allow_multiple_files ?? false}
      />
      <div className="flex gap-2">
        <Button variant="primary" icon={Upload} busy={busy} disabled={files.length === 0} onClick={() => onUpload(files)}>
          Upload &amp; resume
        </Button>
        <Button onClick={onCancel} disabled={busy}>
          Cancel
        </Button>
      </div>
    </div>
  );
}
