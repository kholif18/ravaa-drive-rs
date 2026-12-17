//! Mirror `app/maintenance/page.tsx` — halaman "Under Maintenance"
//! (tujuan redirect saat `maintenance_mode` + `maintenance_block_shares` = 1).

import { useTheme } from "@/components/providers/theme-provider";
import { cn } from "@/lib/utils";

export default function MaintenancePage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";

  return (
    <div
      className={cn(
        "min-h-screen flex flex-col items-center justify-center px-6",
        isDark ? "bg-[#0A0A0A] text-white" : "bg-gray-50 text-white"
      )}
    >
      <div className="max-w-md text-center">
        {/* Wrench icon */}
        <div
          className={cn(
            "mx-auto mb-6 w-20 h-20 rounded-full flex items-center justify-center",
            isDark ? "bg-[#1A1A1A]" : "bg-slate-100"
          )}
        >
          <svg
            xmlns="http://www.w3.org/2000/svg"
            width="40"
            height="40"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
            className={cn(isDark ? "text-zinc-400" : "text-zinc-500")}
          >
            <path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z" />
          </svg>
        </div>

        <h1 className="text-2xl font-bold mb-3 text-white">Under Maintenance</h1>

        <p className="text-sm leading-relaxed text-zinc-400">
          We&apos;re currently performing some maintenance. Please try again shortly.
        </p>
      </div>
    </div>
  );
}
