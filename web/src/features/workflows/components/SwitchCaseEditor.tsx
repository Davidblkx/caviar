import { ArrowDown, ArrowUp, Plus, Trash2 } from "lucide-react";
import { inputCls } from "../../../components/ui.tsx";
import { isObject } from "../graphUtils.ts";
import ExpandEditorButton from "./ExpandEditorButton.tsx";
import VariablePickerPopover, { type PickerScope } from "./VariablePickerPopover.tsx";

export interface SwitchCase {
  key: string;
  label?: string;
  expr: string;
}

export function readCases(value: unknown): SwitchCase[] {
  if (!Array.isArray(value)) return [];
  return value.filter(isObject).map((c) => ({
    key: typeof c.key === "string" ? c.key : "",
    label: typeof c.label === "string" ? c.label : undefined,
    expr: typeof c.expr === "string" ? c.expr : "",
  }));
}

/** A case may be wrapped as a template (`{{ $a > 1 }}`); the engine ignores the braces. */
const bareExpression = (expr: string) => /^\s*\{\{(.*)\}\}\s*$/s.exec(expr)?.[1]?.trim() ?? expr;

/** Ordered `switch` cases; each case is a branch handle on the canvas. */
export default function SwitchCaseEditor({
  cases,
  onChange,
  onRenameBranch,
  scope,
}: {
  cases: SwitchCase[];
  onChange: (cases: SwitchCase[]) => void;
  /** Keeps a case's wiring when its key changes. */
  onRenameBranch: (from: string, to: string) => void;
  scope: PickerScope;
}) {
  const keys = cases.map((c) => c.key);
  const update = (i: number, patch: Partial<SwitchCase>) =>
    onChange(cases.map((c, j) => (j === i ? { ...c, ...patch } : c)));
  const move = (i: number, by: number) => {
    const next = [...cases];
    const [c] = next.splice(i, 1);
    next.splice(i + by, 0, c!);
    onChange(next);
  };

  return (
    <div className="flex flex-col gap-2">
      <p className="text-[11px] text-muted">
        Cases are checked in order; the first true expression wins, otherwise <code className="font-mono">default</code>.
        Expressions are bare (e.g. <code className="font-mono">$amount_cents &gt; 10000</code>).
      </p>
      {cases.map((c, i) => {
        const dup = keys.indexOf(c.key) !== i;
        const badKey = !/^[A-Za-z_][A-Za-z0-9_-]*$/.test(c.key) || c.key === "default" || c.key === "on_error";
        return (
          <div key={i} className="flex flex-col gap-1.5 rounded border border-subtle bg-canvas p-2">
            <div className="flex items-center gap-1.5">
              <input
                className={inputCls(`h-7 w-28 font-mono text-[11px] ${dup || badKey ? "border-accent-red" : ""}`)}
                value={c.key}
                aria-label={`Case ${i + 1} key`}
                onChange={(e) => {
                  const key = e.target.value;
                  onRenameBranch(c.key, key);
                  update(i, { key });
                }}
              />
              <input
                className={inputCls("h-7 min-w-0 flex-1 text-[11px]")}
                placeholder="Label"
                value={c.label ?? ""}
                aria-label={`Case ${i + 1} label`}
                onChange={(e) => update(i, { label: e.target.value || undefined })}
              />
              <IconButton label="Move up" disabled={i === 0} onClick={() => move(i, -1)} icon={ArrowUp} />
              <IconButton label="Move down" disabled={i === cases.length - 1} onClick={() => move(i, 1)} icon={ArrowDown} />
              <IconButton label="Delete case" onClick={() => onChange(cases.filter((_, j) => j !== i))} icon={Trash2} danger />
            </div>
            <div className="flex items-start gap-1.5">
              <input
                className={inputCls("h-7 font-mono text-[11px]")}
                placeholder='$status == "paid"'
                value={c.expr}
                aria-label={`Case ${i + 1} expression`}
                onChange={(e) => update(i, { expr: e.target.value })}
              />
              <VariablePickerPopover
                scope={scope}
                onInsert={(t) => update(i, { expr: `${c.expr}${c.expr && !c.expr.endsWith(" ") ? " " : ""}${t.slice(2, -2)}` })}
              />
              <ExpandEditorButton
                title={c.label || c.key || `Case ${i + 1}`}
                mode="expression"
                initialValue={bareExpression(c.expr)}
                scope={scope}
                onSave={(expr) => update(i, { expr })}
              />
            </div>
            {(dup || badKey) && (
              <span className="text-[11px] text-accent-red">
                {dup ? "Keys must be unique." : "Use letters, digits, _ or - (not default/on_error)."}
              </span>
            )}
          </div>
        );
      })}
      <button
        type="button"
        onClick={() => {
          let n = cases.length + 1;
          while (keys.includes(`case_${n}`)) n++;
          onChange([...cases, { key: `case_${n}`, expr: "" }]);
        }}
        className="flex h-7 items-center justify-center gap-1 rounded border border-dashed border-strong text-[12px] text-muted hover:border-accent-blue hover:text-bright"
      >
        <Plus className="size-3.5" /> Add case
      </button>
    </div>
  );
}

/** A small icon-only button for editor rows. */
export function IconButton({
  label,
  onClick,
  icon: Icon,
  disabled,
  danger,
}: {
  label: string;
  onClick: () => void;
  icon: typeof Plus;
  disabled?: boolean;
  danger?: boolean;
}) {
  return (
    <button
      type="button"
      title={label}
      aria-label={label}
      disabled={disabled}
      onClick={onClick}
      className={`flex size-7 shrink-0 items-center justify-center rounded text-muted hover:bg-hover disabled:opacity-30 ${
        danger ? "hover:text-accent-red" : "hover:text-bright"
      }`}
    >
      <Icon className="size-3.5" />
    </button>
  );
}
