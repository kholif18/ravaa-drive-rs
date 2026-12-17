import { Cloud } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";

/**
 * Small cloud chip marking an item as shared (by you or with you).
 * Parent is responsible for positioning (e.g. absolute top-2 left-2).
 */
export function SharedBadge({ className }: { className?: string }) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  return (
    <span
      title="Shared"
      aria-label="Shared"
      className={cn(
        "inline-flex items-center justify-center w-5 h-5 rounded-full border shadow-sm",
        isDark
          ? "bg-[#141414]/60 border-white/20 text-blue-300"
          : "bg-white/90 border-slate-300 text-blue-600",
        className
      )}
    >
      <Cloud className="w-3 h-3" />
    </span>
  );
}
