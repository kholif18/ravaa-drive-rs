//! State sesi global — menggantikan `getClientAuth` + `router.refresh` Next.

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";

export interface User {
  id: string;
  email: string;
  fullName: string | null;
  avatarPath: string | null;
  role: string;
  /** BigInt → string (sanitizeBigInt) */
  storageLimit?: string;
  storageUsed?: string;
}

export interface LoginResult {
  ok: boolean;
  error?: string;
  field?: string;
}

interface AuthContextValue {
  user: User | null;
  /** true selagi cek sesi awal berjalan (jangan redirect dulu) */
  loading: boolean;
  refresh: () => Promise<void>;
  login: (email: string, password: string) => Promise<LoginResult>;
  logout: () => Promise<void>;
}

const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const [user, setUser] = useState<User | null>(null);
  const [loading, setLoading] = useState(true);

  const refresh = useCallback(async () => {
    try {
      const res = await fetch("/api/auth/me");
      const data = await res.json();
      setUser(data.success ? (data.data.user as User) : null);
    } catch {
      setUser(null);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const login = useCallback(
    async (email: string, password: string): Promise<LoginResult> => {
      try {
        const res = await fetch("/api/auth/login", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ email: email.trim().toLowerCase(), password }),
        });
        const data = await res.json();
        if (!data.success) {
          return {
            ok: false,
            error: data.error ?? "Login failed",
            field: data.field,
          };
        }
        await refresh();
        return { ok: true };
      } catch {
        return { ok: false, error: "An error occurred. Please try again." };
      }
    },
    [refresh],
  );

  const logout = useCallback(async () => {
    try {
      await fetch("/api/auth/logout", { method: "POST" });
    } catch {
      // diabaikan — sesi tetap dibersihkan lokal
    }
    setUser(null);
  }, []);

  const value = useMemo(
    () => ({ user, loading, refresh, login, logout }),
    [user, loading, refresh, login, logout],
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthContextValue {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error("useAuth harus dipakai di dalam AuthProvider");
  return ctx;
}
