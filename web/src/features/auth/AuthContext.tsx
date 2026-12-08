import { createContext, useCallback, useContext, useEffect, useMemo, type ReactNode } from "react";
import { useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { Navigate, Outlet, useLocation } from "react-router-dom";
import { api, call, setUnauthorizedHandler } from "../../api/client.ts";
import type { AuthMe } from "../../api/types.ts";
import { Spinner } from "../../components/ui.tsx";

const ME_KEY = ["auth", "me"] as const;

interface AuthValue {
  /** The signed-in principal, or `null` when signed out. */
  me: AuthMe | null;
  loading: boolean;
  login: (password: string) => Promise<void>;
  logout: () => Promise<void>;
}

const AuthContext = createContext<AuthValue | null>(null);

async function fetchMe(): Promise<AuthMe | null> {
  const { data, response } = await api.GET("/api/v1/auth/me");
  if (response.status === 401) return null;
  return call(Promise.resolve({ data, response }));
}

/** Signs the app out locally: everything cached belonged to the old session. */
function forgetSession(queryClient: QueryClient) {
  queryClient.removeQueries({ predicate: (q) => q.queryKey[0] !== "auth" });
  queryClient.setQueryData(ME_KEY, null);
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const queryClient = useQueryClient();
  const meQuery = useQuery({ queryKey: ME_KEY, queryFn: fetchMe, staleTime: Infinity, retry: 1 });

  useEffect(() => {
    setUnauthorizedHandler(() => forgetSession(queryClient));
    return () => setUnauthorizedHandler(null);
  }, [queryClient]);

  const login = useCallback(
    async (password: string) => {
      const me = await call(api.POST("/api/v1/auth/login", { body: { password } }));
      queryClient.setQueryData(ME_KEY, me);
    },
    [queryClient],
  );

  const logout = useCallback(async () => {
    try {
      await call(api.POST("/api/v1/auth/logout"));
    } finally {
      forgetSession(queryClient);
    }
  }, [queryClient]);

  const value = useMemo<AuthValue>(
    () => ({ me: meQuery.data ?? null, loading: meQuery.isPending, login, logout }),
    [meQuery.data, meQuery.isPending, login, logout],
  );
  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthValue {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error("useAuth must be used inside <AuthProvider>");
  return ctx;
}

/** Route guard: renders the protected routes, or sends the user to /login. */
export function RequireAuth() {
  const { me, loading } = useAuth();
  const location = useLocation();
  if (loading) {
    return (
      <div className="flex h-full items-center justify-center bg-canvas">
        <Spinner />
      </div>
    );
  }
  if (!me) {
    return <Navigate to="/login" replace state={{ from: `${location.pathname}${location.search}` }} />;
  }
  return <Outlet />;
}
