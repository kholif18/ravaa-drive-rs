import { Cloud } from "lucide-react";
import { cn } from "@/lib/utils";

/**
 * Small cloud chip marking an item as shared (by you or with you).
 * Parent is responsible for positioning (e.g. absolute top-2 left-2).
 */
export function SharedBadge({ className }: { className?: string }) {
  return (
    <span
      title="Shared"
      aria-label="Shared"
      className={cn(
        "inline-flex items-center justify-center w-5 h-5 rounded-full bg-[#141414]/60 border border-white/20 text-blue-300 shadow-sm",
        className
      )}
    >
      <Cloud className="w-3 h-3" />
    </span>
  );
}
