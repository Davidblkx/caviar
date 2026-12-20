// "Report" in the sidebar: files a GitHub issue with the current screen, files,
// screenshots and, on a job page, the run itself.

import { useEffect, useRef, useState, type ClipboardEvent } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { Camera, CheckCircle2, ExternalLink, FileText, Send, Settings, X } from "lucide-react";
import { api, call, errorMessage } from "../../api/client.ts";
import type { CreateGitHubIssueResponse, GitHubIssueKind } from "../../api/types.ts";
import FileDropZone from "../../components/FileDropZone.tsx";
import { useToast } from "../../components/Toast.tsx";
import { Button, ErrorBanner, Field, inputClass, Modal, Spinner, textareaClass } from "../../components/ui.tsx";
import { formatBytes } from "../../lib/format.ts";
import { canLeave } from "../../lib/navigationGuard.ts";
import { ACCEPTED_EXTENSIONS, canCaptureScreen, captureScreen, fileStamp, readAttachments, type Attachment } from "./reportFiles.ts";

const KINDS: { value: GitHubIssueKind; label: string }[] = [
  { value: "none", label: "None" },
  { value: "bug", label: "Bug" },
  { value: "enhancement", label: "Feature request" },
];

interface Draft {
  title: string;
  kind: GitHubIssueKind;
  description: string;
  attachRun: boolean;
  attachments: (Attachment & { id: number })[];
}

const EMPTY: Draft = { title: "", kind: "none", description: "", attachRun: false, attachments: [] };

const JOB_PATH = /^\/(?:jobs|history)\/([0-9a-f-]{36})\/?$/i;

export default function ReportIssueModal({ onClose }: { onClose: () => void }) {
  const navigate = useNavigate();
  const status = useQuery({
    queryKey: ["integrations", "github", "status"],
    queryFn: () => call(api.GET("/api/v1/integrations/github/status")),
  });
  const [draft, setDraft] = useState<Draft>(EMPTY);
  const [created, setCreated] = useState<CreateGitHubIssueResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const [hidden, setHidden] = useState(false);

  const dirty = !created && (draft.title.trim() !== "" || draft.description.trim() !== "" || draft.attachments.length > 0);
  // Escape and a click outside also end up here: do not lose a written report to them.
  const close = () => {
    if (busy || hidden) return;
    if (!dirty || window.confirm("Discard this report?")) onClose();
  };

  return (
    // `nokey` keeps the Studio canvas from reacting to Delete/Backspace typed in here.
    <div className={`nokey ${hidden ? "invisible" : ""}`}>
      <Modal
        title={
          <span className="flex items-center gap-2">
            Report an issue
            {status.data?.configured && (
              <span className="rounded bg-elevated px-1.5 py-0.5 font-mono text-[11px] font-normal text-muted">{status.data.repo}</span>
            )}
          </span>
        }
        onClose={close}
        width="max-w-2xl"
      >
        {!status.data ? (
          // Only without data: a failed refresh must not take the form away.
          status.error ? <ErrorBanner error={status.error} onRetry={() => void status.refetch()} /> : <Spinner />
        ) : !status.data.configured ? (
          <div className="flex flex-col gap-3 text-[13px]">
            <p>Reports are created as GitHub issues. To turn them on, add a personal access token in the settings:</p>
            <ul className="list-disc pl-5 text-muted">
              <li>
                a fine-grained token with <strong className="text-primary">Issues: Read and write</strong> on the repository;
              </li>
              <li>
                also <strong className="text-primary">Contents: Read and write</strong> if you want to attach screenshots.
              </li>
            </ul>
            <p className="text-muted">
              Reports go to <code className="font-mono text-bright">{status.data.repo || "no repository"}</code>, which you can change there too.
            </p>
            <Button
              variant="primary"
              icon={Settings}
              className="self-start"
              onClick={() => {
                if (!canLeave("/settings")) return;
                onClose();
                navigate("/settings?tab=github");
              }}
            >
              Open GitHub settings
            </Button>
          </div>
        ) : created ? (
          <Created
            issue={created}
            onClose={onClose}
            onAnother={() => {
              setDraft(EMPTY);
              setCreated(null);
            }}
          />
        ) : (
          <ReportForm
            repo={status.data.repo}
            draft={draft}
            setDraft={setDraft}
            busy={busy}
            setBusy={setBusy}
            setHidden={setHidden}
            onCancel={close}
            onCreated={setCreated}
          />
        )}
      </Modal>
    </div>
  );
}

function ReportForm({
  repo,
  draft,
  setDraft,
  busy,
  setBusy,
  setHidden,
  onCancel,
  onCreated,
}: {
  repo: string;
  draft: Draft;
  setDraft: (update: (draft: Draft) => Draft) => void;
  busy: boolean;
  setBusy: (busy: boolean) => void;
  /** Hides the dialog while the screen is captured. */
  setHidden: (hidden: boolean) => void;
  onCancel: () => void;
  onCreated: (issue: CreateGitHubIssueResponse) => void;
}) {
  const toast = useToast();
  const location = useLocation();
  const [error, setError] = useState<unknown>(null);
  const [fileErrors, setFileErrors] = useState<string[]>([]);
  const nextId = useRef(0);
  const title = useRef<HTMLInputElement>(null);
  useEffect(() => {
    // After the modal has focused its own panel.
    const frame = requestAnimationFrame(() => title.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, []);

  const screen = `${location.pathname}${location.search}`;
  const jobId = JOB_PATH.exec(location.pathname)?.[1] ?? null;
  const patch = (p: Partial<Draft>) => setDraft((d) => ({ ...d, ...p }));

  const addFiles = async (files: File[]) => {
    const { added, errors } = await readAttachments(files, draft.attachments);
    const items = added.map((a) => ({ ...a, id: nextId.current++ }));
    setFileErrors(errors);
    setDraft((d) => ({ ...d, attachments: [...d.attachments, ...items] }));
  };
  const onPaste = (e: ClipboardEvent) => {
    const images = [...e.clipboardData.items]
      .filter((item) => item.kind === "file" && item.type.startsWith("image/"))
      .map((item) => item.getAsFile())
      .filter((file): file is File => file !== null);
    // Text keeps pasting normally, also when an app offers it along with a picture of it.
    if (images.length === 0 || e.clipboardData.types.includes("text/plain")) return;
    e.preventDefault();
    const name = `pasted-screenshot-${fileStamp()}`;
    void addFiles(
      images.map((file, i) => {
        const extension = file.type.split("/")[1] === "jpeg" ? "jpg" : (file.type.split("/")[1] ?? "png");
        return new File([file], `${name}${i ? `-${i + 1}` : ""}.${extension}`, { type: file.type });
      }),
    );
  };
  const capture = async () => {
    setHidden(true);
    try {
      const file = await captureScreen();
      if (file) await addFiles([file]);
    } catch (e) {
      setFileErrors([`Screen capture failed: ${errorMessage(e)}`]);
    } finally {
      setHidden(false);
    }
  };

  const submit = async () => {
    if (busy || !draft.title.trim()) return;
    setBusy(true);
    setError(null);
    try {
      const issue = await call(
        api.POST("/api/v1/integrations/github/issues", {
          body: {
            title: draft.title.trim(),
            description: draft.description,
            kind: draft.kind,
            context: {
              screen,
              viewport: `${window.innerWidth}x${window.innerHeight}`,
              user_agent: navigator.userAgent,
            },
            text_attachments: draft.attachments.flatMap((a) =>
              a.kind === "text" ? [{ filename: a.filename, content: a.content }] : [],
            ),
            image_attachments: draft.attachments.flatMap((a) =>
              a.kind === "image"
                ? [{ filename: a.filename, content_type: a.contentType, data_base64: a.dataUrl.slice(a.dataUrl.indexOf(",") + 1) }]
                : [],
            ),
            attach_job_id: jobId && draft.attachRun ? jobId : null,
          },
        }),
      );
      toast({ kind: "success", message: `GitHub issue #${issue.number} created` });
      onCreated(issue);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  };

  const images = draft.attachments.filter((a) => a.kind === "image");
  const texts = draft.attachments.filter((a) => a.kind === "text");
  const remove = (id: number) => setDraft((d) => ({ ...d, attachments: d.attachments.filter((a) => a.id !== id) }));

  return (
    <form
      className="flex flex-col gap-4"
      onPaste={onPaste}
      // A file dropped next to the drop zone would make the browser leave the page.
      onDragOver={(e) => e.dataTransfer.types.includes("Files") && e.preventDefault()}
      onDrop={(e) => e.dataTransfer.types.includes("Files") && e.preventDefault()}
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <Field label="Title" required>
        <input
          ref={title}
          className={inputClass}
          value={draft.title}
          maxLength={256}
          placeholder="Short summary of the bug or feature request"
          onChange={(e) => patch({ title: e.target.value })}
        />
      </Field>

      <div className="flex flex-col gap-1 text-[13px]">
        <span className="text-muted" id="report-kind">Kind</span>
        <div role="radiogroup" aria-labelledby="report-kind" className="flex self-start overflow-hidden rounded border border-strong">
          {KINDS.map((k) => (
            <button
              key={k.value}
              type="button"
              role="radio"
              aria-checked={draft.kind === k.value}
              onClick={() => patch({ kind: k.value })}
              className={`h-8 border-r border-strong px-3 last:border-r-0 ${
                draft.kind === k.value ? "bg-accent-blue/15 text-bright" : "text-muted hover:bg-hover hover:text-bright"
              }`}
            >
              {k.label}
            </button>
          ))}
        </div>
      </div>

      <Field label="Description">
        <textarea
          rows={6}
          className={`${textareaClass} resize-y`}
          value={draft.description}
          maxLength={50_000}
          placeholder="Steps to reproduce, expected behavior, or idea details... (Markdown works)"
          onChange={(e) => patch({ description: e.target.value })}
        />
      </Field>

      <div className="flex flex-col gap-2 text-[13px]">
        <div className="flex items-center justify-between">
          <span className="text-muted">Attachments</span>
          {canCaptureScreen && (
            <Button size="sm" icon={Camera} onClick={() => void capture()} disabled={busy}>
              Capture screen
            </Button>
          )}
        </div>
        <FileDropZone files={[]} accept={ACCEPTED_EXTENSIONS} onChange={(files) => void addFiles(files)} />
        <p className="text-[12px] text-muted">You can also paste an image with Ctrl+V.</p>
        {fileErrors.length > 0 && (
          <ul className="text-[12px] text-accent-red" role="alert">
            {fileErrors.map((e) => (
              <li key={e}>{e}</li>
            ))}
          </ul>
        )}
        {images.length > 0 && (
          <ul className="grid grid-cols-3 gap-2">
            {images.map((a) => (
              <li key={a.id} className="relative overflow-hidden rounded border border-subtle bg-canvas">
                <img src={a.dataUrl} alt={a.filename} className="h-24 w-full object-contain" />
                <div className="flex items-center gap-1 border-t border-subtle px-2 py-1 text-[11px]">
                  <span className="min-w-0 flex-1 truncate text-bright" title={a.filename}>{a.filename}</span>
                  <span className="shrink-0 font-mono text-muted">{formatBytes(a.size)}</span>
                  <RemoveButton name={a.filename} onClick={() => remove(a.id)} />
                </div>
              </li>
            ))}
          </ul>
        )}
        {texts.length > 0 && (
          <ul className="flex flex-wrap gap-2">
            {texts.map((a) => (
              <li key={a.id} className="flex max-w-full items-center gap-1.5 rounded border border-subtle bg-canvas px-2 py-1 text-[12px]">
                <FileText className="size-3.5 shrink-0 text-muted" aria-hidden />
                <span className="min-w-0 truncate text-bright" title={a.filename}>{a.filename}</span>
                <span className="shrink-0 font-mono text-[11px] text-muted">{formatBytes(a.size)}</span>
                <RemoveButton name={a.filename} onClick={() => remove(a.id)} />
              </li>
            ))}
          </ul>
        )}
        {jobId && (
          <label className="flex items-start gap-2 rounded border border-subtle p-2.5">
            <input
              type="checkbox"
              checked={draft.attachRun}
              onChange={(e) => patch({ attachRun: e.target.checked })}
              className="mt-0.5 accent-[var(--accent-blue)]"
            />
            <span>
              Attach the JSON of this workflow run
              <span className="block text-[12px] text-muted">
                Fields named like passwords, tokens or keys are redacted. Everything else in the run is included as it is.
              </span>
            </span>
          </label>
        )}
      </div>

      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 rounded border border-subtle bg-canvas p-2.5 text-[12px]">
        <dt className="text-muted">Repository</dt>
        <dd className="truncate font-mono">{repo}</dd>
        <dt className="text-muted">Screen</dt>
        <dd className="truncate font-mono" title={screen}>{screen}</dd>
        <dd className="col-span-2 mt-1 text-muted">
          The Caviar version, window size and browser are included too. If the repository is public, so is this report.
        </dd>
      </dl>

      {error !== null && <ErrorBanner error={error} />}
      <div className="flex justify-end gap-2">
        <Button onClick={onCancel} disabled={busy}>Cancel</Button>
        <Button type="submit" variant="primary" icon={Send} busy={busy} disabled={!draft.title.trim()}>
          Create issue
        </Button>
      </div>
    </form>
  );
}

function RemoveButton({ name, onClick }: { name: string; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} aria-label={`Remove ${name}`} className="shrink-0 text-muted hover:text-accent-red">
      <X className="size-3.5" />
    </button>
  );
}

function Created({ issue, onClose, onAnother }: { issue: CreateGitHubIssueResponse; onClose: () => void; onAnother: () => void }) {
  const extras = [
    issue.uploaded_images > 0 && `${issue.uploaded_images} screenshot${issue.uploaded_images === 1 ? "" : "s"} uploaded`,
    issue.overflow_comments > 0 &&
      `large attachments added in ${issue.overflow_comments} comment${issue.overflow_comments === 1 ? "" : "s"}`,
  ].filter(Boolean);
  return (
    <div className="flex flex-col items-center gap-3 py-6 text-center">
      <CheckCircle2 className="size-10 text-accent-green" aria-hidden />
      <p className="text-bright">Issue #{issue.number} was created.</p>
      <a
        href={issue.html_url}
        target="_blank"
        rel="noopener noreferrer"
        className="inline-flex items-center gap-1.5 text-accent-blue hover:underline"
      >
        Open issue #{issue.number} on GitHub <ExternalLink className="size-3.5" aria-hidden />
      </a>
      {extras.length > 0 && <p className="text-[12px] text-muted">{extras.join(", ")}</p>}
      {issue.warning && <p className="text-[12px] text-accent-amber" role="alert">{issue.warning}</p>}
      <div className="mt-2 flex gap-2">
        <Button onClick={onAnother}>Report another</Button>
        <Button variant="primary" onClick={onClose}>Close</Button>
      </div>
    </div>
  );
}
