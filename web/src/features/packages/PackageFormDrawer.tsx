import { useState } from "react";
import type { Package, PackageStatus } from "../../api/types.ts";
import Drawer from "../../components/Drawer.tsx";
import { Button, Field, inputCls, inputClass, textareaClass } from "../../components/ui.tsx";
import { humanize } from "../../lib/format.ts";
import { UserSelect } from "../finance/common.tsx";
import InvoicePicker from "../finance/InvoicePicker.tsx";
import { blankToNull, useFinanceUsers } from "../finance/financeData.ts";
import { STATUSES, safeUrl } from "./packageModel.ts";

export default function PackageFormDrawer({
  pkg,
  onClose,
  onSave,
  busy,
}: {
  pkg: Package | null;
  onClose: () => void;
  onSave: (body: import("../../api/schema").components["schemas"]["CreatePackageRequest"]) => Promise<boolean>;
  busy: boolean;
}) {
  const users = useFinanceUsers();
  const [f, setF] = useState({
    description: pkg?.description ?? "",
    provider: pkg?.provider ?? "",
    tracking_id: pkg?.tracking_id ?? "",
    url: pkg?.url ?? "",
    status: pkg?.status ?? ("ordered" as PackageStatus),
    expected_delivery: pkg?.expected_delivery ?? "",
    invoice_id: pkg?.invoice_id ?? null,
    user_id: pkg?.user_id ?? null,
    notes: pkg?.notes ?? "",
  });
  const [touched, setTouched] = useState(false);
  const set = (k: keyof typeof f) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement>) =>
    setF({ ...f, [k]: e.target.value });
  const errors = {
    description: f.description.trim() ? undefined : "Required",
    provider: f.provider.trim() ? undefined : "Required",
    url: f.url.trim() === "" || safeUrl(f.url.trim()) ? undefined : "Must start with http:// or https://",
  };
  const valid = Object.values(errors).every((e) => !e);

  const save = async () => {
    setTouched(true);
    if (!valid) return;
    const ok = await onSave({
      description: f.description.trim(),
      provider: f.provider.trim(),
      tracking_id: blankToNull(f.tracking_id),
      url: blankToNull(f.url),
      status: f.status,
      expected_delivery: f.expected_delivery || null,
      invoice_id: f.invoice_id,
      user_id: f.user_id,
      notes: blankToNull(f.notes),
      // The server stamps delivery time when the status becomes delivered.
      delivered_at: pkg?.delivered_at ?? null,
    });
    if (ok) onClose();
  };

  return (
    <Drawer
      title={pkg ? `Edit ${pkg.description}` : "Add package"}
      onClose={onClose}
      onSubmit={() => void save()}
      width="max-w-lg"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" busy={busy}>{pkg ? "Save" : "Add"}</Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label="Description" required error={touched ? errors.description : undefined}>
          <input className={inputClass} value={f.description} onChange={set("description")} placeholder="Desk lamp" />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Carrier / store" required error={touched ? errors.provider : undefined}>
            <input className={inputClass} value={f.provider} onChange={set("provider")} placeholder="CTT" />
          </Field>
          <Field label="Tracking id">
            <input className={inputCls("font-mono")} value={f.tracking_id} onChange={set("tracking_id")} />
          </Field>
        </div>
        <Field label="Tracking link" error={touched ? errors.url : undefined}>
          <input className={inputClass} type="url" value={f.url} onChange={set("url")} placeholder="https://" />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Status">
            <select className={inputClass} value={f.status} onChange={set("status")}>
              {STATUSES.map((s) => <option key={s} value={s}>{humanize(s)}</option>)}
            </select>
          </Field>
          <Field label="Expected delivery">
            <input type="date" className={inputClass} value={f.expected_delivery} onChange={set("expected_delivery")} />
          </Field>
        </div>
        <InvoicePicker value={f.invoice_id} onChange={(invoice_id) => setF({ ...f, invoice_id })} />
        <Field label="For">
          <UserSelect users={users.data ?? []} value={f.user_id} onChange={(user_id) => setF({ ...f, user_id })} />
        </Field>
        <Field label="Notes">
          <textarea className={`${textareaClass} h-16 font-sans text-[13px]`} value={f.notes} onChange={set("notes")} />
        </Field>
      </div>
    </Drawer>
  );
}
