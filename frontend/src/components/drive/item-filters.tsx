import { Share2, Star } from "lucide-react";
import { useTheme } from "@/components/providers/theme-provider";
import { cn } from "@/lib/utils";

/**
 * Chip filter cepat "Shared only" / "Starred only" untuk header Drive
 * & Folder (slot `customRight` pada komponen Header). Murni visual —
 * pemfilteran dilakukan halaman pada array file/folder-nya.
 */
export function ItemFilterChips({
  sharedOnly,
  starredOnly,
  onSharedOnlyChange,
  onStarredOnlyChange,
}: {
  sharedOnly: boolean;
  starredOnly: boolean;
  onSharedOnlyChange: (v: boolean) => void;
  onStarredOnlyChange: (v: boolean) => void;
}) {
  const { theme } = useTheme();
  const isDark = theme === "dark";

  const chip = (active: boolean) =>
    cn(
      "h-[30px] inline-flex items-center gap-1.5 px-2.5 text-xs rounded-lg border transition-colors",
      active
        ? "bg-blue-500/20 text-blue-400 border-blue-500/30"
        : isDark
          ? "bg-[#1A1A1A]/80 text-zinc-300 border-white/[0.03]/50 hover:bg-[#232323]"
          : "bg-slate-100 text-slate-700 border-slate-200 hover:bg-slate-200"
    );

  return (
    <>
      <button
        type="button"
        aria-pressed={sharedOnly}
        title="Hanya yang dibagikan aktif"
        onClick={() => onSharedOnlyChange(!sharedOnly)}
        className={chip(sharedOnly)}
      >
        <Share2 className="w-3.5 h-3.5" />
        <span className="hidden sm:inline">Shared</span>
      </button>
      <button
        type="button"
        aria-pressed={starredOnly}
        title="Hanya yang berbintang"
        onClick={() => onStarredOnlyChange(!starredOnly)}
        className={chip(starredOnly)}
      >
        <Star className={cn("w-3.5 h-3.5", starredOnly && "fill-yellow-400 text-yellow-400")} />
        <span className="hidden sm:inline">Starred</span>
      </button>
    </>
  );
}
