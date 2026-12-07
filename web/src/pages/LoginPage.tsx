import { type FormEvent, useState } from "react";
import { Briefcase } from "lucide-react";

export default function LoginPage() {
  const [password, setPassword] = useState("");

  function onSubmit(event: FormEvent) {
    event.preventDefault();
    // Session login (POST /api/v1/auth/login) is wired in M3.1.
  }

  return (
    <div className="flex h-full items-center justify-center bg-canvas">
      <form
        onSubmit={onSubmit}
        className="flex w-80 flex-col gap-4 rounded-md border border-subtle bg-surface p-6 shadow-lg"
      >
        <div className="flex items-center gap-2">
          <Briefcase className="size-5 text-accent-blue" aria-hidden />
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
            className="h-9 rounded border border-strong bg-canvas px-3 text-bright outline-none focus:border-accent-blue"
          />
        </label>
        <button
          type="submit"
          disabled={!password}
          className="h-9 rounded bg-accent-blue font-medium text-canvas transition-opacity hover:opacity-90 disabled:opacity-50"
        >
          Sign in
        </button>
      </form>
    </div>
  );
}
