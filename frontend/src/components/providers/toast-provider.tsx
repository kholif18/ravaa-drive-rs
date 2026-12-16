"use client";

import {
  createContext,
  useCallback,
  useContext,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { CheckCircle2, XCircle, X } from "lucide-react";
import { useTheme } from "@/components/providers/theme-provider";
import { cn } from "@/lib/utils";

type ToastType = "success" | "error";

interface Toast {
  id: number;
  type: ToastType;
  title: string;
  message?: string;
}

interface ToastContextType {
  toast: {
    success: (title: string, message?: string) => void;
    error: (title: string, message?: string) => void;
  };
}

const ToastContext = createContext<ToastContextType>({
  toast: { success: () => {}, error: () => {} },
});

const DURATION = 4000;
const MAX_STACK = 3;

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const idRef = useRef(0);
  const { theme } = useTheme();
  const isDark = theme === "dark";

  const dismiss = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const push = useCallback(
    (type: ToastType, title: string, message?: string) => {
      const id = ++idRef.current;
      setToasts((prev) => [...prev.slice(-(MAX_STACK - 1)), { id, type, title, message }]);
      setTimeout(() => dismiss(id), DURATION);
    },
    [dismiss]
  );

  const toast = {
    success: (title: string, message?: string) => push("success", title, message),
    error: (title: string, message?: string) => push("error", title, message),
  };

  return (
    <ToastContext.Provider value={{ toast }}>
      {children}
      {/* Mac-style notification stack — top right, frosted glass */}
      <div
        aria-live="polite"
        className="pointer-events-none fixed top-3 right-3 z-[100] flex w-[340px] max-w-[calc(100vw-1.5rem)] flex-col gap-2"
      >
        {toasts.map((t) => (
          <div
            key={t.id}
            className={cn(
              "toast-slide-in pointer-events-auto flex items-start gap-3 rounded-2xl border p-3.5 pr-2.5 shadow-2xl backdrop-blur-xl",
              isDark
                ? "border-white/10 bg-[#1c1c1e]/85 text-white shadow-black/50"
                : "border-black/[0.06] bg-white/85 text-slate-900 shadow-slate-900/10"
            )}
          >
            {t.type === "success" ? (
              <CheckCircle2 className="mt-0.5 h-5 w-5 shrink-0 text-green-500" />
            ) : (
              <XCircle className="mt-0.5 h-5 w-5 shrink-0 text-red-500" />
            )}
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-semibold leading-snug">{t.title}</p>
              {t.message && (
                <p
                  className={cn(
                    "mt-0.5 text-xs leading-snug",
                    isDark ? "text-zinc-400" : "text-slate-500"
                  )}
                >
                  {t.message}
                </p>
              )}
            </div>
            <button
              onClick={() => dismiss(t.id)}
              aria-label="Dismiss"
              className={cn(
                "rounded-full p-1 transition-colors",
                isDark
                  ? "text-zinc-500 hover:bg-white/10 hover:text-zinc-300"
                  : "text-slate-400 hover:bg-black/5 hover:text-slate-600"
              )}
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast() {
  return useContext(ToastContext);
}
