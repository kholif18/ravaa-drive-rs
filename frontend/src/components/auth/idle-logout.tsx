import { useState, useEffect, useRef, useCallback } from "react";
import { useNavigate } from "react-router-dom";
import { useAuth } from "@/auth";
import { cn } from "@/lib/utils";
import { postJson } from "@/lib/api";
import { useTheme } from "@/components/providers/theme-provider";
import { useUpload } from "@/components/providers/upload-provider";

/** Minutes of inactivity before the logout countdown starts. */
const IDLE_TIMEOUT_MINUTES = 30;
/** Seconds the countdown banner stays visible before logging out. */
const WARNING_SECONDS = 60;

/**
 * Auto-logout after a period of inactivity.
 *
 * Resets on any user activity (mouse, keyboard, scroll, touch). Once the user
 * has been idle for `IDLE_TIMEOUT_MINUTES`, a warning banner counts down for
 * `WARNING_SECONDS`; clicking "Stay logged in" (or any activity) cancels it.
 * When the countdown hits zero the session cookie is cleared via the logout
 * API and the user is sent to /login.
 */
export function IdleLogout() {
  const navigate = useNavigate();
  // Pengganti router.refresh() Next: paksa AuthProvider membaca ulang sesi
  // (cookie sudah dihapus server lewat /api/auth/logout).
  const { refresh } = useAuth();
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const { hasActiveUploads } = useUpload();

  const [remaining, setRemaining] = useState<number | null>(null);
  const lastActivityRef = useRef<number>(Date.now());
  const loggedOutRef = useRef(false);
  // Tracks whether we are inside the warning countdown without forcing a
  // re-subscription of the window listeners on every second tick.
  const countingDownRef = useRef(false);
  // Mirrors hasActiveUploads() into a ref so the 1s interval never needs to
  // re-subscribe when the upload state flips.
  const uploadActiveRef = useRef(false);
  useEffect(() => {
    uploadActiveRef.current = hasActiveUploads();
  }, [hasActiveUploads]);

  const resetTimer = useCallback(() => {
    lastActivityRef.current = Date.now();
    countingDownRef.current = false;
    setRemaining(null);
  }, []);

  useEffect(() => {
    const ACTIVITY_EVENTS: (keyof WindowEventMap)[] = [
      "mousedown",
      "mousemove",
      "keydown",
      "scroll",
      "touchstart",
      "wheel",
      "click",
    ];

    const onActivity = () => {
      lastActivityRef.current = Date.now();
      countingDownRef.current = false;
      setRemaining(null);
    };

    // Attach once — a window-level listener survives navigation (App Router
    // client-side transitions re-render children but this effect only re-runs
    // on unmount of the shell, which is per-layout, not per-page).
    ACTIVITY_EVENTS.forEach((event) =>
      window.addEventListener(event, onActivity, { passive: true })
    );

    const interval = setInterval(() => {
      // Background upload in progress: count it as activity so a long upload
      // never triggers the idle logout (the user may be away from the app).
      if (uploadActiveRef.current) {
        lastActivityRef.current = Date.now();
        countingDownRef.current = false;
        setRemaining(null);
        return;
      }

      const idleMs = Date.now() - lastActivityRef.current;
      const idleMinutes = idleMs / 1000 / 60;

      if (idleMinutes >= IDLE_TIMEOUT_MINUTES) {
        if (loggedOutRef.current) return;

        // Countdown mode: show remaining seconds until logout.
        const elapsedInWarning = (idleMs - IDLE_TIMEOUT_MINUTES * 60 * 1000) / 1000;
        const left = Math.max(0, WARNING_SECONDS - Math.floor(elapsedInWarning));
        countingDownRef.current = true;

        if (left <= 0) {
          loggedOutRef.current = true;
          (async () => {
            try {
              await postJson("/api/auth/logout", {}).catch(() => undefined);
            } finally {
              navigate("/login");
              void refresh();
            }
          })();
        } else {
          setRemaining(left);
        }
      } else if (countingDownRef.current) {
        // User resumed activity before the warning elapsed (e.g. the reset
        // raced the interval tick) — hide the banner.
        countingDownRef.current = false;
        setRemaining(null);
      }
    }, 1000);

    return () => {
      ACTIVITY_EVENTS.forEach((event) =>
        window.removeEventListener(event, onActivity)
      );
      clearInterval(interval);
    };
  }, [navigate, refresh]);

  if (remaining === null) return null;

  return (
    <div
      id="idle-logout-banner"
      role="alert"
      className={cn(
        "fixed bottom-4 left-1/2 -translate-x-1/2 z-[100] flex items-center gap-4",
        "px-4 py-3 rounded-xl shadow-2xl border",
        isDark
          ? "bg-[#1A1A1A] border-white/[0.04]/50 text-white"
          : "bg-white border-slate-300 text-slate-900"
      )}
    >
      <div className="text-sm">
        Logging out due to inactivity in{" "}
        <span className="font-semibold">{remaining}s</span>
      </div>
      <button
        onClick={resetTimer}
        className={cn(
          "px-3 py-1.5 text-xs font-medium rounded-lg transition-colors",
          "bg-blue-600 hover:bg-blue-700 text-white"
        )}
      >
        Stay logged in
      </button>
    </div>
  );
}