//! Form login — port dari components/auth/login-form.tsx (Next.js lama).
//! Perubahan: next/navigation → react-router, fetch diganti useAuth.login().

import { useCallback, useState } from "react";
import { Navigate, useNavigate, useSearchParams } from "react-router-dom";
import {
  AlertCircle,
  Eye,
  EyeOff,
  HardDrive,
  Loader2,
  Lock,
  Mail,
} from "lucide-react";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { useAuth } from "@/auth";

function getSafeRedirect(raw: string | null): string {
  if (!raw) return "/drive";
  if (
    !raw.startsWith("/") ||
    raw.startsWith("//") ||
    raw.includes(":") ||
    raw.includes("\\")
  ) {
    return "/drive";
  }
  try {
    const url = new URL(raw, "http://localhost");
    if (url.origin !== "http://localhost") return "/drive";
    return url.pathname + url.search + url.hash;
  } catch {
    return "/drive";
  }
}

export function LoginForm() {
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const rawFrom = searchParams.get("from");
  const from = getSafeRedirect(rawFrom);
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const { user, loading: authLoading, login } = useAuth();

  const appName = "Ravaa Drive";
  const appLogo = "/logo.svg";
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [isLoading, setIsLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [fieldError, setFieldError] = useState<{
    field?: string;
    message?: string;
  } | null>(null);

  const togglePassword = useCallback(() => setShowPassword((p) => !p), []);

  // Sudah sesi → langsung ke drive
  if (!authLoading && user) {
    return <Navigate to="/drive" replace />;
  }

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (isLoading) return;
    setIsLoading(true);
    setError(null);
    setFieldError(null);
    try {
      const result = await login(email, password);
      if (!result.ok) {
        if (result.field === "email" || result.field === "password") {
          setFieldError({ field: result.field, message: result.error });
        } else {
          setError(result.error || "Login failed");
        }
        return;
      }
      navigate(from, { replace: true });
    } catch {
      setError("An error occurred. Please try again.");
    } finally {
      setIsLoading(false);
    }
  };

  const inputBase = cn(
    "w-full rounded-xl border pl-11 pr-4 py-3 text-sm transition-all duration-200",
    "focus:outline-none focus:ring-2 focus:ring-blue-500/60 focus:border-blue-500",
    isDark
      ? "bg-[#141414]/60 border-white/[0.04]/60 text-white placeholder-zinc-500"
      : "bg-white border-slate-300 text-slate-900 placeholder-zinc-500",
  );

  return (
    <div
      className={cn(
        "w-full rounded-2xl sm:rounded-3xl border p-6 sm:p-8 shadow-xl backdrop-blur-md",
        isDark
          ? "bg-[#141414]/70 border-white/[0.04]/50 shadow-black/30"
          : "bg-white/80 border-slate-200/60 shadow-slate-200/60",
      )}
    >
      <div className="mb-6 flex flex-col items-center gap-3 lg:hidden">
        <div className="flex h-14 w-14 items-center justify-center overflow-hidden">
          {appLogo ? (
            <img src={appLogo} alt="Logo" className="w-full h-full object-contain" />
          ) : (
            <div className="flex h-14 w-14 items-center justify-center rounded-2xl bg-gradient-to-br from-blue-500 to-purple-600 shadow-lg shadow-blue-500/20">
              <HardDrive className="h-7 w-7 text-white" />
            </div>
          )}
        </div>
        <div className="text-center">
          <h1 className={cn("text-xl font-bold", isDark ? "text-white" : "text-slate-900")}>
            {appName}
          </h1>
          <p className={cn("text-sm mt-0.5", isDark ? "text-zinc-400" : "text-zinc-500")}>
            Masuk untuk mengelola file Anda
          </p>
        </div>
      </div>

      <div className="mb-6 hidden lg:block">
        <h1 className={cn("text-2xl font-bold", isDark ? "text-white" : "text-slate-900")}>
          Welcome back
        </h1>
        <p className={cn("text-sm mt-1", isDark ? "text-zinc-400" : "text-zinc-500")}>
          Sign in to access your files
        </p>
      </div>

      {error && (
        <div
          role="alert"
          className={cn(
            "mb-5 flex items-start gap-2.5 rounded-xl border p-3 text-sm",
            isDark
              ? "bg-red-500/10 border-red-500/30 text-red-300"
              : "bg-red-50 border-red-200 text-red-600",
          )}
        >
          <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
          <span>{error}</span>
        </div>
      )}

      <form onSubmit={handleSubmit} className="space-y-5" noValidate>
        <div>
          <label
            htmlFor="email"
            className={cn(
              "mb-1.5 block text-sm font-medium",
              isDark ? "text-zinc-200" : "text-zinc-300",
            )}
          >
            Email
          </label>
          <div className="relative">
            <Mail
              className={cn(
                "pointer-events-none absolute left-3.5 top-1/2 h-4 w-4 -translate-y-1/2",
                isDark ? "text-zinc-500" : "text-zinc-400",
              )}
            />
            <input
              id="email"
              type="email"
              value={email}
              onChange={(e) => {
                setEmail(e.target.value);
                if (fieldError?.field === "email") setFieldError(null);
              }}
              required
              autoComplete="email"
              autoFocus
              placeholder="you@example.com"
              className={cn(
                inputBase,
                isDark ? "bg-[#141414]/60" : "bg-white",
                fieldError?.field === "email" &&
                  "border-red-500 focus:border-red-500 focus:ring-red-500/50",
              )}
            />
          </div>
          {fieldError?.field === "email" && (
            <p className="mt-1.5 text-xs text-red-500">{fieldError.message}</p>
          )}
        </div>

        <div>
          <label
            htmlFor="password"
            className={cn(
              "mb-1.5 block text-sm font-medium",
              isDark ? "text-zinc-200" : "text-zinc-300",
            )}
          >
            Password
          </label>
          <div className="relative">
            <Lock
              className={cn(
                "pointer-events-none absolute left-3.5 top-1/2 h-4 w-4 -translate-y-1/2",
                isDark ? "text-zinc-500" : "text-zinc-400",
              )}
            />
            <input
              id="password"
              type={showPassword ? "text" : "password"}
              value={password}
              onChange={(e) => {
                setPassword(e.target.value);
                if (fieldError?.field === "password") setFieldError(null);
              }}
              required
              autoComplete="current-password"
              placeholder="••••••••"
              className={cn(
                inputBase,
                "pr-12",
                isDark ? "bg-[#141414]/60" : "bg-white",
                fieldError?.field === "password" &&
                  "border-red-500 focus:border-red-500 focus:ring-red-500/50",
              )}
            />
            <button
              type="button"
              onPointerDown={(e) => {
                e.preventDefault();
                togglePassword();
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  togglePassword();
                }
              }}
              aria-label={showPassword ? "Hide password" : "Show password"}
              className={cn(
                "absolute right-1.5 top-1/2 -translate-y-1/2 rounded-lg p-2 transition-colors touch-manipulation",
                isDark
                  ? "bg-[#202020] text-white hover:bg-[#303030] hover:text-white focus-visible:bg-[#303030] focus-visible:text-white"
                  : "bg-slate-100 text-slate-700 hover:bg-slate-200 hover:text-slate-950 focus-visible:bg-slate-200 focus-visible:text-slate-950",
                "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50",
              )}
            >
              {showPassword ? (
                <EyeOff className={cn("h-5 w-5 stroke-[2.25]", isDark ? "text-white" : "text-slate-700")} />
              ) : (
                <Eye className={cn("h-5 w-5 stroke-[2.25]", isDark ? "text-white" : "text-slate-700")} />
              )}
            </button>
          </div>
          {fieldError?.field === "password" && (
            <p className="mt-1.5 text-xs text-red-500">{fieldError.message}</p>
          )}
        </div>

        <button
          type="submit"
          disabled={isLoading}
          className={cn(
            "flex w-full items-center justify-center gap-2 rounded-xl px-4 py-3 text-sm font-semibold text-white",
            "bg-gradient-to-r from-blue-600 to-indigo-600 shadow-lg shadow-blue-600/25",
            "transition-all duration-200 active:scale-[0.98] hover:from-blue-500 hover:to-indigo-500",
            "disabled:opacity-60 disabled:cursor-not-allowed disabled:active:scale-100 touch-manipulation",
          )}
        >
          {isLoading ? (
            <>
              <Loader2 className="h-4 w-4 animate-spin" />
              Signing in...
            </>
          ) : (
            "Sign in"
          )}
        </button>
      </form>
    </div>
  );
}
