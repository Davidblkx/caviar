import { useState, type FormEvent } from "react";
import { Check, Pencil, Plus, Trash2, Wand2, X } from "lucide-react";
import { api, call } from "../../api/client.ts";
import { useToast } from "../../components/Toast.tsx";
import { Button, Card, EmptyState, ErrorBanner, Modal, Spinner, inputCls } from "../../components/ui.tsx";
import { CategoryPill, Pill, confirmDelete } from "./common.tsx";
import {
  blankToNull,
  byId,
  plural,
  useCategories,
  useFinanceAction,
  useProviderMappings,
  type Category,
  type MatchMode,
  type ProviderMapping,
} from "./financeData.ts";

const SWATCHES = ["#61afef", "#98c379", "#e5c07b", "#e06c75", "#c678dd", "#56b6c2", "#d19a66", "#abb2bf"];

export default function CategoriesMappingsTab() {
  const categories = useCategories();
  const mappings = useProviderMappings();
  const error = categories.error ?? mappings.error;
  if (error) return <ErrorBanner error={error} />;
  if (!categories.data || !mappings.data) return <Spinner />;
  return (
    <div className="grid grid-cols-1 gap-4 min-[1280px]:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
      <CategoriesCard categories={categories.data} />
      <MappingsCard mappings={mappings.data} categories={categories.data} />
    </div>
  );
}

// ----------------------------------------------------------------- categories

function CategoriesCard({ categories }: { categories: Category[] }) {
  const { busy, run } = useFinanceAction();
  const [editing, setEditing] = useState<string | null>(null);
  return (
    <Card title="Categories" bodyClassName="">
      <div className="border-b border-subtle p-3">
        <CategoryForm key="new" onDone={() => undefined} />
      </div>
      {categories.length === 0 ? (
        <EmptyState>No categories yet.</EmptyState>
      ) : (
        <ul className="divide-y divide-[var(--border-subtle)]">
          {categories.map((c) =>
            editing === c.id ? (
              <li key={c.id} className="p-3">
                <CategoryForm category={c} onDone={() => setEditing(null)} />
              </li>
            ) : (
              <li key={c.id} className="flex items-center gap-2 px-4 py-2">
                <span className="min-w-0 flex-1"><CategoryPill category={c} /></span>
                <Button size="sm" variant="ghost" icon={Pencil} onClick={() => setEditing(c.id)} aria-label={`Edit ${c.name}`} />
                <Button
                  size="sm"
                  variant="ghost"
                  icon={Trash2}
                  busy={busy === c.id}
                  className="hover:text-accent-red"
                  aria-label={`Delete ${c.name}`}
                  onClick={() =>
                    confirmDelete(`category "${c.name}"`) &&
                    void run(c.id, () => call(api.DELETE("/api/v1/finance/categories/{id}", { params: { path: { id: c.id } } })), "Category deleted")
                  }
                />
              </li>
            ),
          )}
        </ul>
      )}
    </Card>
  );
}

function CategoryForm({ category, onDone }: { category?: Category; onDone: () => void }) {
  const [name, setName] = useState(category?.name ?? "");
  const [color, setColor] = useState(category?.color ?? SWATCHES[0]!);
  const [icon, setIcon] = useState(category?.icon ?? "");
  const { busy, run } = useFinanceAction();

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    const body = { name: name.trim(), color, icon: blankToNull(icon) };
    const ok = await run(
      "save",
      () =>
        category
          ? call(api.PUT("/api/v1/finance/categories/{id}", { params: { path: { id: category.id } }, body }))
          : call(api.POST("/api/v1/finance/categories", { body })),
      category ? "Category updated" : `Added ${body.name}`,
    );
    if (ok) {
      if (!category) {
        setName("");
        setIcon("");
      }
      onDone();
    }
  };

  return (
    <form onSubmit={(e) => void submit(e)} className="flex flex-wrap items-center gap-2">
      <input
        type="color"
        value={color}
        onChange={(e) => setColor(e.target.value)}
        className="h-8 w-9 shrink-0 cursor-pointer rounded border border-subtle bg-canvas p-0.5"
        aria-label="Color"
      />
      <input className={inputCls("w-12 text-center")} value={icon} onChange={(e) => setIcon(e.target.value)} placeholder="🏷" maxLength={4} aria-label="Icon (emoji)" />
      <input className={inputCls("min-w-32 flex-1")} value={name} onChange={(e) => setName(e.target.value)} placeholder={category ? "Name" : "New category"} aria-label="Category name" />
      {category ? (
        <>
          <Button type="submit" size="sm" variant="primary" icon={Check} busy={busy === "save"} disabled={!name.trim()} aria-label="Save category" />
          <Button size="sm" variant="ghost" icon={X} onClick={onDone} aria-label="Cancel" />
        </>
      ) : (
        <Button type="submit" size="sm" variant="primary" icon={Plus} busy={busy === "save"} disabled={!name.trim()}>
          Add
        </Button>
      )}
    </form>
  );
}

// ------------------------------------------------------------------- mappings

function MappingsCard({ mappings, categories }: { mappings: ProviderMapping[]; categories: Category[] }) {
  const { busy, run } = useFinanceAction();
  const [editing, setEditing] = useState<string | null>(null);
  const [applyOpen, setApplyOpen] = useState(false);
  const categoryMap = byId(categories);
  return (
    <Card
      title="Provider → category rules"
      actions={
        <Button size="sm" icon={Wand2} disabled={mappings.length === 0} onClick={() => setApplyOpen(true)}>
          Apply rules
        </Button>
      }
      bodyClassName=""
    >
      {applyOpen && <ApplyRulesModal onClose={() => setApplyOpen(false)} />}
      <div className="border-b border-subtle p-3">
        {categories.length === 0 ? (
          <p className="text-xs text-muted">Create a category first.</p>
        ) : (
          <MappingForm key="new" categories={categories} onDone={() => undefined} />
        )}
        <p className="mt-2 text-[11px] text-muted">
          New invoices and ledger rows without a category get one from the first matching rule. Matching ignores case.
        </p>
      </div>
      {mappings.length === 0 ? (
        <EmptyState>No rules yet.</EmptyState>
      ) : (
        <div className="overflow-x-auto">
          <table className="w-full text-[13px]">
            <thead className="border-b border-subtle text-left text-[11px] tracking-wide text-muted uppercase">
              <tr>
                <th className="px-4 py-2 font-medium">Provider pattern</th>
                <th className="px-2 py-2 font-medium">Match</th>
                <th className="px-2 py-2 font-medium">Category</th>
                <th className="px-4 py-2" />
              </tr>
            </thead>
            <tbody>
              {mappings.map((m) =>
                editing === m.id ? (
                  <tr key={m.id} className="border-b border-subtle last:border-0">
                    <td colSpan={4} className="p-3">
                      <MappingForm mapping={m} categories={categories} onDone={() => setEditing(null)} />
                    </td>
                  </tr>
                ) : (
                  <tr key={m.id} className="border-b border-subtle last:border-0">
                    <td className="px-4 py-2 font-mono text-xs text-bright">{m.provider_pattern}</td>
                    <td className="px-2 py-2"><Pill tone={m.match_mode === "exact" ? "blue" : "purple"}>{m.match_mode}</Pill></td>
                    <td className="px-2 py-2"><CategoryPill category={categoryMap.get(m.category_id)} fallback={m.category_name ?? "Deleted category"} /></td>
                    <td className="px-4 py-2">
                      <div className="flex justify-end gap-0.5">
                        <Button size="sm" variant="ghost" icon={Pencil} onClick={() => setEditing(m.id)} aria-label={`Edit rule ${m.provider_pattern}`} />
                        <Button
                          size="sm"
                          variant="ghost"
                          icon={Trash2}
                          busy={busy === m.id}
                          className="hover:text-accent-red"
                          aria-label={`Delete rule ${m.provider_pattern}`}
                          onClick={() =>
                            confirmDelete(`the rule for "${m.provider_pattern}"`) &&
                            void run(m.id, () => call(api.DELETE("/api/v1/finance/provider-mappings/{id}", { params: { path: { id: m.id } } })), "Rule deleted")
                          }
                        />
                      </div>
                    </td>
                  </tr>
                ),
              )}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  );
}

function ApplyRulesModal({ onClose }: { onClose: () => void }) {
  const [invoices, setInvoices] = useState(true);
  const [ledger, setLedger] = useState(true);
  const [override, setOverride] = useState(false);
  const { busy, run } = useFinanceAction();
  const toast = useToast();

  const apply = async () => {
    const res = await run("apply", () =>
      call(
        api.POST("/api/v1/finance/provider-mappings/apply", {
          body: { apply_to_invoices: invoices, apply_to_ledger: ledger, override_existing: override },
        }),
      ),
    );
    if (!res) return;
    const counts = [
      ...(invoices ? [plural(res.invoices_updated, "invoice")] : []),
      ...(ledger ? [plural(res.ledger_rows_updated, "ledger row")] : []),
    ];
    const none = res.invoices_updated + res.ledger_rows_updated === 0;
    toast({ kind: "success", message: none ? "No items needed updating" : `Updated ${counts.join(" and ")}` });
    onClose();
  };

  return (
    <Modal
      title="Apply provider rules"
      onClose={onClose}
      width="max-w-md"
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={busy === "apply"} disabled={!invoices && !ledger} onClick={() => void apply()}>
            Apply rules
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <CheckOption label="Apply to invoices" hint="Matches against invoice provider" checked={invoices} onChange={setInvoices} />
        <CheckOption label="Apply to ledger rows" hint="Matches against merchant, falling back to description" checked={ledger} onChange={setLedger} />
        <hr className="border-subtle" />
        <CheckOption
          label="Override existing categories"
          hint="Reassign items that already have a category when a rule matches. Items with no matching rule keep their current category."
          checked={override}
          onChange={setOverride}
        />
      </div>
    </Modal>
  );
}

function CheckOption({ label, hint, checked, onChange }: { label: string; hint: string; checked: boolean; onChange: (checked: boolean) => void }) {
  return (
    <label className="flex cursor-pointer items-start gap-2.5">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} className="mt-0.5 accent-[var(--accent-blue)]" />
      <span className="flex flex-col gap-0.5">
        <span className="text-[13px] text-bright">{label}</span>
        <span className="text-xs text-muted">{hint}</span>
      </span>
    </label>
  );
}

function MappingForm({
  mapping,
  categories,
  onDone,
}: {
  mapping?: ProviderMapping;
  categories: Category[];
  onDone: () => void;
}) {
  const [pattern, setPattern] = useState(mapping?.provider_pattern ?? "");
  const [mode, setMode] = useState<MatchMode>(mapping?.match_mode ?? "contains");
  const [categoryId, setCategoryId] = useState(mapping?.category_id ?? categories[0]?.id ?? "");
  const { busy, run } = useFinanceAction();
  const valid = pattern.trim() !== "" && categoryId !== "";

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!valid) return;
    const body = { provider_pattern: pattern.trim(), match_mode: mode, category_id: categoryId };
    const ok = await run(
      "save",
      () =>
        mapping
          ? call(api.PUT("/api/v1/finance/provider-mappings/{id}", { params: { path: { id: mapping.id } }, body }))
          : call(api.POST("/api/v1/finance/provider-mappings", { body })),
      mapping ? "Rule updated" : "Rule added",
    );
    if (ok) {
      if (!mapping) setPattern("");
      onDone();
    }
  };

  return (
    <form onSubmit={(e) => void submit(e)} className="flex flex-wrap items-center gap-2">
      <input className={inputCls("min-w-40 flex-[2] font-mono")} value={pattern} onChange={(e) => setPattern(e.target.value)} placeholder="edp comercial" aria-label="Provider pattern" />
      <select className={inputCls("w-28")} value={mode} onChange={(e) => setMode(e.target.value as MatchMode)} aria-label="Match mode">
        <option value="contains">contains</option>
        <option value="exact">exact</option>
      </select>
      <span className="text-muted" aria-hidden>→</span>
      <select className={inputCls("min-w-32 flex-1")} value={categoryId} onChange={(e) => setCategoryId(e.target.value)} aria-label="Category">
        {categories.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
      </select>
      {mapping ? (
        <>
          <Button type="submit" size="sm" variant="primary" icon={Check} busy={busy === "save"} disabled={!valid} aria-label="Save rule" />
          <Button size="sm" variant="ghost" icon={X} onClick={onDone} aria-label="Cancel" />
        </>
      ) : (
        <Button type="submit" size="sm" variant="primary" icon={Plus} busy={busy === "save"} disabled={!valid}>
          Add rule
        </Button>
      )}
    </form>
  );
}
