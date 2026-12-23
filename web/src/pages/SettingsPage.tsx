import { useEffect, useMemo, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { RotateCcw, Save } from "lucide-react";
import PageHeader from "../components/PageHeader.tsx";
import { Button, ErrorBanner, Spinner, Tabs } from "../components/ui.tsx";
import { useToast } from "../components/Toast.tsx";
import { ApiError, api, call } from "../api/client.ts";
import { ASSIST_MODELS_KEY } from "../api/queries.ts";
import type { ConfigResponse } from "../api/types.ts";
import ConfigSectionTab from "../features/settings/ConfigSectionTab.tsx";
import ProtonBridgeTab from "../features/settings/ProtonBridgeTab.tsx";
import ApiTokensTab from "../features/settings/ApiTokensTab.tsx";
import SeenEmailsCard from "../features/settings/SeenEmailsCard.tsx";
import DedupKeysTab from "../features/settings/DedupKeysTab.tsx";
import {
  buildUpdate,
  checkValue,
  fieldErrors,
  getPath,
  groupSections,
  type ConfigDraft,
} from "../features/settings/configModel.ts";

const CONFIG_KEY = ["config"];
const TOKENS = "api-tokens";
const DEDUP = "deduplication";
const PROTON_SECTION = "Proton Bridge";

function omit<T>(record: Record<string, T>, key: string): Record<string, T> {
  const next = { ...record };
  delete next[key];
  return next;
}

const slug = (section: string) => section.toLowerCase().replace(/[^a-z0-9]+/g, "-");

export default function SettingsPage() {
  const config = useQuery({ queryKey: CONFIG_KEY, queryFn: () => call(api.GET("/api/v1/config")) });
  const [params, setParams] = useSearchParams();
  if (config.error) {
    return (
      <>
        <PageHeader title="Settings" />
        <div className="p-6"><ErrorBanner error={config.error} onRetry={() => void config.refetch()} /></div>
      </>
    );
  }
  if (!config.data) return <Spinner />;
  return <Settings config={config.data} tab={params.get("tab")} scope={params.get("scope") ?? ""} onTab={(t) => setParams({ tab: t }, { replace: true })} />;
}

function Settings({
  config,
  tab,
  scope,
  onTab,
}: {
  config: ConfigResponse;
  tab: string | null;
  /** Deduplication scope to start with. */
  scope: string;
  onTab: (tab: string) => void;
}) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const sections = useMemo(() => groupSections(config.schema), [config.schema]);
  const [draft, setDraft] = useState<ConfigDraft>({});
  const [serverErrors, setServerErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);

  const dirtySections = new Set(config.schema.filter((f) => f.path in draft).map((f) => f.section));
  const dirty = dirtySections.size > 0;
  const invalid = config.schema.some((f) => f.path in draft && checkValue(f, draft[f.path]) !== null);

  useEffect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);

  const tabs = [
    ...sections.map((s) => ({
      id: slug(s.name),
      label: (
        <>
          {s.name}
          {dirtySections.has(s.name) && <span className="size-1.5 rounded-full bg-accent-amber" aria-label="unsaved changes" />}
        </>
      ),
    })),
    { id: TOKENS, label: "API tokens" },
    { id: DEDUP, label: "Deduplication" },
  ];
  const active = tab && tabs.some((t) => t.id === tab) ? tab : (tabs[0]?.id ?? TOKENS);
  const section = sections.find((s) => slug(s.name) === active);

  const change = (path: string, value: unknown) => {
    const saved = getPath(config.values, path);
    setServerErrors((errors) => omit(errors, path));
    // Back to the saved value: no longer an edit.
    setDraft((d) => (String(value) === String(saved ?? "") ? omit(d, path) : { ...d, [path]: value }));
  };
  const revert = (path: string) => setDraft((d) => omit(d, path));

  const save = async () => {
    setSaving(true);
    try {
      const next = await call(api.PUT("/api/v1/config", { body: { values: buildUpdate(config.schema, draft) } }));
      queryClient.setQueryData(CONFIG_KEY, next);
      setDraft({});
      setServerErrors({});
      toast({ kind: "success", message: "Settings saved" });
      // The sidecar settings may have changed: re-check the Bridge.
      void queryClient.invalidateQueries({ queryKey: ["integrations"] });
      // API keys and model settings decide what the expression assistant can use.
      void queryClient.invalidateQueries({ queryKey: ASSIST_MODELS_KEY });
    } catch (e) {
      if (e instanceof ApiError) setServerErrors(fieldErrors(e.details));
      toast({ kind: "error", message: e instanceof Error ? e.message : String(e) });
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <PageHeader title="Settings" />
      <div className="flex min-h-0 flex-1 flex-col">
        <Tabs tabs={tabs} value={active} onChange={onTab} className="overflow-x-auto px-6 pt-3" />
        <div className="min-h-0 flex-1 overflow-auto p-6">
          {section ? (
            <div className="flex flex-col gap-6">
              <ConfigSectionTab
                fields={section.fields}
                values={config.values}
                draft={draft}
                serverErrors={serverErrors}
                onChange={change}
                onRevert={revert}
              />
              {section.name === PROTON_SECTION && (
                <>
                  <ProtonBridgeTab />
                  <SeenEmailsCard />
                </>
              )}
            </div>
          ) : active === TOKENS ? (
            <ApiTokensTab />
          ) : (
            <DedupKeysTab key={scope} initialScope={scope} />
          )}
        </div>
        {dirty && (
          <div className="flex items-center justify-end gap-3 border-t border-subtle bg-surface px-6 py-2.5">
            <span className="mr-auto text-xs text-muted">
              Unsaved changes in {[...dirtySections].join(", ")}
            </span>
            <Button
              icon={RotateCcw}
              disabled={saving}
              onClick={() => {
                setDraft({});
                setServerErrors({});
              }}
            >
              Reset
            </Button>
            <Button variant="primary" icon={Save} busy={saving} disabled={invalid} onClick={() => void save()}>
              Save changes
            </Button>
          </div>
        )}
      </div>
    </>
  );
}
