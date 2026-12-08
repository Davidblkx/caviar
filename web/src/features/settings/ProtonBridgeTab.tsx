import { useState, type FormEvent } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { LogIn, LogOut, RefreshCw, ShieldCheck } from "lucide-react";
import { api, call } from "../../api/client.ts";
import { Button, Card, ErrorBanner, Field, Spinner, inputClass, inputCls } from "../../components/ui.tsx";
import { useToast } from "../../components/Toast.tsx";

const STATUS_KEY = ["integrations", "proton", "status"];

function Badge({ ok, label }: { ok: boolean; label: string }) {
  return (
    <span
      className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[12px] ${
        ok ? "border-accent-green/50 text-accent-green" : "border-subtle text-muted"
      }`}
    >
      <span className={`size-1.5 rounded-full ${ok ? "bg-accent-green" : "bg-[var(--text-muted)]"}`} />
      {label}
    </span>
  );
}

/** Live Bridge status and the one-time login that the sidecar keeps, not Caviar. */
export default function ProtonBridgeTab() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const status = useQuery({
    queryKey: STATUS_KEY,
    queryFn: () => call(api.GET("/api/v1/integrations/proton/status")),
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const apply = async (send: () => Promise<unknown>, message: string) => {
    setBusy(true);
    setError(null);
    try {
      await send();
      toast({ kind: "success", message });
      return true;
    } catch (e) {
      setError(e);
      return false;
    } finally {
      setBusy(false);
      // Read the status back rather than trusting the response shape.
      await queryClient.invalidateQueries({ queryKey: STATUS_KEY });
    }
  };

  const s = status.data;
  return (
    <Card
      title="Bridge connection"
      actions={
        <Button size="sm" variant="ghost" icon={RefreshCw} busy={status.isFetching} onClick={() => void status.refetch()}>
          Refresh status
        </Button>
      }
      className="max-w-3xl"
    >
      {status.error ? (
        <ErrorBanner error={status.error} onRetry={() => void status.refetch()} />
      ) : !s ? (
        <Spinner />
      ) : (
        <div className="flex flex-col gap-4">
          <div className="flex flex-wrap items-center gap-2">
            <Badge ok={s.configured} label={s.configured ? "Configured" : "Not configured"} />
            <Badge ok={s.reachable} label={s.reachable ? "Reachable" : "Unreachable"} />
            <Badge ok={s.authenticated} label={s.authenticated ? "Authenticated" : "Not signed in"} />
            <Badge ok={s.imap_ready} label={s.imap_ready ? "IMAP ready" : "IMAP not ready"} />
            <span className="text-xs text-muted">mode {s.mode}</span>
          </div>
          {s.account && (
            <p className="text-[13px]">
              Signed in as <span className="font-mono text-bright">{s.account}</span>
            </p>
          )}
          {s.error && <ErrorBanner error={new Error(s.error)} />}
          {error !== null && <ErrorBanner error={error} />}
          {s.authenticated ? (
            <div>
              <Button
                variant="danger"
                icon={LogOut}
                busy={busy}
                onClick={() =>
                  window.confirm("Log the Bridge out of Proton? Mail nodes stop working until you sign in again.") &&
                  void apply(() => call(api.POST("/api/v1/integrations/proton/logout")), "Bridge logged out")
                }
              >
                Logout Bridge
              </Button>
            </div>
          ) : s.reachable ? (
            <LoginForm
              busy={busy}
              onLogin={(body) => apply(() => call(api.POST("/api/v1/integrations/proton/auth", { body })), "Bridge signed in")}
            />
          ) : (
            <p className="text-xs text-muted">Set the sidecar URL and token above, save, then refresh.</p>
          )}
        </div>
      )}
    </Card>
  );
}

interface Credentials {
  email: string;
  password: string;
  totp?: string;
  mailbox_password?: string;
}

function LoginForm({ busy, onLogin }: { busy: boolean; onLogin: (c: Credentials) => Promise<boolean> }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [totp, setTotp] = useState("");
  const [mailbox, setMailbox] = useState("");

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const ok = await onLogin({
      email: email.trim(),
      password,
      ...(totp.trim() ? { totp: totp.trim() } : {}),
      ...(mailbox ? { mailbox_password: mailbox } : {}),
    });
    // Credentials live only in this form: drop them whatever the outcome.
    setPassword("");
    setMailbox("");
    setTotp("");
    if (ok) setEmail("");
  };

  return (
    <form onSubmit={(e) => void submit(e)} className="flex flex-col gap-3 border-t border-subtle pt-4" autoComplete="off">
      <p className="flex items-start gap-2 text-xs text-muted">
        <ShieldCheck className="mt-px size-3.5 shrink-0 text-accent-green" aria-hidden />
        Your Proton credentials are passed once to the Bridge sidecar to sign in. Caviar never stores or logs them.
      </p>
      <div className="grid grid-cols-1 gap-3 min-[1280px]:grid-cols-2">
        <Field label="Proton email" required>
          <input className={inputClass} type="email" value={email} onChange={(e) => setEmail(e.target.value)} required autoComplete="off" />
        </Field>
        <Field label="Password" required>
          <input className={inputClass} type="password" value={password} onChange={(e) => setPassword(e.target.value)} required autoComplete="new-password" />
        </Field>
        <Field label="2FA code" hint="Only if two-factor authentication is on">
          <input className={inputCls("font-mono")} inputMode="numeric" value={totp} onChange={(e) => setTotp(e.target.value)} autoComplete="one-time-code" />
        </Field>
        <Field label="Mailbox password" hint="Only for two-password accounts">
          <input className={inputClass} type="password" value={mailbox} onChange={(e) => setMailbox(e.target.value)} autoComplete="new-password" />
        </Field>
      </div>
      <div>
        <Button type="submit" variant="primary" icon={LogIn} busy={busy} disabled={!email.trim() || !password}>
          Sign in Bridge
        </Button>
      </div>
    </form>
  );
}
