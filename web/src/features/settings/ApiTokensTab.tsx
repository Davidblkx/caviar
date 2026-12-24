import { useState, type FormEvent } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, Check, Copy, KeyRound, Plus, Smartphone } from "lucide-react";
import { api, call, errorMessage } from "../../api/client.ts";
import type { ApiToken, TokenScope } from "../../api/types.ts";
import { Button, Card, EmptyState, ErrorBanner, Field, Modal, Spinner, inputClass, inputCls } from "../../components/ui.tsx";
import QrCodeSvg from "../../components/QrCodeSvg.tsx";
import { useToast } from "../../components/Toast.tsx";
import { formatDateTime, relativeTime } from "../../lib/format.ts";
import { useNow } from "../../lib/useNow.ts";

const KEY = ["auth", "tokens"];

const SCOPES: { id: TokenScope; label: string; description: string }[] = [
  { id: "read_only", label: "Read only", description: "View jobs, history, finance and packages, e.g. a mobile app." },
  { id: "trigger", label: "Trigger", description: "Read access plus running workflows, e.g. a webhook or shortcut." },
  { id: "full", label: "Full", description: "Everything the dashboard and Android app can do (browser-only settings excluded)." },
];

const SCOPE_TONE: Record<TokenScope, string> = {
  read_only: "border-subtle text-primary",
  trigger: "border-accent-blue/50 text-accent-blue",
  full: "border-accent-amber/50 text-accent-amber",
};

export default function ApiTokensTab() {
  const tokens = useQuery({ queryKey: KEY, queryFn: () => call(api.GET("/api/v1/tokens")) });
  const queryClient = useQueryClient();
  const toast = useToast();
  const now = useNow(30_000);
  const [created, setCreated] = useState<{ name: string; token: string; scope: TokenScope } | null>(null);
  const [revoking, setRevoking] = useState<string | null>(null);

  const revoke = async (t: ApiToken) => {
    if (!window.confirm(`Revoke "${t.name}"? Anything using it stops working immediately.`)) return;
    setRevoking(t.id);
    try {
      await call(api.DELETE("/api/v1/tokens/{id}", { params: { path: { id: t.id } } }));
      toast({ kind: "success", message: `Revoked ${t.name}` });
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
    } finally {
      setRevoking(null);
      void queryClient.invalidateQueries({ queryKey: KEY });
    }
  };

  return (
    <div className="flex max-w-5xl flex-col gap-4">
      <CreateTokenForm
        onCreated={(name, token, scope) => {
          setCreated({ name, token, scope });
          void queryClient.invalidateQueries({ queryKey: KEY });
        }}
      />
      <Card title="Tokens" bodyClassName="">
        {tokens.error ? (
          <div className="p-4"><ErrorBanner error={tokens.error} onRetry={() => void tokens.refetch()} /></div>
        ) : !tokens.data ? (
          <Spinner />
        ) : tokens.data.length === 0 ? (
          <EmptyState>No API tokens yet.</EmptyState>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full text-[13px]">
              <thead className="border-b border-subtle text-left text-[11px] tracking-wide text-muted uppercase">
                <tr>
                  <th className="px-4 py-2 font-medium">Name</th>
                  <th className="px-2 py-2 font-medium">Scope</th>
                  <th className="px-2 py-2 font-medium">Prefix</th>
                  <th className="px-2 py-2 font-medium">Last used</th>
                  <th className="px-2 py-2 font-medium">Expires</th>
                  <th className="px-4 py-2 text-right font-medium" />
                </tr>
              </thead>
              <tbody>
                {tokens.data.map((t) => {
                  const expired = !!t.expires_at && new Date(t.expires_at).getTime() < now;
                  const inactive = !!t.revoked_at || expired;
                  return (
                    <tr key={t.id} className={`border-b border-subtle last:border-0 ${inactive ? "opacity-55" : ""}`}>
                      <td className="px-4 py-2 text-bright">{t.name}</td>
                      <td className="px-2 py-2">
                        <span className={`rounded-full border px-2 py-0.5 text-[11px] ${SCOPE_TONE[t.scope]}`}>{t.scope}</span>
                      </td>
                      <td className="px-2 py-2 font-mono text-xs">{t.token_prefix}…</td>
                      <td className="px-2 py-2 text-xs text-muted" title={t.last_used_at ? formatDateTime(t.last_used_at) : undefined}>
                        {t.last_used_at ? relativeTime(t.last_used_at, now) : "never"}
                      </td>
                      <td className="px-2 py-2 text-xs whitespace-nowrap text-muted">
                        {t.expires_at ? (expired ? "expired " : "") + formatDateTime(t.expires_at) : "never"}
                      </td>
                      <td className="px-4 py-2 text-right">
                        {t.revoked_at ? (
                          <span className="text-xs text-accent-red" title={formatDateTime(t.revoked_at)}>revoked</span>
                        ) : (
                          <Button size="sm" variant="ghost" busy={revoking === t.id} onClick={() => void revoke(t)} className="hover:text-accent-red">
                            Revoke
                          </Button>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </Card>
      {created && <CopyOnceModal {...created} onClose={() => setCreated(null)} />}
    </div>
  );
}

function CreateTokenForm({ onCreated }: { onCreated: (name: string, token: string, scope: TokenScope) => void }) {
  const [name, setName] = useState("");
  const [scope, setScope] = useState<TokenScope>("read_only");
  const [days, setDays] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const daysValid = days === "" || (/^\d+$/.test(days) && Number(days) > 0);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim() || !daysValid) return;
    setBusy(true);
    setError(null);
    try {
      const res = await call(
        api.POST("/api/v1/tokens", {
          body: { name: name.trim(), scope, ...(days ? { expires_in_days: Number(days) } : {}) },
        }),
      );
      onCreated(res.name, res.token, res.scope);
      setName("");
      setDays("");
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Card title="Create token">
      <form onSubmit={(e) => void submit(e)} className="flex flex-col gap-3">
        <div className="grid grid-cols-1 gap-3 min-[1280px]:grid-cols-[1fr_160px]">
          <Field label="Name" required>
            <input className={inputClass} value={name} onChange={(e) => setName(e.target.value)} placeholder="e.g. Phone" />
          </Field>
          <Field label="Expires in (days)" hint="Empty: never" error={daysValid ? undefined : "Whole days, at least 1"}>
            <input className={inputCls("font-mono")} inputMode="numeric" value={days} onChange={(e) => setDays(e.target.value)} />
          </Field>
        </div>
        <fieldset className="flex flex-col gap-1.5">
          <legend className="mb-1 text-[13px] text-muted">Scope</legend>
          {SCOPES.map((s) => (
            <label
              key={s.id}
              className={`flex cursor-pointer items-start gap-2.5 rounded border px-3 py-2 text-[13px] ${
                scope === s.id ? "border-accent-blue bg-accent-blue/10" : "border-subtle hover:bg-hover"
              }`}
            >
              <input type="radio" name="scope" value={s.id} checked={scope === s.id} onChange={() => setScope(s.id)} className="mt-0.5 accent-[var(--accent-blue)]" />
              <span>
                <span className="text-bright">{s.label}</span>
                <span className="block text-xs text-muted">{s.description}</span>
              </span>
            </label>
          ))}
        </fieldset>
        {error !== null && <ErrorBanner error={error} />}
        <div>
          <Button type="submit" variant="primary" icon={Plus} busy={busy} disabled={!name.trim() || !daysValid}>
            Create token
          </Button>
        </div>
      </form>
    </Card>
  );
}

/** What the Android app reads from the pairing QR code; `null` when the server URL is not usable. */
function pairingUri(serverUrl: string, token: string): string | null {
  const url = serverUrl.trim().replace(/\/+$/, "");
  if (!/^https?:\/\/[^/\s]+/i.test(url)) return null;
  return `caviar://pair?url=${encodeURIComponent(url)}&token=${encodeURIComponent(token)}`;
}

function PairAndroidApp({ token, scope }: { token: string; scope: TokenScope }) {
  const [serverUrl, setServerUrl] = useState(() => window.location.origin.replace(/\/+$/, ""));
  const uri = pairingUri(serverUrl, token);
  return (
    <section className="flex flex-col gap-3 border-t border-subtle pt-3">
      <h3 className="flex items-center gap-2 text-[13px] font-medium text-bright">
        <Smartphone className="size-4 text-accent-blue" aria-hidden /> Pair Android app
      </h3>
      <Field
        label="Server URL"
        hint="Change this if your phone reaches Caviar via a different URL (e.g. Tailscale or LAN IP)."
        error={uri ? undefined : "Must start with http:// or https://"}
      >
        <input className={inputCls("font-mono text-[12px]")} inputMode="url" value={serverUrl} onChange={(e) => setServerUrl(e.target.value)} />
      </Field>
      {uri && (
        <div className="self-center rounded-lg bg-white p-2">
          <QrCodeSvg value={uri} size={184} ariaLabel="Mobile pairing QR code" />
        </div>
      )}
      {scope !== "full" && (
        <p className="text-xs text-muted">
          Tip: The Android app needs a Full-scope token to approve prompts, mark items read, and register push notifications.
        </p>
      )}
    </section>
  );
}

function CopyOnceModal({ name, token, scope, onClose }: { name: string; token: string; scope: TokenScope; onClose: () => void }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(token);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };
  return (
    <Modal
      title={
        <span className="flex items-center gap-2">
          <KeyRound className="size-4 text-accent-blue" aria-hidden /> Token “{name}” created
        </span>
      }
      onClose={onClose}
      footer={<Button variant="primary" onClick={onClose}>I have saved it</Button>}
    >
      <div className="flex flex-col gap-3">
        <p className="flex items-start gap-2 rounded border border-accent-amber/50 bg-accent-amber/10 p-2.5 text-[13px] text-accent-amber">
          <AlertTriangle className="mt-0.5 size-4 shrink-0" aria-hidden />
          Copy it now: it cannot be shown again. If it is lost, revoke it and create a new one.
        </p>
        <div className="flex gap-2">
          <input
            readOnly
            value={token}
            aria-label="New API token"
            onFocus={(e) => e.target.select()}
            className={inputCls("font-mono text-[12px]")}
          />
          <Button icon={copied ? Check : Copy} onClick={() => void copy()}>
            {copied ? "Copied" : "Copy"}
          </Button>
        </div>
        <p className="text-xs text-muted">
          Send it as <code className="font-mono">Authorization: Bearer &lt;token&gt;</code>.
        </p>
        <PairAndroidApp token={token} scope={scope} />
      </div>
    </Modal>
  );
}
