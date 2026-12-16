import { useState } from "react";
import { X, Trash2, FolderInput, CheckSquare, MoreHorizontal } from "lucide-react";
import { AnimatePresence, motion } from "framer-motion";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { useSelection, useSelectionSnapshot } from "@/components/providers/selection-provider";
import { useMobileActions } from "@/components/providers/mobile-actions-provider";
import type { CardMenuAction } from "./item-card-menu";

interface ActionBarProps {
  onDelete: (ids: string[]) => Promise<void>;
  onMove: (ids: string[]) => void;
  onRefresh: () => void;
  /** Label for the destructive button — "Delete" on owned items, "Remove" on shared items. */
  deleteLabel?: string;
  /** Trash context: hide Move, destructive = "Delete forever". */
  trashMode?: boolean;
}

/**
 * Mobile bottom action bar — Google Drive style. Long-press selects items;
 * this bar appears with: deselect (X), selected count, select all, move,
 * "⋯ More" (the SAME single/bulk actions as the desktop right-click menu),
 * and the destructive action.
 *
 * Desktop (md+) is untouched — it uses the per-card right-click menu.
 */
export function ActionBar({ onDelete, onMove, onRefresh, deleteLabel = "Delete", trashMode = false }: ActionBarProps) {
  const { theme } = useTheme();
  const { clearSelection, selectAllVisible, getSelectedItems } = useSelection();
  const { selected, count: selectedCount } = useSelectionSnapshot();
  const { getItemActions } = useMobileActions();
  const [isDeleting, setIsDeleting] = useState(false);
  const [showMore, setShowMore] = useState(false);
  const isDark = theme === "dark";

  if (selectedCount === 0) return null;

  // Move to trash immediately — no confirmation (recoverable from trash).
  const handleDelete = async () => {
    setIsDeleting(true);
    try {
      const ids = getSelectedItems().map((item) => item.id);
      await onDelete(ids);
      clearSelection();
      onRefresh();
    } finally {
      setIsDeleting(false);
    }
  };

  const handleMove = () => {
    const ids = getSelectedItems().map((item) => item.id);
    onMove(ids);
  };

  // The registered actions for any selected item auto-adapt: the getter
  // recomputes single actions when exactly one item is selected, bulk
  // actions for multi-selection (identical on every selected card, so the
  // first one is enough).
  const moreActions: CardMenuAction[] = selectedCount > 0 ? (getItemActions(selected[0].id)?.() ?? []) : [];

  const fileCount = selected.filter((item) => item.type === "file").length;
  const folderCount = selected.filter((item) => item.type === "folder").length;

  return (
    <>
      <div
        className={cn(
          "fixed z-40 rounded-2xl border backdrop-blur-md select-none md:hidden",
          "bottom-[calc(4.5rem+env(safe-area-inset-bottom))] left-3 right-3",
          isDark
            ? "bg-[#141414]/60 border-white/[0.04]/40 shadow-[0_8px_32px_rgba(0,0,0,0.4)]"
            : "bg-white/60 border-slate-200/60 shadow-[0_8px_32px_rgba(0,0,0,0.12)]"
        )}
      >
        <div className="flex items-center justify-between gap-2 px-2 sm:px-3 py-2">
          <div className="flex items-center gap-2 sm:gap-3 min-w-0">
            <button
              onClick={clearSelection}
              title="Deselect"
              aria-label="Deselect"
              className={cn(
                "flex items-center justify-center w-8 h-8 rounded-lg transition-colors shrink-0",
                isDark ? "text-zinc-300 hover:bg-[#1A1A1A] hover:text-white" : "text-zinc-400 hover:bg-slate-100 hover:text-white"
              )}
            >
              <X className="w-4 h-4" />
            </button>
            <div className="min-w-0">
              <p className={cn("text-xs sm:text-sm font-semibold leading-tight truncate", isDark ? "text-white" : "text-slate-900")}>
                {selectedCount} selected
              </p>
              <p className={cn("text-[10px] sm:text-xs leading-tight truncate", isDark ? "text-zinc-400" : "text-zinc-500")}>
                {fileCount > 0 && `${fileCount} file(s)`}
                {fileCount > 0 && folderCount > 0 && ", "}
                {folderCount > 0 && `${folderCount} folder(s)`}
              </p>
            </div>
          </div>

          <div className="flex items-center gap-1 sm:gap-2 shrink-0">
            {!trashMode && (
              <button
                onClick={handleMove}
                title="Move"
                aria-label="Move"
                className={cn(
                  "flex items-center justify-center w-8 h-8 rounded-lg transition-colors",
                  isDark ? "text-zinc-300 hover:bg-[#1A1A1A] hover:text-white" : "text-zinc-400 hover:bg-slate-100 hover:text-white"
                )}
              >
                <FolderInput className="w-4 h-4" />
              </button>
            )}
            <button
              onClick={selectAllVisible}
              title="Select all"
              aria-label="Select all"
              className={cn(
                "flex items-center justify-center w-8 h-8 rounded-lg transition-colors",
                isDark ? "text-zinc-300 hover:bg-[#1A1A1A] hover:text-white" : "text-zinc-400 hover:bg-slate-100 hover:text-white"
              )}
            >
              <CheckSquare className="w-4 h-4" />
            </button>
            {moreActions.length > 0 && (
              <button
                onClick={() => setShowMore(true)}
                title="More actions"
                aria-label="More actions"
                className={cn(
                  "flex items-center justify-center w-8 h-8 rounded-lg transition-colors",
                  isDark ? "text-zinc-300 hover:bg-[#1A1A1A] hover:text-white" : "text-zinc-400 hover:bg-slate-100 hover:text-white"
                )}
              >
                <MoreHorizontal className="w-4 h-4" />
              </button>
            )}
            <button
              onClick={handleDelete}
              disabled={isDeleting}
              title={trashMode ? "Delete forever" : deleteLabel}
              aria-label={trashMode ? "Delete forever" : deleteLabel}
              className={cn(
                "flex items-center justify-center w-8 h-8 rounded-lg transition-colors",
                isDeleting ? "opacity-50 cursor-not-allowed" : "bg-red-600 hover:bg-red-700 text-white"
              )}
            >
              <Trash2 className="w-4 h-4" />
            </button>
          </div>
        </div>
      </div>

      {/* "⋯ More" bottom sheet — same actions as the desktop right-click menu */}
      <AnimatePresence>
        {showMore && (
          <>
            <motion.div
              key="more-overlay"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.15 }}
              className="fixed inset-0 z-[60] md:hidden bg-black/50"
              data-modal-overlay="true"
              onClick={() => setShowMore(false)}
            />
            <motion.div
              key="more-sheet"
              initial={{ y: 24, opacity: 0 }}
              animate={{ y: 0, opacity: 1 }}
              exit={{ y: 24, opacity: 0 }}
              transition={{ type: "spring", damping: 28, stiffness: 350 }}
              className={cn(
                "fixed left-3 right-3 z-[70] md:hidden rounded-2xl border backdrop-blur-md",
                "bottom-[calc(4.5rem+env(safe-area-inset-bottom))]",
                isDark
                  ? "bg-[#141414]/95 border-white/[0.04]/50 shadow-[0_8px_32px_rgba(0,0,0,0.5)]"
                  : "bg-white/95 border-slate-200/70 shadow-[0_8px_32px_rgba(0,0,0,0.15)]"
              )}
              data-modal-overlay="true"
            >
              <div className="flex items-center justify-between px-4 pt-3 pb-1">
                <span className={cn("text-sm font-semibold", isDark ? "text-zinc-200" : "text-zinc-200")}>
                  {selectedCount === 1 ? "Actions" : `${selectedCount} items`}
                </span>
                <button
                  onClick={() => setShowMore(false)}
                  aria-label="Close actions"
                  className={cn(
                    "h-8 w-8 flex items-center justify-center rounded-lg transition-colors",
                    isDark ? "hover:bg-[#1A1A1A] text-zinc-400" : "hover:bg-slate-100 text-zinc-500"
                  )}
                >
                  <X className="w-4 h-4" />
                </button>
              </div>
              <div className="grid gap-0.5 px-2.5 pb-3 pt-1">
                {moreActions.map((action) => (
                  <button
                    key={action.label}
                    onClick={() => {
                      action.onClick();
                      setShowMore(false);
                    }}
                    className={cn(
                      "flex items-center gap-3 px-3 py-2.5 text-left text-sm rounded-xl transition-colors",
                      action.variant === "danger"
                        ? "text-red-400 hover:bg-red-500/10"
                        : isDark
                        ? "text-zinc-200 hover:bg-[#1A1A1A]"
                        : "text-zinc-300 hover:bg-slate-100"
                    )}
                  >
                    <span className="[&>svg]:w-4 [&>svg]:h-4 shrink-0">{action.icon}</span>
                    {action.label}
                  </button>
                ))}
              </div>
            </motion.div>
          </>
        )}
      </AnimatePresence>
    </>
  );
}