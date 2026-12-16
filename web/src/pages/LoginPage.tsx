import { type FormEvent, useState } from "react";
import { Navigate, useLocation, useNavigate } from "react-router-dom";
import { Loader2 } from "lucide-react";
import { useAuth } from "../features/auth/AuthContext.tsx";
import { ApiError, errorMessage } from "../api/client.ts";

function loginError(error: unknown): string {
  if (error instanceof ApiError) {
    if (error.status === 429) return "Too many attempts. Wait a minute before trying again.";
    if (error.status === 401) return "Wrong password.";
  }
  return errorMessage(error);
}

export default function LoginPage() {
  const { me, login } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const state = location.state as { from?: string } | null;
  const from = state?.from && state.from !== "/login" ? state.from : "/";

  if (me) return <Navigate to={from} replace />;

  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await login(password);
      navigate(from, { replace: true });
    } catch (e) {
      setError(loginError(e));
      setPassword("");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="flex h-full items-center justify-center bg-canvas">
      <form
        onSubmit={onSubmit}
        className="flex w-80 flex-col gap-4 rounded-md border border-subtle bg-surface p-6 shadow-lg"
      >
        <div className="flex items-center gap-2.5">
          <img src="/caviar-256.png" alt="" aria-hidden="true" className="size-7 shrink-0 rounded object-contain" />
          <h1 className="text-lg font-semibold text-bright">Caviar</h1>
        </div>
        <label className="flex flex-col gap-1.5 text-sm">
          <span className="text-muted">Password</span>
          <input
            type="password"
            autoComplete="current-password"
            autoFocus
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            aria-invalid={!!error}
            className="h-9 rounded border border-strong bg-canvas px-3 text-bright outline-none focus:border-accent-blue"
          />
        </label>
        {error && (
          <p role="alert" className="rounded border border-accent-red/40 bg-accent-red/10 px-3 py-2 text-sm text-accent-red">
            {error}
          </p>
        )}
        <button
          type="submit"
          disabled={!password || busy}
          className="flex h-9 items-center justify-center gap-2 rounded bg-accent-blue font-medium text-canvas transition-opacity hover:opacity-90 disabled:opacity-50"
        >
          {busy && <Loader2 className="size-4 animate-spin" aria-hidden />}
          Sign in
        </button>
      </form>
    </div>
  );
}
