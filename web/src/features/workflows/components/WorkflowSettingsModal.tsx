import { useState } from "react";
import { X } from "lucide-react";
import { useWorkflowFolders } from "../../../api/queries.ts";
import type { EventCatalogEntry } from "../../../api/types.ts";
import { Button, Field, Modal, inputClass, inputCls, textareaClass } from "../../../components/ui.tsx";
import TypePicker from "../../types/TypePicker.tsx";
import { useCustomTypes } from "../../types/typesApi.ts";
import { FolderSelect } from "../../../components/FolderModals.tsx";

export interface WorkflowMeta {
  name: string;
  description: string;
  cron: string;
  subscribed_events: string[];
  /** Complex Type of the run input (typed run forms, `$input` variable hints). */
  input_type_id?: string | null;
  /** Folder the workflow is listed in (`null` = root). */
  folder_id?: string | null;
}

/** Name, description, folder, input type and triggers (cron schedule, subscribed events). */
export default function WorkflowSettingsModal({
  workflowId,
  meta,
  events,
  onApply,
  onClose,
}: {
  workflowId: string;
  meta: WorkflowMeta;
  events: EventCatalogEntry[];
  onApply: (meta: WorkflowMeta) => void;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState(meta);
  const [eventText, setEventText] = useState("");
  const types = useCustomTypes(workflowId);
  const folders = useWorkflowFolders();
  const missingType = !!draft.input_type_id && !!types.data && !types.data.some((t) => t.id === draft.input_type_id);
  const missingFolder = !!draft.folder_id && !!folders.data && !folders.data.some((f) => f.id === draft.folder_id);
  const listId = "caviar-event-names";

  const addEvent = (name: string) => {
    const n = name.trim();
    if (!n || draft.subscribed_events.includes(n)) return;
    setDraft({ ...draft, subscribed_events: [...draft.subscribed_events, n] });
    setEventText("");
  };

  return (
    <Modal
      title="Workflow settings"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            variant="primary"
            disabled={!draft.name.trim()}
            onClick={() => {
              onApply({ ...draft, name: draft.name.trim(), cron: draft.cron.trim() });
              onClose();
            }}
          >
            Apply
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label="Name" required>
          <input className={inputClass} value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
        </Field>
        <Field label="Description">
          <textarea
            className={`${textareaClass} h-20 font-sans text-[13px]`}
            value={draft.description}
            onChange={(e) => setDraft({ ...draft, description: e.target.value })}
          />
        </Field>
        <Field
          label="Folder"
          hint={
            missingFolder
              ? "The selected folder was deleted: choose another or Root."
              : "Visual organization only: sub-workflows are linked by id, wherever they are."
          }
        >
          <FolderSelect folders={folders.data ?? []} value={draft.folder_id ?? null} onChange={(folder_id) => setDraft((d) => ({ ...d, folder_id }))} />
        </Field>
        <Field
          label="Input type"
          hint={
            missingType
              ? "The selected type was deleted: choose another or None."
              : "Shapes $input: manual and debug runs get a typed form, and nodes get $input.… variable hints."
          }
        >
          <TypePicker
            workflowId={workflowId}
            value={draft.input_type_id ?? null}
            onChange={(input_type_id) => setDraft((d) => ({ ...d, input_type_id }))}
            emptyLabel="None (free-form JSON)"
            ariaLabel="Input type"
            preferModal
          />
        </Field>
        <Field
          label="Cron schedule"
          hint="5 fields in the configured timezone, e.g. 0 8 * * 1 (Mondays 08:00). Leave empty for none."
        >
          <input
            className={inputCls("font-mono")}
            value={draft.cron}
            placeholder="min hour day month weekday"
            onChange={(e) => setDraft({ ...draft, cron: e.target.value })}
          />
        </Field>
        <div className="flex flex-col gap-1.5 text-[13px]">
          <span className="text-muted">Subscribed events</span>
          {draft.subscribed_events.length > 0 && (
            <div className="flex flex-wrap gap-1.5">
              {draft.subscribed_events.map((name) => (
                <span key={name} className="flex items-center gap-1 rounded-full border border-strong bg-elevated px-2 py-0.5 font-mono text-[11px] text-bright">
                  {name}
                  <button
                    type="button"
                    aria-label={`Remove ${name}`}
                    className="text-muted hover:text-accent-red"
                    onClick={() =>
                      setDraft({ ...draft, subscribed_events: draft.subscribed_events.filter((e) => e !== name) })
                    }
                  >
                    <X className="size-3" />
                  </button>
                </span>
              ))}
            </div>
          )}
          <div className="flex gap-2">
            <input
              className={inputCls("font-mono")}
              list={listId}
              placeholder="finance.invoice.created or custom.*"
              value={eventText}
              onChange={(e) => setEventText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  addEvent(eventText);
                }
              }}
            />
            <Button onClick={() => addEvent(eventText)} disabled={!eventText.trim()}>
              Add
            </Button>
          </div>
          <datalist id={listId}>
            {events.map((e) => (
              <option key={e.name} value={e.name}>
                {e.description}
              </option>
            ))}
          </datalist>
          <span className="text-xs text-muted">The event's data becomes the job's $input.</span>
        </div>
      </div>
    </Modal>
  );
}
