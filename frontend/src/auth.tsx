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
import { ApiError, getJson, postJson, type ApiResponse } from "@/lib/api";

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
      // Skema respons /api/auth/me di OpenAPI masih `{}` (handler Value),
      // jadi bentuknya ditulis lokal di sini.
      interface MeResponse {
        success: boolean;
        data: { user: User };
      }
      const data = await getJson<MeResponse>("/api/auth/me");
      setUser(data ? data.data.user : null);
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
        await postJson<ApiResponse<"/api/auth/login", "post">>("/api/auth/login", {
          email: email.trim().toLowerCase(),
          password,
        });
        await refresh();
        return { ok: true };
      } catch (e) {
        if (e instanceof ApiError) {
          return { ok: false, error: e.message ?? "Login failed", field: e.field };
        }
        return { ok: false, error: "An error occurred. Please try again." };
      }
    },
    [refresh],
  );

  const logout = useCallback(async () => {
    try {
      await postJson("/api/auth/logout", {});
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
