
import { useState, useEffect, useCallback, useMemo } from "react";
import { useNavigate } from "react-router-dom";
import { Header } from "@/components/layout/header";
import type { SortOption } from "@/components/layout/header";
import { FileGrid } from "@/components/drive/file-grid";
import { FileList } from "@/components/drive/file-list";
import { SelectionProvider, useSelection, useSelectionSnapshot } from "@/components/providers/selection-provider";
import { MobileActionsProvider, useMobileActions } from "@/components/providers/mobile-actions-provider";
import { useTheme } from "@/components/providers/theme-provider";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { useKeyboardShortcuts } from "@/hooks/use-keyboard-shortcuts";
import { sortItems } from "@/lib/sort";
import { cn } from "@/lib/utils";
import { deleteJson, getJson, patchJson } from "@/lib/api";
import { AnimatePresence, motion } from "framer-motion";
import { Trash2, X, CheckSquare, MoreHorizontal } from "lucide-react";

interface FileItem {
  id: string;
  name: string;
  mimeType: string;
  fileSize: bigint;
  isStarred: boolean;
  createdAt: string;
  _count?: {
    shares: number;
  };
}

interface FolderItem {
  id: string;
  name: string;
  createdAt: string;
  _count: {
    files: number;
    children: number;
    shares?: number;
  };
}

interface UserInfo {
  fullName: string | null;
  email: string;
  role: string;
  storageLimit: string;
  storageUsed: string;
}

function TrashContent() {
  const navigate = useNavigate();
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const { clearSelection, selectAllVisible } = useSelection();
  const { selected, count: selectedCount } = useSelectionSnapshot();
  const { getItemActions } = useMobileActions();
  const [showMore, setShowMore] = useState(false);
  const moreActions = selectedCount > 0 ? (getItemActions(selected[0].id)?.() ?? []) : [];
  const [viewMode, setViewMode] = useState<"grid" | "list">("grid");
  const [sortBy, setSortBy] = useState<SortOption>("name-asc");
  const [files, setFiles] = useState<FileItem[]>([]);
  const [folders, setFolders] = useState<FolderItem[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [user, setUser] = useState<UserInfo | null>(null);
  const [showPermanentDeleteConfirm, setShowPermanentDeleteConfirm] = useState(false);
  const [showEmptyTrashConfirm, setShowEmptyTrashConfirm] = useState(false);

  const fetchUser = async () => {
    try {
      const data = await getJson<{ data: { user: UserInfo } }>("/api/auth/me");
      if (data) setUser(data.data.user);
    } catch {}
  };

  const fetchFiles = useCallback(async () => {
    try {
      const data = await getJson<{ data: { files: FileItem[]; folders: FolderItem[] } }>("/api/files/trash");
      if (data) {
        setFiles(data.data.files);
        setFolders(data.data.folders);
      }
    } catch (error) {
      console.error("Failed to fetch trash items:", error);
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    fetchUser();
    fetchFiles();
  }, [fetchFiles]);

  const allItems = useMemo(
    () => [
      ...files.map((f) => ({ id: f.id, type: "file" as const })),
      ...folders.map((f) => ({ id: f.id, type: "folder" as const })),
    ],
    [files, folders]
  );

  const sortedFiles = useMemo(() => sortItems(files, sortBy, false), [files, sortBy]);
  const sortedFolders = useMemo(() => sortItems(folders, sortBy, false), [folders, sortBy]);

  // Ctrl+A select all, Escape deselect, Delete/Backspace → delete forever
  useKeyboardShortcuts({
    allItems,
    onDelete: () => setShowPermanentDeleteConfirm(true),
  });

  const handlePermanentDelete = useCallback(() => {
    if (selected.length === 0) return;
    setShowPermanentDeleteConfirm(true);
  }, [selected]);

  const doPermanentDelete = useCallback(async () => {
    try {
      const ids = selected.map((s) => s.id);
      // Perilaku lama dipertahankan: fetch mentah lama tidak memeriksa
      // success, jadi clear+refetch jalan meski server menolak —
      // refetch yang menjalankan kebenaran akhirnya.
      await patchJson("/api/files/trash", { ids, action: "delete" }).catch(() => undefined);
      clearSelection();
      fetchFiles();
    } catch (error) {
      console.error("Delete failed:", error);
    } finally {
      setShowPermanentDeleteConfirm(false);
    }
  }, [selected, clearSelection, fetchFiles]);

  // Desktop button: "Delete forever" when items selected, "Empty trash" otherwise.
  const handleDesktopButtonAction = useCallback(() => {
    if (selectedCount > 0) {
      setShowPermanentDeleteConfirm(true);
    } else {
      setShowEmptyTrashConfirm(true);
    }
  }, [selectedCount]);

  const handleEmptyTrash = useCallback(() => {
    setShowEmptyTrashConfirm(true);
  }, []);

  const doEmptyTrash = useCallback(async () => {
    try {
      // Sama seperti doPermanentDelete: perilaku lama (tanpa cek
      // success) dipertahankan — selalu refetch sesudahnya.
      await deleteJson("/api/files/trash").catch(() => undefined);
      fetchFiles();
    } catch (error) {
      console.error("Empty trash failed:", error);
    } finally {
      setShowEmptyTrashConfirm(false);
    }
  }, [fetchFiles]);

  return (
    <div className="flex flex-col h-full">
      <Header
        title="Trash"
        viewMode={viewMode}
        onViewModeChange={setViewMode}
        sortBy={sortBy}
        onSortChange={setSortBy}
        showActions={false}
        user={user}
      />

      <div
        className={cn(
          "flex-1 overflow-auto p-6 transition-all duration-200",
          (selectedCount > 0 || files.length > 0 || folders.length > 0) && "pb-32 md:pb-6"
        )}
        onClick={clearSelection}
      >
        {isLoading ? (
          <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-2">
            {Array.from({ length: 6 }).map((_, i) => (
              <div key={i} className={cn("p-3 rounded-lg border animate-pulse", isDark ? "bg-[#1A1A1A]/50 border-white/[0.04]/50" : "bg-slate-100 border-slate-200")}>
                <div className={cn("w-full aspect-square rounded-lg mb-2.5", isDark ? "bg-[#232323]/50" : "bg-slate-200")} />
                <div className={cn("h-4 rounded w-3/4 mb-1", isDark ? "bg-[#232323]/50" : "bg-slate-200")} />
              </div>
            ))}
          </div>
        ) : files.length === 0 && folders.length === 0 ? (
          <div className={cn("flex flex-col items-center justify-center h-full", isDark ? "text-zinc-400" : "text-zinc-500")}>
            <Trash2 className="w-24 h-24 mb-4 opacity-30" />
            <p className="text-lg font-medium">Trash is empty</p>
            <p className="text-sm mt-2">Deleted files and folders will appear here</p>
          </div>
        ) : viewMode === "grid" ? (
          <FileGrid files={sortedFiles} folders={sortedFolders} onRefresh={fetchFiles} selectionOnly onBulkDelete={handlePermanentDelete} onFolderOpen={(id) => navigate(`/drive/folder/${id}`)} />
        ) : (
          <FileList files={sortedFiles} folders={sortedFolders} onRefresh={fetchFiles} selectionOnly onBulkDelete={handlePermanentDelete} onFolderOpen={(id) => navigate(`/drive/folder/${id}`)} />
        )}
      </div>

      {/* Trash Action Bar (mobile only — floats above the bottom navbar) */}
      {selectedCount > 0 && (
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
                onClick={() => clearSelection()}
                title="Deselect"
                aria-label="Deselect"
                className={cn(
                  "flex items-center justify-center w-8 h-8 rounded-lg transition-colors shrink-0",
                  isDark ? "text-zinc-300 hover:bg-white/10" : "text-zinc-400 hover:bg-black/5"
                )}
              >
                <X className="w-4 h-4" />
              </button>
              <div className="min-w-0">
                <p className={cn("text-xs sm:text-sm font-semibold leading-tight truncate", isDark ? "text-white" : "text-slate-900")}>
                  {selectedCount} selected
                </p>
                <p className={cn("text-[10px] sm:text-xs leading-tight truncate", isDark ? "text-zinc-400" : "text-zinc-500")}>
                  {selectedCount > 1 && "Select all to bulk restore or delete"}
                </p>
              </div>
            </div>
            <div className="flex items-center gap-1 sm:gap-2 shrink-0">
              <button
                onClick={selectAllVisible}
                title="Select all"
                aria-label="Select all"
                className={cn(
                  "flex items-center justify-center w-8 h-8 rounded-lg transition-colors",
                  isDark ? "text-zinc-300 hover:bg-white/10" : "text-zinc-400 hover:bg-black/5"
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
                    isDark ? "text-zinc-300 hover:bg-white/10" : "text-zinc-400 hover:bg-black/5"
                  )}
                >
                  <MoreHorizontal className="w-4 h-4" />
                </button>
              )}
              <button
                onClick={handlePermanentDelete}
                title="Delete forever"
                aria-label="Delete forever"
                className="flex items-center justify-center w-8 h-8 rounded-lg bg-red-600 hover:bg-red-700 text-white transition-colors"
              >
                <Trash2 className="w-4 h-4" />
              </button>
            </div>
          </div>
        </div>
      )}

      {/* "⋯ More" bottom sheet — same actions as the desktop right-click menu */}
      <AnimatePresence>
        {showMore && (
          <>
            <motion.div
              key="trash-more-overlay"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.15 }}
              className="fixed inset-0 z-[60] md:hidden bg-black/50"
              data-modal-overlay="true"
              onClick={() => setShowMore(false)}
            />
            <motion.div
              key="trash-more-sheet"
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

      {/* Desktop button: always visible — "Delete forever" when items selected, "Empty trash" when nothing selected */}
      {!isLoading && (files.length > 0 || folders.length > 0) && (
        <div className="fixed right-4 z-40 hidden md:block top-20">
          <button
            onClick={handleDesktopButtonAction}
            className={cn(
              "flex items-center gap-1.5 px-3 py-1.5 text-sm rounded-xl border backdrop-blur-md transition-colors",
              selectedCount > 0
                ? isDark
                  ? "bg-red-600/20 border-red-500/40 text-red-300 hover:bg-red-600/30"
                  : "bg-red-100 border-red-300 text-red-700 hover:bg-red-200"
                : isDark
                ? "bg-red-500/10 border-red-500/30 text-red-400 hover:bg-red-500/20"
                : "bg-red-50 border-red-200 text-red-600 hover:bg-red-100"
            )}
          >
            <Trash2 className="w-4 h-4" />
            {selectedCount > 0 ? `Delete forever (${selectedCount})` : "Empty trash"}
          </button>
        </div>
      )}

      {/* Empty Trash button — mobile (hidden on desktop) */}
      {!isLoading && (files.length > 0 || folders.length > 0) && selectedCount === 0 && (
        <div className="fixed right-4 z-40 md:hidden bottom-[calc(4.5rem+env(safe-area-inset-bottom))]">
          <button
            onClick={handleEmptyTrash}
            className={cn(
              "flex items-center gap-1.5 px-3 py-1.5 text-sm rounded-xl border backdrop-blur-md transition-colors",
              isDark
                ? "bg-red-500/10 border-red-500/30 text-red-400 hover:bg-red-500/20"
                : "bg-red-50 border-red-200 text-red-600 hover:bg-red-100"
            )}
          >
            <Trash2 className="w-4 h-4" />
            Empty trash
          </button>
        </div>
      )}

      <ConfirmDialog
        open={showPermanentDeleteConfirm}
        title={`Permanently delete ${selectedCount} item(s)?`}
        description="This action cannot be undone. These files will be permanently removed from your storage."
        confirmLabel="Delete forever"
        onConfirm={doPermanentDelete}
        onCancel={() => setShowPermanentDeleteConfirm(false)}
      />

      <ConfirmDialog
        open={showEmptyTrashConfirm}
        title="Empty trash?"
        description="All items in trash will be permanently deleted. This cannot be undone."
        confirmLabel="Empty trash"
        onConfirm={doEmptyTrash}
        onCancel={() => setShowEmptyTrashConfirm(false)}
      />
    </div>
  );
}

export default function TrashPage() {
  return (
    <SelectionProvider>
      <MobileActionsProvider>
        <TrashContent />
      </MobileActionsProvider>
    </SelectionProvider>
  );
}
