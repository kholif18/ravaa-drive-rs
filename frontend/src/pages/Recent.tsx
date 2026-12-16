
import { useState, useEffect, useCallback, useMemo } from "react";
import { Header } from "@/components/layout/header";
import type { SortOption } from "@/components/layout/header";
import { FileGrid } from "@/components/drive/file-grid";
import { FileList } from "@/components/drive/file-list";
import { ActionBar } from "@/components/drive/action-bar";
import { ShareDialog } from "@/components/drive/share-dialog";
import { BulkMoveDialog } from "@/components/drive/bulk-move-dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { sortItems } from "@/lib/sort";
import { useTheme } from "@/components/providers/theme-provider";
import { SelectionProvider, useSelection, useSelectionSnapshot } from "@/components/providers/selection-provider";
import { MobileActionsProvider } from "@/components/providers/mobile-actions-provider";
import { useKeyboardShortcuts } from "@/hooks/use-keyboard-shortcuts";
import { cn } from "@/lib/utils";
import { Clock } from "lucide-react";

interface FileItem {
  id: string;
  name: string;
  mimeType: string;
  fileSize: bigint;
  isStarred: boolean;
  createdAt: string;
}

interface UserInfo {
  fullName: string | null;
  email: string;
  role: string;
  storageLimit: string;
  storageUsed: string;
}

export default function RecentPage() {
  return (
    <SelectionProvider>
      <MobileActionsProvider>
        <RecentContent />
      </MobileActionsProvider>
    </SelectionProvider>
  );
}

function RecentContent() {
  const { theme } = useTheme();
  const { clearSelection } = useSelection();
  const { selected, count: selectedCount } = useSelectionSnapshot();
  const [viewMode, setViewMode] = useState<"grid" | "list">("grid");
  const [sortBy, setSortBy] = useState<SortOption>("date-newest");
  const [files, setFiles] = useState<FileItem[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [user, setUser] = useState<UserInfo | null>(null);
  const [showBulkMove, setShowBulkMove] = useState(false);
  const [bulkMoveIds, setBulkMoveIds] = useState<string[]>([]);
  const [showShareDialog, setShowShareDialog] = useState(false);

  const isDark = theme === "dark";

  const fetchUser = useCallback(async () => {
    try {
      const res = await fetch("/api/auth/me");
      const data = await res.json();
      if (data.success) {
        setUser(data.data.user);
      }
    } catch {}
  }, []);

  const fetchFiles = useCallback(async () => {
    try {
      const response = await fetch("/api/files/recent");
      const data = await response.json();
      if (data.success) {
        setFiles(data.data.files);
      }
    } catch (error) {
      console.error("Failed to fetch recent files:", error);
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    Promise.all([fetchUser(), fetchFiles()]);
  }, [fetchUser, fetchFiles]);

  const sortedFiles = useMemo(() => sortItems(files, sortBy, false), [files, sortBy]);

  const allItems = useMemo(
    () => files.map((f) => ({ id: f.id, type: "file" as const })),
    [files]
  );

  const handleBulkDelete = useCallback(async (ids: string[]) => {
    try {
      const response = await fetch("/api/files/bulk-delete", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids }),
      });
      const data = await response.json();
      if (data.success) {
        fetchFiles();
      }
    } catch (error) {
      console.error("Failed to delete:", error);
    }
  }, [fetchFiles]);

  useKeyboardShortcuts({
    allItems,
    onDelete: handleBulkDelete,
    onRefresh: fetchFiles,
  });

  const handleBulkMove = useCallback((ids: string[]) => {
    setBulkMoveIds(ids);
    setShowBulkMove(true);
  }, []);


  const shareItems = useMemo(() => {
    const fileMap = new Map(files.map((f) => [f.id, f.name]));
    return selected
      .map((sel) => {
        if (sel.type !== "file") return null;
        const name = fileMap.get(sel.id);
        return name ? { type: "file" as const, id: sel.id, name } : null;
      })
      .filter((item): item is { type: "file"; id: string; name: string } => item !== null);
  }, [selected, files]);

  return (
    <div className="flex flex-col h-full">
      <Header
        title="Recent"
        viewMode={viewMode}
        onViewModeChange={setViewMode}
        showActions={false}
        sortBy={sortBy}
        onSortChange={setSortBy}
        user={user}
      />

      <div
        className={cn("flex-1 overflow-auto p-6 transition-all duration-200", selectedCount > 0 && "pb-28 md:pb-6")}
        onClick={clearSelection}
      >
        {isLoading ? (
          <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-2">
            {Array.from({ length: 12 }).map((_, i) => (
              <div
                key={i}
                className={cn(
                  "p-3 rounded-lg border animate-pulse",
                  isDark ? "bg-[#1A1A1A]/50 border-white/[0.04]/50" : "bg-slate-100 border-slate-200"
                )}
              >
                <div className={cn("w-full aspect-square rounded-lg mb-2.5", isDark ? "bg-[#232323]/50" : "bg-slate-200")} />
                <div className={cn("h-4 rounded w-3/4 mb-1", isDark ? "bg-[#232323]/50" : "bg-slate-200")} />
                <div className={cn("h-3 rounded w-1/2", isDark ? "bg-[#232323]/50" : "bg-slate-200")} />
              </div>
            ))}
          </div>
        ) : sortedFiles.length === 0 ? (
          <EmptyState
            icon={<Clock className="w-12 h-12" />}
            title="No recent files"
            description="Files you upload or modify will show up here"
          />
        ) : viewMode === "grid" ? (
          <FileGrid files={sortedFiles} folders={[]} onRefresh={fetchFiles} />
        ) : (
          <FileList files={sortedFiles} folders={[]} onRefresh={fetchFiles} />
        )}
      </div>

      <ActionBar
        onDelete={handleBulkDelete}
        onMove={handleBulkMove}
        onRefresh={fetchFiles}
      />

      {showBulkMove && (
        <BulkMoveDialog
          ids={bulkMoveIds}
          onClose={() => {
            setShowBulkMove(false);
            setBulkMoveIds([]);
            clearSelection();
          }}
          onComplete={() => {
            setShowBulkMove(false);
            setBulkMoveIds([]);
            clearSelection();
            fetchFiles();
          }}
        />
      )}

      {showShareDialog && shareItems.length > 0 && (
        <ShareDialog
          items={shareItems.map(({ id, type }) => ({ id, type }))}
          fileName={shareItems[0].name}
          onClose={() => {
            setShowShareDialog(false);
            clearSelection();
          }}
        />
      )}
    </div>
  );
}