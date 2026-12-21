import { Cloud, Star } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";

/** Judul tooltip badge shared berdasarkan jenis share (`shareTypes` API). */
export function shareBadgeTitle(shareTypes?: string[]): string {
  if (shareTypes?.includes("link")) return "Shared via public link";
  if (shareTypes?.includes("group")) return "Shared with a group";
  if (shareTypes?.includes("user")) return "Shared with a user";
  return "Shared";
}

/**
 * Small cloud chip marking an item as shared (by you or with you).
 * Parent is responsible for positioning (e.g. absolute top-2 left-2).
 */
export function SharedBadge({
  className,
  title = "Shared",
}: {
  className?: string;
  title?: string;
}) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  return (
    <span
      title={title}
      aria-label={title}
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

/**
 * Small star chip marking a starred file — visible di kartu/baris,
 * bukan hanya di halaman Starred / menu konteks.
 * Parent is responsible for positioning.
 */
export function StarBadge({ className }: { className?: string }) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  return (
    <span
      title="Starred"
      aria-label="Starred"
      className={cn(
        "inline-flex items-center justify-center w-5 h-5 rounded-full border shadow-sm",
        isDark
          ? "bg-[#141414]/60 border-white/20"
          : "bg-white/90 border-slate-300",
        className
      )}
    >
      <Star className="w-3 h-3 fill-yellow-400 text-yellow-400" />
    </span>
  );
}
