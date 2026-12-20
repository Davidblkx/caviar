// Editor for `gemini_decision.questions`: a map of question id to a typed question
// (yes/no, pick from a list, or a rating), in the shapes the node accepts.

import { useState } from "react";
import { ArrowDown, ArrowUp, Plus, Trash2 } from "lucide-react";
import { inputClass, inputCls } from "../../../components/ui.tsx";
import InlineTypeFieldsEditor from "../../types/InlineTypeFieldsEditor.tsx";
import TypePicker from "../../types/TypePicker.tsx";
import { useTypesById } from "../../types/typesApi.ts";
import { isObject } from "../graphUtils.ts";
import { useStudio } from "../studioContext.ts";
import { ExpressionInput } from "./FieldEditors.tsx";
import { IconButton } from "./SwitchCaseEditor.tsx";
import type { PickerScope } from "./VariablePickerPopover.tsx";

type Spec = Record<string, unknown>;
type QuestionType = "noul" | "choice" | "score";
type ChoiceSource = "static" | "enum" | "expression";

interface Row {
  key: number;
  id: string;
  spec: Spec;
}

const QUESTION_TYPES: { type: QuestionType; label: string; add: string }[] = [
  { type: "noul", label: "Yes / No (noul)", add: "Yes / No" },
  { type: "choice", label: "Pick from list (choice)", add: "Pick from list" },
  { type: "score", label: "Rubric score (score)", add: "Rubric score" },
];

const SOURCES: { source: ChoiceSource; label: string }[] = [
  { source: "static", label: "Static options" },
  { source: "enum", label: "Enum type" },
  { source: "expression", label: "Expression / list" },
];

/** Question ids as the API checks them. */
const ID_RE = /^[A-Za-z0-9_-]{1,64}$/;

const ADD_BUTTON =
  "flex h-7 items-center justify-center gap-1 rounded border border-dashed border-strong px-2 text-[12px] text-muted hover:border-accent-blue hover:text-bright";

const text = (v: unknown) => (typeof v === "string" ? v : "");

/** A question of `type`, keeping the instructions of the one it replaces. */
function blankQuestion(type: QuestionType, instructions: unknown = ""): Spec {
  const spec: Spec = { type, instructions: text(instructions) };
  if (type === "choice") spec.criteria = {};
  if (type === "score") spec.criteria = [];
  return spec;
}

/** Which field holds the options tells where they come from. */
function sourceOf(spec: Spec): ChoiceSource {
  if (typeof spec.enum_type_id === "string") return "enum";
  return typeof spec.criteria === "string" ? "expression" : "static";
}

export default function DecisionQuestionsEditor({
  workflowId,
  value,
  onChange,
  scope,
}: {
  workflowId: string;
  value: unknown;
  onChange: (value: Record<string, Spec> | undefined) => void;
  scope: PickerScope;
}) {
  // Local rows keep their order, and questions whose id is not usable yet.
  const [rows, setRows] = useState<Row[]>(() =>
    Object.entries(isObject(value) ? value : {}).map(([id, spec], key) => ({ key, id, spec: isObject(spec) ? spec : {} })),
  );
  const [nextKey, setNextKey] = useState(rows.length);

  if (typeof value === "string" && value.trim() !== "") {
    return <p className="text-[11px] text-muted">The questions come from a template. Switch to raw JSON to edit it.</p>;
  }

  const commit = (next: Row[]) => {
    setRows(next);
    const out: Record<string, Spec> = {};
    for (const r of next) if (r.id && !Object.hasOwn(out, r.id)) out[r.id] = r.spec;
    onChange(Object.keys(out).length > 0 ? out : undefined);
  };
  const patch = (key: number, p: Partial<Row>) => commit(rows.map((r) => (r.key === key ? { ...r, ...p } : r)));
  const ids = rows.map((r) => r.id);
  const add = (type: QuestionType) => {
    let n = rows.length + 1;
    while (ids.includes(`q${n}`)) n += 1;
    setNextKey((k) => k + 1);
    commit([...rows, { key: nextKey, id: `q${n}`, spec: blankQuestion(type) }]);
  };

  if (rows.length === 0) {
    return (
      <div className="flex flex-col gap-2 rounded border border-subtle bg-canvas p-2.5">
        <p className="text-[12px] text-muted">What should be decided about the input?</p>
        <div className="flex flex-wrap gap-1.5">
          {QUESTION_TYPES.map((t) => (
            <button key={t.type} type="button" onClick={() => add(t.type)} className={ADD_BUTTON}>
              <Plus className="size-3.5" /> {t.add}
            </button>
          ))}
        </div>
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-2">
      {rows.map((r, i) => (
        <QuestionCard
          key={r.key}
          workflowId={workflowId}
          index={i}
          id={r.id}
          spec={r.spec}
          error={!ID_RE.test(r.id) ? "Use 1–64 letters, digits, _ or -." : ids.indexOf(r.id) !== i ? "Ids must be unique." : null}
          scope={scope}
          onId={(id) => patch(r.key, { id })}
          onSpec={(spec) => patch(r.key, { spec })}
          onDelete={() => commit(rows.filter((x) => x.key !== r.key))}
        />
      ))}
      <button type="button" onClick={() => add("noul")} className={ADD_BUTTON}>
        <Plus className="size-3.5" /> Add question
      </button>
    </div>
  );
}

function QuestionCard({
  workflowId,
  index,
  id,
  spec,
  error,
  scope,
  onId,
  onSpec,
  onDelete,
}: {
  workflowId: string;
  index: number;
  id: string;
  spec: Spec;
  error: string | null;
  scope: PickerScope;
  onId: (id: string) => void;
  onSpec: (spec: Spec) => void;
  onDelete: () => void;
}) {
  const name = `Question ${index + 1}`;
  const known = QUESTION_TYPES.find((t) => t.type === spec.type)?.type;
  return (
    <div role="group" aria-label={name} className="flex flex-col gap-2 rounded border border-subtle bg-canvas p-2">
      <div className="flex items-center gap-1.5">
        <input
          className={inputCls(`h-7 min-w-0 flex-1 font-mono text-xs ${error ? "border-accent-red" : ""}`)}
          value={id}
          placeholder="question_id"
          aria-label={`${name} id`}
          onChange={(e) => onId(e.target.value.trim())}
        />
        <select
          className={inputCls("h-7 w-44 shrink-0 text-[11px]")}
          value={known ?? ""}
          aria-label={`${name} type`}
          onChange={(e) => onSpec(blankQuestion(e.target.value as QuestionType, spec.instructions))}
        >
          {!known && (
            <option value="" disabled>
              Choose a type…
            </option>
          )}
          {QUESTION_TYPES.map((t) => (
            <option key={t.type} value={t.type}>
              {t.label}
            </option>
          ))}
        </select>
        <IconButton label="Delete question" onClick={onDelete} icon={Trash2} danger />
      </div>
      {error && <span className="text-[11px] text-accent-red">{error}</span>}
      <ExpressionInput
        value={text(spec.instructions)}
        onChange={(instructions) => onSpec({ ...spec, instructions })}
        scope={scope}
        placeholder="e.g. Is this email an invoice?"
        ariaLabel={`${name} instructions`}
      />
      {known === "noul" && <YesNoSettings spec={spec} onSpec={onSpec} />}
      {known === "choice" && <ChoiceSettings workflowId={workflowId} spec={spec} onSpec={onSpec} scope={scope} />}
      {known === "score" && <ScoreSettings spec={spec} onSpec={onSpec} scope={scope} />}
    </div>
  );
}

/** Optional meaning of yes and no, and the probability from which the answer is yes. */
function YesNoSettings({ spec, onSpec }: { spec: Spec; onSpec: (spec: Spec) => void }) {
  const criteria = isObject(spec.criteria) ? spec.criteria : {};
  // The node also reads the descriptions directly from the question.
  const description = (key: string) => text(criteria[key]) || text(spec[key]);
  const setDescription = (key: string, value: string) => {
    const texts: Record<string, string> = {
      true_description: description("true_description"),
      false_description: description("false_description"),
      [key]: value,
    };
    const next = { ...spec, criteria: Object.fromEntries(Object.entries(texts).filter(([, v]) => v !== "")) };
    onSpec(without(next, "true_description", "false_description", ...(Object.keys(next.criteria).length === 0 ? ["criteria"] : [])));
  };
  const hasSettings = Boolean(description("true_description") || description("false_description") || spec.threshold !== undefined);
  const [open, setOpen] = useState(hasSettings);
  const threshold = typeof spec.threshold === "number" ? spec.threshold : undefined;
  const badThreshold = threshold !== undefined && (Number.isNaN(threshold) || threshold < 0 || threshold > 1);
  return (
    <details open={open} onToggle={(e) => setOpen(e.currentTarget.open)} className="text-[12px]">
      <summary className="cursor-pointer text-[11px] text-muted hover:text-bright">What counts as yes (optional)</summary>
      <div className="mt-2 flex flex-col gap-1.5">
        {[
          { key: "true_description", label: "Yes means" },
          { key: "false_description", label: "No means" },
        ].map(({ key, label }) => (
          <label key={key} className="flex items-center gap-2">
            <span className="w-20 shrink-0 text-muted">{label}</span>
            <input className={inputCls("h-7 text-[12px]")} value={description(key)} onChange={(e) => setDescription(key, e.target.value)} />
          </label>
        ))}
        <label className="flex items-center gap-2">
          <span className="w-20 shrink-0 text-muted">Threshold</span>
          <input
            type="number"
            min={0}
            max={1}
            step="any"
            className={inputCls(`h-7 w-24 font-mono text-[12px] ${badThreshold ? "border-accent-red" : ""}`)}
            placeholder="0.5"
            value={threshold !== undefined && !Number.isNaN(threshold) ? threshold : ""}
            onChange={(e) => {
              if (e.target.value === "") {
                onSpec(without(spec, "threshold"));
                return;
              }
              const n = Number(e.target.value);
              if (!Number.isNaN(n)) onSpec({ ...spec, threshold: n });
            }}
          />
          <span className="text-[11px] text-muted">Yes from this probability</span>
        </label>
        {badThreshold && <span className="pl-22 text-[11px] text-accent-red">Must be between 0 and 1.</span>}
      </div>
    </details>
  );
}

function without(spec: Spec, ...keys: string[]): Spec {
  return Object.fromEntries(Object.entries(spec).filter(([k]) => !keys.includes(k)));
}

function ChoiceSettings({
  workflowId,
  spec,
  onSpec,
  scope,
}: {
  workflowId: string;
  spec: Spec;
  onSpec: (spec: Spec) => void;
  scope: PickerScope;
}) {
  const { onOpenTypeEditor } = useStudio();
  const typesById = useTypesById(workflowId);
  const source = sourceOf(spec);
  const enumId = text(spec.enum_type_id);
  const enumType = typesById.get(enumId);
  const setSource = (next: ChoiceSource) => {
    if (next === source) return;
    const base = without(spec, "criteria", "enum_type_id");
    onSpec(next === "enum" ? { ...base, enum_type_id: "" } : { ...base, criteria: next === "expression" ? "" : {} });
  };
  return (
    <div className="flex flex-col gap-2">
      <div role="group" aria-label="Options from" className="flex gap-0.5 self-start rounded border border-subtle p-0.5">
        {SOURCES.map((s) => (
          <button
            key={s.source}
            type="button"
            aria-pressed={source === s.source}
            onClick={() => setSource(s.source)}
            className={`rounded px-2 py-0.5 text-[11px] ${source === s.source ? "bg-elevated font-medium text-bright" : "text-muted hover:text-bright"}`}
          >
            {s.label}
          </button>
        ))}
      </div>
      {source === "static" && <StaticOptions criteria={spec.criteria} onChange={(criteria) => onSpec({ ...spec, criteria })} />}
      {source === "enum" && (
        <>
          <TypePicker
            workflowId={workflowId}
            value={enumId || null}
            onChange={(id) => onSpec({ ...spec, enum_type_id: id ?? "" })}
            filterKind="enum"
            emptyLabel="Choose an enum type…"
            ariaLabel="Enum type"
          />
          {enumType && (
            <InlineTypeFieldsEditor
              key={enumType.id}
              type={enumType}
              typesById={typesById}
              onOpenFullEditor={onOpenTypeEditor && (() => onOpenTypeEditor({ mode: "edit", typeId: enumType.id }))}
            />
          )}
          {enumType && enumType.enum_values.length < 2 && <Problem>Add at least 2 options to this type.</Problem>}
        </>
      )}
      {source === "expression" && (
        <>
          <ExpressionInput
            value={text(spec.criteria)}
            onChange={(criteria) => onSpec({ ...spec, criteria })}
            scope={scope}
            placeholder="{{cats.names}}"
            ariaLabel="Options expression"
          />
          <span className="text-[11px] text-muted">
            Accepts a list of strings (e.g. from List categories or SQL query) or a key→description map.
          </span>
        </>
      )}
    </div>
  );
}

function Problem({ children }: { children: string }) {
  return <span className="text-[11px] text-accent-red">{children}</span>;
}

interface OptionRow {
  key: number;
  name: string;
  description: string;
}

/** Options of a map, or of a list written as raw JSON. */
function readOptions(criteria: unknown): Omit<OptionRow, "key">[] {
  if (Array.isArray(criteria)) {
    return criteria.map((o) =>
      isObject(o) ? { name: text(o.value) || text(o.name) || text(o.id), description: text(o.description) } : { name: text(o), description: "" },
    );
  }
  return Object.entries(isObject(criteria) ? criteria : {}).map(([name, d]) => ({ name, description: text(d) }));
}

function StaticOptions({ criteria, onChange }: { criteria: unknown; onChange: (criteria: Record<string, string>) => void }) {
  const [rows, setRows] = useState<OptionRow[]>(() => {
    const read = readOptions(criteria);
    while (read.length < 2) read.push({ name: "", description: "" });
    return read.map((o, key) => ({ key, ...o }));
  });
  const commit = (next: OptionRow[]) => {
    setRows(next);
    const out: Record<string, string> = {};
    for (const r of next) {
      const name = r.name.trim();
      if (name && !Object.hasOwn(out, name)) out[name] = r.description;
    }
    onChange(out);
  };
  const patch = (key: number, p: Partial<OptionRow>) => commit(rows.map((r) => (r.key === key ? { ...r, ...p } : r)));
  const names = rows.map((r) => r.name.trim());
  const duplicate = names.find((n, i) => n !== "" && names.indexOf(n) !== i);
  return (
    <div className="flex flex-col gap-1.5">
      {rows.map((r, i) => (
        <div key={r.key} className="flex items-center gap-1.5">
          <input
            className={inputCls("h-7 w-32 shrink-0 font-mono text-[11px]")}
            value={r.name}
            placeholder="option"
            aria-label={`Option ${i + 1}`}
            onChange={(e) => patch(r.key, { name: e.target.value })}
          />
          <input
            className={inputCls("h-7 min-w-0 flex-1 text-[11px]")}
            value={r.description}
            placeholder="When it applies (optional)"
            aria-label={`Option ${i + 1} description`}
            onChange={(e) => patch(r.key, { description: e.target.value })}
          />
          <IconButton label="Delete option" onClick={() => commit(rows.filter((x) => x.key !== r.key))} icon={Trash2} danger />
        </div>
      ))}
      {duplicate !== undefined ? (
        <Problem>{`“${duplicate}” is listed twice.`}</Problem>
      ) : (
        names.filter(Boolean).length < 2 && <Problem>Add at least 2 options.</Problem>
      )}
      <button
        type="button"
        onClick={() => commit([...rows, { key: Math.max(-1, ...rows.map((r) => r.key)) + 1, name: "", description: "" }])}
        className={`${ADD_BUTTON} self-start`}
      >
        <Plus className="size-3.5" /> Add option
      </button>
    </div>
  );
}

interface LevelRow {
  key: number;
  text: string;
}

function ScoreSettings({ spec, onSpec, scope }: { spec: Spec; onSpec: (spec: Spec) => void; scope: PickerScope }) {
  const [rows, setRows] = useState<LevelRow[]>(() => {
    const read = Array.isArray(spec.criteria) ? spec.criteria.map(text) : [];
    while (read.length < 2) read.push("");
    return read.map((t, key) => ({ key, text: t }));
  });
  if (typeof spec.criteria === "string") {
    return (
      <ExpressionInput
        value={spec.criteria}
        onChange={(criteria) => onSpec({ ...spec, criteria })}
        scope={scope}
        placeholder="A list of level descriptions"
        ariaLabel="Levels expression"
      />
    );
  }
  const commit = (next: LevelRow[]) => {
    setRows(next);
    onSpec({ ...spec, criteria: next.map((r) => r.text).filter((t) => t.trim() !== "") });
  };
  const move = (i: number, by: -1 | 1) => {
    const next = [...rows];
    const [row] = next.splice(i, 1);
    if (row) next.splice(i + by, 0, row);
    commit(next);
  };
  return (
    <div className="flex flex-col gap-1.5">
      <span className="text-[11px] text-muted">Levels, from lowest to highest</span>
      {rows.map((r, i) => (
        <div key={r.key} className="flex items-center gap-1">
          <span className="w-4 shrink-0 text-right font-mono text-[11px] text-muted">{i}</span>
          <input
            className={`${inputClass} h-7 min-w-0 flex-1 text-[11px]`}
            value={r.text}
            placeholder={i === 0 ? "Not urgent" : i === rows.length - 1 ? "Needs action today" : "In between"}
            aria-label={`Level ${i}`}
            onChange={(e) => commit(rows.map((x) => (x.key === r.key ? { ...x, text: e.target.value } : x)))}
          />
          <IconButton label="Move up" disabled={i === 0} onClick={() => move(i, -1)} icon={ArrowUp} />
          <IconButton label="Move down" disabled={i === rows.length - 1} onClick={() => move(i, 1)} icon={ArrowDown} />
          <IconButton label="Delete level" onClick={() => commit(rows.filter((x) => x.key !== r.key))} icon={Trash2} danger />
        </div>
      ))}
      {rows.filter((r) => r.text.trim() !== "").length < 2 && <Problem>Describe at least 2 levels.</Problem>}
      <button
        type="button"
        onClick={() => commit([...rows, { key: Math.max(-1, ...rows.map((r) => r.key)) + 1, text: "" }])}
        className={`${ADD_BUTTON} self-start`}
      >
        <Plus className="size-3.5" /> Add level
      </button>
    </div>
  );
}
