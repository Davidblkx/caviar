import { useEffect, useRef, useState, type ReactNode } from "react";
import { ChevronDown, ChevronRight, SquarePen } from "lucide-react";
import { errorMessage } from "../../api/client.ts";
import type { CustomType, CustomTypeInput } from "../../api/types.ts";
import { useToast } from "../../components/Toast.tsx";
import { inputCls } from "../../components/ui.tsx";
import { typeSize } from "./TypeSummary.tsx";
import { kindLabel, typeRef, typeToInput, type TypesById } from "./typeModel.ts";
import { useTypeFoldersById, useUpdateCustomType } from "./typesApi.ts";

export interface InlineTypeFieldsEditorProps {
  type: CustomType;
  typesById: TypesById;
  /** Whether the list starts expanded (default: up to 8 fields or options). */
  defaultOpen?: boolean;
  /** Opens this type in the full editor. */
  onOpenFullEditor?: () => void;
  /** Opens the struct or enum type a field refers to. */
  onOpenNestedType?: (typeId: string) => void;
}

/** Descriptions by field name or option value. */
type Descriptions = Record<string, string>;

/** Whether a type is short enough to show its contents without being asked. */
export const isShortType = (t: CustomType) => t.fields.length + t.enum_values.length <= 8;

/** `type` with some descriptions replaced and everything else as saved. */
function withDescriptions(type: CustomType, changed: Descriptions): CustomTypeInput {
  const input = typeToInput(type);
  const describe = (name: string, saved?: string) => (Object.hasOwn(changed, name) ? changed[name] : saved);
  return {
    ...input,
    fields: input.fields?.map((f) => ({ ...f, description: describe(f.name, f.description) })),
    enum_values: input.enum_values?.map((o) => ({ ...o, description: describe(o.value, o.description) })),
  };
}

/**
 * The fields of a struct or the options of an enum, with descriptions that are edited in place
 * and saved when their input loses the focus.
 */
export default function InlineTypeFieldsEditor({
  type,
  typesById,
  defaultOpen = isShortType(type),
  onOpenFullEditor,
  onOpenNestedType,
}: InlineTypeFieldsEditorProps) {
  const foldersById = useTypeFoldersById();
  const update = useUpdateCustomType();
  const toast = useToast();
  const [open, setOpen] = useState(defaultOpen);
  const [status, setStatus] = useState<"idle" | "saving" | "saved">("idle");
  const [error, setError] = useState<string | null>(null);

  // Descriptions entered but not saved yet. Also in a ref, with the newest saved version:
  // saving outlives the render that started it.
  const [pending, setPendingState] = useState<Descriptions>({});
  const pendingRef = useRef<Descriptions>({});
  const setPending = (next: Descriptions) => {
    pendingRef.current = next;
    setPendingState(next);
  };
  const saved = useRef(type);
  useEffect(() => {
    if (Date.parse(type.updated_at) >= Date.parse(saved.current.updated_at)) saved.current = type;
  }, [type]);

  useEffect(() => {
    if (status !== "saved") return;
    const t = window.setTimeout(() => setStatus("idle"), 1800);
    return () => window.clearTimeout(t);
  }, [status]);

  const dropPending = (names: string[]) =>
    setPending(Object.fromEntries(Object.entries(pendingRef.current).filter(([name]) => !names.includes(name))));

  /** Saves what is pending, one request at a time so that none undoes another. */
  const busy = useRef(false);
  const flush = async () => {
    if (busy.current) return;
    busy.current = true;
    try {
      while (Object.keys(pendingRef.current).length > 0) {
        const sent = pendingRef.current;
        const body = withDescriptions(saved.current, sent);
        if (JSON.stringify(body) !== JSON.stringify(typeToInput(saved.current))) {
          setError(null);
          setStatus("saving");
          saved.current = await update.mutateAsync({ id: type.id, body });
          setStatus("saved");
        }
        // Keep what was entered meanwhile for another round.
        dropPending(Object.keys(sent).filter((name) => pendingRef.current[name] === sent[name]));
      }
    } catch (e) {
      setStatus("idle");
      setError(errorMessage(e));
      toast({ kind: "error", message: `${type.name}: ${errorMessage(e)}` });
    } finally {
      busy.current = false;
    }
  };
  const commit = (name: string, text: string) => {
    setPending({ ...pendingRef.current, [name]: text.trim() });
    void flush();
  };
  const revert = (name: string) => {
    dropPending([name]);
    if (Object.keys(pendingRef.current).length === 0) setError(null);
  };

  const row = (name: string, description: string | undefined, placeholder: string, label: ReactNode) => (
    <DescriptionRow
      key={name}
      name={name}
      label={label}
      value={pending[name] ?? description ?? ""}
      placeholder={placeholder}
      onCommit={(text) => commit(name, text)}
      onRevert={() => revert(name)}
    />
  );

  return (
    <div className="rounded border border-subtle bg-canvas/50">
      <div className="flex h-7 items-center gap-1.5 pr-1 text-[11px]">
        <button
          type="button"
          onClick={() => setOpen((o) => !o)}
          aria-expanded={open}
          className="flex h-full min-w-0 items-center gap-1 pl-2 text-muted hover:text-bright"
        >
          {open ? <ChevronDown className="size-3" aria-hidden /> : <ChevronRight className="size-3" aria-hidden />}
          <span className="whitespace-nowrap">{typeSize(type)}</span>
        </button>
        {!type.workflow_id && (
          <span
            className="rounded border border-accent-amber/40 bg-accent-amber/10 px-1.5 text-[10px] font-medium whitespace-nowrap text-accent-amber"
            title="Global type: edits here affect every workflow using it"
          >
            Global · shared
          </span>
        )}
        <span className="ml-auto text-muted" role="status">
          {status === "saving" ? "Saving…" : status === "saved" ? <span className="text-accent-green">Saved</span> : ""}
        </span>
        {onOpenFullEditor && (
          <button
            type="button"
            onClick={onOpenFullEditor}
            title="Open in the type editor (Alt+T)"
            className="flex h-5 items-center gap-1 rounded px-1.5 whitespace-nowrap text-accent-blue hover:bg-hover"
          >
            <SquarePen className="size-3" aria-hidden /> Full edit
          </button>
        )}
      </div>
      {error && (
        <p role="alert" className="border-t border-subtle px-2 py-1 text-[11px] text-accent-red">
          Not saved: {error}{" "}
          <button type="button" onClick={() => void flush()} className="underline hover:no-underline">
            Retry
          </button>
        </p>
      )}
      {open && (
        <ul className="flex flex-col gap-2 border-t border-subtle p-2">
          {type.fields.map((f) => {
            const ref = typeRef(f.field_type);
            const kind = kindLabel(f.field_type, typesById, foldersById);
            return row(
              f.name,
              f.description,
              "Add description for LLM…",
              <>
                <span className="truncate text-bright">
                  {f.name}
                  {f.required && <span className="text-accent-red">*</span>}
                </span>
                {onOpenNestedType && ref && typesById.has(ref) ? (
                  <button type="button" onClick={() => onOpenNestedType(ref)} title={`Edit ${kind}`} className="truncate text-accent-blue hover:underline">
                    {kind}
                  </button>
                ) : (
                  <span className="truncate text-muted">{kind}</span>
                )}
              </>,
            );
          })}
          {type.enum_values.map((o) =>
            row(o.value, o.description, "Guidance for AI classification…", <span className="truncate text-bright">{o.value}</span>),
          )}
        </ul>
      )}
    </div>
  );
}

function DescriptionRow({
  name,
  label,
  value,
  placeholder,
  onCommit,
  onRevert,
}: {
  name: string;
  label: ReactNode;
  value: string;
  placeholder: string;
  onCommit: (text: string) => void;
  onRevert: () => void;
}) {
  /** The text being typed, or null when there is nothing to commit. */
  const [draft, setDraftState] = useState<string | null>(null);
  const draftRef = useRef<string | null>(null);
  const setDraft = (text: string | null) => {
    draftRef.current = text;
    setDraftState(text);
  };
  const commit = () => {
    const text = draftRef.current;
    setDraft(null);
    if (text !== null && text.trim() !== value) onCommit(text);
  };
  // An input that is removed while focused (another node was selected) gets no blur event.
  const latestCommit = useRef(commit);
  useEffect(() => {
    latestCommit.current = commit;
  });
  useEffect(() => () => latestCommit.current(), []);

  return (
    <li className="flex flex-col gap-1">
      <div className="flex min-w-0 items-baseline gap-2 font-mono text-[11px]">{label}</div>
      <input
        className={inputCls("h-7 text-[11px]")}
        value={draft ?? value}
        placeholder={placeholder}
        aria-label={`${name} description`}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            e.currentTarget.blur();
          } else if (e.key === "Escape") {
            setDraft(null);
            onRevert();
            e.currentTarget.blur();
          }
        }}
      />
    </li>
  );
}
