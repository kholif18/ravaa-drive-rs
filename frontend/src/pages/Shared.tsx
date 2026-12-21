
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
import { getJson, postJson } from "@/lib/api";
import { Share2 } from "lucide-react";

interface ShareInfo {
  permission?: string;
  sharedBy?: { fullName: string | null; email: string | null } | null;
  sharedWithGroupId?: string | null;
}

interface FileItem {
  id: string;
  name: string;
  mimeType: string;
  fileSize: bigint;
  isStarred: boolean;
  createdAt: string;
  share?: ShareInfo;
}

interface FolderItem {
  id: string;
  name: string;
  createdAt: string;
  _count: {
    files: number;
    children: number;
  };
  share?: ShareInfo;
}

interface UserInfo {
  fullName: string | null;
  email: string;
  role: string;
  storageLimit: string;
  storageUsed: string;
}

export default function SharedPage() {
  return (
    <SelectionProvider>
      <MobileActionsProvider>
        <SharedContent />
      </MobileActionsProvider>
    </SelectionProvider>
  );
}

function SharedContent() {
  const { theme } = useTheme();
  const { clearSelection } = useSelection();
  const { selected, count: selectedCount } = useSelectionSnapshot();
  const [viewMode, setViewMode] = useState<"grid" | "list">("grid");
  const [sortBy, setSortBy] = useState<SortOption>("name-asc");
  const [files, setFiles] = useState<FileItem[]>([]);
  const [folders, setFolders] = useState<FolderItem[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [user, setUser] = useState<UserInfo | null>(null);
  const [showBulkMove, setShowBulkMove] = useState(false);
  const [bulkMoveIds, setBulkMoveIds] = useState<string[]>([]);
  const [showShareDialog, setShowShareDialog] = useState(false);

  const isDark = theme === "dark";

  const fetchUser = useCallback(async () => {
    try {
      const data = await getJson<{ data: { user: UserInfo } }>("/api/auth/me");
      if (data) setUser(data.data.user);
    } catch {}
  }, []);

  const fetchFiles = useCallback(async () => {
    try {
      const data = await getJson<{ data: { files: FileItem[]; folders: FolderItem[] } }>(
        "/api/files/shared"
      );
      if (data) {
        setFiles(data.data.files || []);
        setFolders(data.data.folders || []);
      }
    } catch (error) {
      console.error("Failed to fetch shared files:", error);
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    Promise.all([fetchUser(), fetchFiles()]);
  }, [fetchUser, fetchFiles]);

  // Ringkasan pemberi share (dari enrichment backend): "Alice (2) · Bob (1…)"
  const sharers = useMemo(() => {
    const counts = new Map<string, { label: string; count: number }>();
    for (const item of [...files, ...folders]) {
      const s = item.share;
      if (!s?.sharedBy) continue;
      const who = s.sharedBy;
      const key = who.email || who.fullName || "unknown";
      const label = `${who.fullName || who.email || "Seseorang"}${s.sharedWithGroupId ? " (group)" : ""}`;
      const cur = counts.get(key);
      if (cur) cur.count += 1;
      else counts.set(key, { label, count: 1 });
    }
    return [...counts.values()];
  }, [files, folders]);

  const sortedFiles = useMemo(() => sortItems(files, sortBy, false), [files, sortBy]);
  const sortedFolders = useMemo(() => sortItems(folders, sortBy, true), [folders, sortBy]);

  const allItems = useMemo(() => {
    return [
      ...folders.map((f) => ({ id: f.id, type: "folder" as const })),
      ...files.map((f) => ({ id: f.id, type: "file" as const })),
    ];
  }, [folders, files]);

  // "Delete" on the shared page means "Remove from my shared list" — the
  // underlying files/folders belong to the sharer and must not be touched.
  const handleRemove = useCallback(async (_ids: string[]) => {
    if (selected.length === 0) return;
    try {
      const fileIds = selected.filter((s) => s.type === "file").map((s) => s.id);
      const folderIds = selected.filter((s) => s.type === "folder").map((s) => s.id);
      await postJson("/api/share/bulk-remove", { fileIds, folderIds });
      clearSelection();
      fetchFiles();
    } catch (error) {
      console.error("Failed to remove shared items:", error);
    }
  }, [selected, clearSelection, fetchFiles]);

  useKeyboardShortcuts({
    allItems,
    onDelete: handleRemove,
    onRefresh: fetchFiles,
  });

  const handleBulkMove = useCallback((ids: string[]) => {
    setBulkMoveIds(ids);
    setShowBulkMove(true);
  }, []);


  const shareItems = useMemo(() => {
    // Build O(1) lookup maps to avoid O(n*m) find() for each selected item.
    const fileMap = new Map(files.map((f) => [f.id, f.name]));
    const folderMap = new Map(folders.map((f) => [f.id, f.name]));
    return selected
      .map((sel) => {
        if (sel.type === "file") {
          const name = fileMap.get(sel.id);
          return name ? { type: "file" as const, id: sel.id, name } : null;
        }
        const name = folderMap.get(sel.id);
        return name ? { type: "folder" as const, id: sel.id, name } : null;
      })
      .filter((item): item is { type: "file" | "folder"; id: string; name: string } => item !== null);
  }, [selected, files, folders]);

  return (
    <div className="flex flex-col h-full">
      <Header
        title="Shared with me"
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
        {!isLoading && sharers.length > 0 && (
          <p className={cn("text-xs mb-4", isDark ? "text-zinc-500" : "text-slate-500")}>
            Shared by {sharers.map((s) => `${s.label} (${s.count})`).join(" · ")}
          </p>
        )}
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
        ) : sortedFolders.length === 0 && sortedFiles.length === 0 ? (
          <EmptyState
            icon={<Share2 className="w-12 h-12" />}
            title="No shared files"
            description="Files shared with you will appear here"
          />
        ) : viewMode === "grid" ? (
          <FileGrid files={sortedFiles} folders={sortedFolders} onRefresh={fetchFiles} />
        ) : (
          <FileList files={sortedFiles} folders={sortedFolders} onRefresh={fetchFiles} />
        )}
      </div>

      <ActionBar
        onDelete={handleRemove}
        onMove={handleBulkMove}
        onRefresh={fetchFiles}
        deleteLabel="Remove"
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