import { useState } from "react";
import { api, call } from "../../api/client.ts";
import { useToast } from "../../components/Toast.tsx";
import { Button, EmptyState, Modal, inputCls } from "../../components/ui.tsx";
import { Pill } from "./common.tsx";
import {
  normalizeProvider,
  plural,
  saveProviderRule,
  useFinanceAction,
  type Category,
  type Invoice,
  type MatchMode,
  type ProviderMapping,
} from "./financeData.ts";

interface Row {
  /** Normalized provider the row was made from. */
  provider: string;
  include: boolean;
  pattern: string;
  match_mode: MatchMode;
  category_id: string;
}

const byPattern = (mappings: ProviderMapping[]) => new Map(mappings.map((m) => [m.provider_pattern, m]));

/** One row per distinct provider, prefilled from its invoices and any rule it already has. */
function initialRows(invoices: Invoice[], mappings: ProviderMapping[]): Row[] {
  const existing = byPattern(mappings);
  const categories = new Map<string, string>();
  for (const i of invoices) {
    const provider = normalizeProvider(i.provider);
    if (provider) categories.set(provider, categories.get(provider) || i.category_id || "");
  }
  return [...categories].map(([provider, category]) => {
    const rule = existing.get(provider);
    const category_id = category || rule?.category_id || "";
    return {
      provider,
      include: rule?.category_id !== category_id || !rule,
      pattern: provider,
      match_mode: rule?.match_mode ?? "contains",
      category_id,
    };
  });
}

/** The longest `contains` rule already matching `pattern` (same precedence as the server). */
function coveringRule(pattern: string, mappings: ProviderMapping[]): ProviderMapping | undefined {
  return mappings
    .filter((m) => m.match_mode === "contains" && m.provider_pattern !== pattern && pattern.includes(m.provider_pattern))
    .sort((a, b) => b.provider_pattern.length - a.provider_pattern.length)[0];
}

/** Creates (or updates) provider → category rules from the selected invoices. */
export default function CreateRulesModal({
  invoices,
  categories,
  existingMappings,
  onClose,
  onSuccess,
}: {
  invoices: Invoice[];
  categories: Category[];
  existingMappings: ProviderMapping[];
  onClose: () => void;
  onSuccess?: () => void;
}) {
  const [rows, setRows] = useState(() => initialRows(invoices, existingMappings));
  const [alsoApply, setAlsoApply] = useState(true);
  const { busy, run } = useFinanceAction();
  const toast = useToast();
  // Remember rules already saved in an earlier attempt so retrying after a mid-loop error
  // updates them instead of re-POSTing and hitting 409 Conflict.
  const [savedRules, setSavedRules] = useState<Map<string, ProviderMapping>>(() => new Map());
  const existing = byPattern(existingMappings);
  for (const [k, v] of savedRules) {
    if (!existing.has(k)) existing.set(k, v);
  }

  const patch = (index: number, change: Partial<Row>) =>
    setRows((all) => all.map((r, i) => (i === index ? { ...r, ...change } : r)));

  const included = rows.filter((r) => r.include);
  const problem = (row: Row): string | null => {
    if (!row.include) return null;
    const pattern = normalizeProvider(row.pattern);
    if (!pattern) return "Enter a pattern";
    if (included.filter((r) => normalizeProvider(r.pattern) === pattern).length > 1) return "Duplicate pattern";
    if (!row.category_id) return "Select a category";
    return null;
  };
  const valid = categories.length > 0 && included.length > 0 && included.every((r) => !problem(r));

  const save = async () => {
    const localSaved = new Map(savedRules);
    const saved = await run("create-rules", async () => {
      let created = 0;
      let updated = 0;
      try {
        for (const row of included) {
          const key = normalizeProvider(row.pattern);
          const rule = existing.get(key) ?? localSaved.get(key);
          const persisted = await saveProviderRule(rule, row.pattern, row.match_mode, row.category_id);
          localSaved.set(key, persisted);
          if (rule) updated += 1;
          else created += 1;
        }
        return { created, updated };
      } finally {
        setSavedRules(new Map(localSaved));
      }
    });
    if (!saved) return;
    const parts = [
      ...(saved.created ? [`created ${plural(saved.created, "rule")}`] : []),
      ...(saved.updated ? [`updated ${plural(saved.updated, "rule")}`] : []),
    ];
    // Apply in a second step so if only applying fails, the modal still closes and rules
    // aren't silently re-submitted as updates.
    if (alsoApply) {
      const res = await run("create-rules", () =>
        call(
          api.POST("/api/v1/finance/provider-mappings/apply", {
            body: { apply_to_invoices: true, apply_to_ledger: true, override_existing: false },
          }),
        ),
      );
      if (res) {
        const applied = [
          ...(res.invoices_updated ? [plural(res.invoices_updated, "invoice")] : []),
          ...(res.ledger_rows_updated ? [plural(res.ledger_rows_updated, "ledger row")] : []),
        ];
        if (applied.length > 0) parts.push(`categorized ${applied.join(" and ")}`);
      }
    }
    const text = parts.join(", ");
    if (text) toast({ kind: "success", message: text.charAt(0).toUpperCase() + text.slice(1) });
    onSuccess?.();
    onClose();
  };

  return (
    <Modal
      title="Create provider rules"
      onClose={onClose}
      width="max-w-3xl"
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={busy === "create-rules"} disabled={!valid} onClick={() => void save()}>
            Save rules ({included.length})
          </Button>
        </>
      }
    >
      {categories.length === 0 ? (
        <EmptyState>Create a category first on the Categories tab.</EmptyState>
      ) : (
        <div className="flex flex-col gap-3">
          <p className="text-xs text-muted">
            Invoices and ledger rows matching a pattern get its category. Shorten a pattern to match more, e.g. “edp comercial s.a.” to “edp”.
          </p>
          <ul className="flex flex-col divide-y divide-[var(--border-subtle)] rounded-md border border-subtle">
            {rows.map((row, index) => (
              <li key={row.provider} className="flex flex-col gap-1.5 p-3">
                <div className={`flex flex-wrap items-center gap-2 ${row.include ? "" : "opacity-60"}`}>
                  <input
                    type="checkbox"
                    checked={row.include}
                    onChange={(e) => patch(index, { include: e.target.checked })}
                    aria-label={`Include ${row.provider}`}
                    className="accent-[var(--accent-blue)]"
                  />
                  <input
                    className={inputCls("min-w-40 flex-[2] font-mono text-xs")}
                    value={row.pattern}
                    onChange={(e) => patch(index, { pattern: e.target.value })}
                    aria-label={`Pattern for ${row.provider}`}
                  />
                  <select
                    className={inputCls("w-28")}
                    value={row.match_mode}
                    onChange={(e) => patch(index, { match_mode: e.target.value as MatchMode })}
                    aria-label={`Match mode for ${row.provider}`}
                  >
                    <option value="contains">contains</option>
                    <option value="exact">exact</option>
                  </select>
                  <span className="text-muted" aria-hidden>→</span>
                  <select
                    className={inputCls("min-w-32 flex-1")}
                    value={row.category_id}
                    onChange={(e) => patch(index, { category_id: e.target.value })}
                    aria-label={`Category for ${row.provider}`}
                  >
                    <option value="" disabled>Select category…</option>
                    {categories.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
                  </select>
                </div>
                <RowStatus row={row} problem={problem(row)} mappings={existingMappings} />
              </li>
            ))}
          </ul>
          <label className="flex cursor-pointer items-center gap-2 text-[13px]">
            <input type="checkbox" checked={alsoApply} onChange={(e) => setAlsoApply(e.target.checked)} className="accent-[var(--accent-blue)]" />
            Also apply rules to uncategorized invoices &amp; ledger rows
          </label>
        </div>
      )}
    </Modal>
  );
}

function RowStatus({ row, problem, mappings }: { row: Row; problem: string | null; mappings: ProviderMapping[] }) {
  const pattern = normalizeProvider(row.pattern);
  const rule = mappings.find((m) => m.provider_pattern === pattern);
  const covering = rule ? undefined : coveringRule(pattern, mappings);
  const same = rule?.category_id === row.category_id && rule.match_mode === row.match_mode;
  if (!problem && !rule && !covering) return null;
  return (
    <div className="flex flex-wrap items-center gap-2 pl-5 text-xs text-muted">
      {problem && <span className="text-accent-red">{problem}</span>}
      {rule && (same ? <Pill>Already matches</Pill> : <Pill tone="amber">Updates existing rule</Pill>)}
      {rule && rule.category_id !== row.category_id && <span>currently {rule.category_name ?? "a deleted category"}</span>}
      {covering && <span>Covered by contains rule “{covering.provider_pattern}”</span>}
    </div>
  );
}
