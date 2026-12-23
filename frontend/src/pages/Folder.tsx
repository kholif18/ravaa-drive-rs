
import { useState, useEffect, useCallback, useMemo } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { Header } from "@/components/layout/header";
import type { SortOption } from "@/components/layout/header";
import { FileGrid } from "@/components/drive/file-grid";
import { FileList } from "@/components/drive/file-list";
import { Breadcrumb } from "@/components/drive/breadcrumb";
import { CreateFolderModal } from "@/components/drive/create-folder-modal";
import { CreateTextFileModal } from "@/components/drive/create-text-file-modal";
import { CreateOfficeFileModal } from "@/components/drive/create-office-file-modal";
import type { OfficeTemplateKind } from "@/lib/office-templates";
import { ActionBar } from "@/components/drive/action-bar";
import { ShareDialog } from "@/components/drive/share-dialog";
import { BulkMoveDialog } from "@/components/drive/bulk-move-dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { sortItems } from "@/lib/sort";
import { ItemFilterChips } from "@/components/drive/item-filters";
import { collectDroppedFiles, toUploadFiles } from "@/lib/drop";
import { useTheme } from "@/components/providers/theme-provider";
import { SelectionProvider, useSelection, useSelectionSnapshot } from "@/components/providers/selection-provider";
import { MobileActionsProvider } from "@/components/providers/mobile-actions-provider";
import { useUpload } from "@/components/providers/upload-provider";
import { useKeyboardShortcuts } from "@/hooks/use-keyboard-shortcuts";
import { isInternalItemDrag } from "@/hooks/use-item-drag";
import { cn } from "@/lib/utils";
import { ApiError, getJson, patchJson, postJson } from "@/lib/api";
import { FolderOpen, Upload, FolderPlus, Trash2, RotateCcw } from "lucide-react";

interface FileItem {
  id: string;
  name: string;
  mimeType: string;
  fileSize: bigint;
  isStarred: boolean;
  createdAt: string;
  shared?: boolean;
  shareTypes?: string[];
  share?: { permission?: string } | null;
}

interface UserInfo {
  fullName: string | null;
  email: string;
  role: string;
  storageLimit: string;
  storageUsed: string;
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
  shared?: boolean;
  shareTypes?: string[];
  share?: { permission?: string } | null;
}

interface FolderInfo {
  id: string;
  name: string;
  isTrashed: boolean;
  parent: {
    id: string;
    name: string;
  } | null;
}

function FolderContent({ folderId }: { folderId: string }) {
  const navigate = useNavigate();
  const { theme } = useTheme();
  const { clearSelection } = useSelection();
  const { selected, count: selectedCount } = useSelectionSnapshot();
  const { addFiles, openFilePicker, openFolderPicker, setFolderTarget, registerRefresh } = useUpload();
  const [viewMode, setViewMode] = useState<"grid" | "list">("grid");
  const [sortBy, setSortBy] = useState<SortOption>("name-asc");
  const [files, setFiles] = useState<FileItem[]>([]);
  const [folders, setFolders] = useState<FolderItem[]>([]);
  const [folderInfo, setFolderInfo] = useState<FolderInfo | null>(null);
  const [permission, setPermission] = useState<"owner" | "edit" | "view">("owner");
  const [breadcrumbs, setBreadcrumbs] = useState<{ id: string | null; name: string }[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [showCreateFolderModal, setShowCreateFolderModal] = useState(false);
  const [showCreateTextFileModal, setShowCreateTextFileModal] = useState(false);
  const [showCreateOfficeKind, setShowCreateOfficeKind] = useState<OfficeTemplateKind | null>(null);
  const [user, setUser] = useState<UserInfo | null>(null);
  const [isDraggingOver, setIsDraggingOver] = useState(false);
  const [showBulkMove, setShowBulkMove] = useState(false);
  const [bulkMoveIds, setBulkMoveIds] = useState<string[]>([]);
  const [showShareDialog, setShowShareDialog] = useState(false);
  const [isTrashed, setIsTrashed] = useState(false);
  // Delete target for the confirmation dialog: the whole folder, or the
  // selected items inside a trashed folder.
  const [trashDeleteTarget, setTrashDeleteTarget] = useState<
    { kind: "folder" } | { kind: "selected"; ids: string[] } | null
  >(null);

  const isDark = theme === "dark";

  // "view"-only shares cannot upload or create anything inside; neither can
  // a trashed folder (browse-only, like Google Drive).
  const canUpload = !isTrashed && (permission === "owner" || permission === "edit");

  const fetchUser = useCallback(async () => {
    try {
      const data = await getJson<{ data: { user: UserInfo } }>("/api/auth/me");
      if (data) {
        setUser(data.data.user);
      }
    } catch {}
  }, []);

  const fetchData = useCallback(async () => {
    try {
      // Fetch folder info + files in parallel — cuts load time nearly in half.
      const [folderSettled, filesSettled] = await Promise.allSettled([
        getJson<{ data: { folder: any; permission?: "owner" | "edit" | "view" } }>(`/api/folders/${folderId}`),
        getJson<{ data: { files: FileItem[]; folders: FolderItem[] } }>(`/api/files?folderId=${folderId}`),
      ]);

      const folderData = folderSettled.status === "fulfilled" ? folderSettled.value : null;
      if (!folderData) {
        // Folder gone (e.g. permanently deleted from trash) → back to trash.
        // Gagal network (non-ApiError) tidak menavigasi — hanya dicatat,
        // sama seperti Promise.all lama yang menolak ke catch luar.
        if (folderSettled.status === "rejected" && !(folderSettled.reason instanceof ApiError)) {
          console.error("Failed to fetch data:", folderSettled.reason);
        } else {
          navigate("/drive/trash");
        }
        return;
      }
      if (folderData) {
        setFolderInfo(folderData.data.folder);
        setPermission(folderData.data.permission || "owner");
        setIsTrashed(folderData.data.folder.isTrashed ?? false);
        const crumbs: { id: string | null; name: string }[] = [];
        let current = folderData.data.folder;
        while (current) {
          crumbs.unshift({ id: current.id, name: current.name });
          current = current.parent;
        }
        setBreadcrumbs(crumbs);
      }

      if (filesSettled.status === "fulfilled") {
        const data = filesSettled.value;
        if (data) {
          setFiles(data.data.files);
          setFolders(data.data.folders);
        }
      } else if (!(filesSettled.reason instanceof ApiError)) {
        console.error("Failed to fetch data:", filesSettled.reason);
      }
    } catch (error) {
      console.error("Failed to fetch data:", error);
    } finally {
      setIsLoading(false);
    }
  }, [folderId, navigate]);

  useEffect(() => {
    Promise.all([fetchUser(), fetchData()]);
  }, [fetchUser, fetchData]);

  // Point the GLOBAL upload widget at this folder and wire the page refresh.
  // The widget is mounted once in the root layout — navigating away keeps
  // in-flight uploads running (background upload). Trashed folders are
  // browse-only, so no upload target.
  useEffect(() => {
    setFolderTarget(isTrashed ? null : folderId);
    registerRefresh(fetchData);
    return () => registerRefresh(null);
  }, [folderId, isTrashed, fetchData, setFolderTarget, registerRefresh]);

  // Restore scroll position after data loads (e.g. returning from preview).
  useEffect(() => {
    if (isLoading) return;
    const key = `ravaa-drive-scroll:folder-${folderId}`;
    const saved = sessionStorage.getItem(key);
    if (saved !== null) {
      sessionStorage.removeItem(key);
      requestAnimationFrame(() => {
        const el = document.querySelector(`[data-scroll-container="folder-${folderId}"]`);
        if (el) el.scrollTop = Number(saved);
      });
    }
  }, [isLoading, folderId]);

  const [sharedOnly, setSharedOnly] = useState(false);
  const [starredOnly, setStarredOnly] = useState(false);
  const sortedFiles = useMemo(() => {
    const filtered = files.filter(
      (f) =>
        (!sharedOnly || f.shared === true || !!f.share) &&
        (!starredOnly || f.isStarred)
    );
    return sortItems(filtered, sortBy, false);
  }, [files, sortBy, sharedOnly, starredOnly]);
  const sortedFolders = useMemo(
    () =>
      sortItems(
        sharedOnly ? folders.filter((f) => f.shared === true || !!f.share) : folders,
        sortBy,
        true
      ),
    [folders, sortBy, sharedOnly]
  );

  const handleDragOver = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    // Internal item drags (drag & drop move) must not show the upload overlay.
    if (isInternalItemDrag(e)) return;
    setIsDraggingOver(true);
  }, []);

  const handleDragLeave = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    if (isInternalItemDrag(e)) return;
    if (e.currentTarget === e.target) {
      setIsDraggingOver(false);
    }
  }, []);

  const handleDrop = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    setIsDraggingOver(false);
    if (isInternalItemDrag(e)) return; // handled by folder/breadcrumb drop targets
    if (!canUpload) return; // view-only share: drop does nothing
    // Folder dari OS tidak muncul di dataTransfer.files — traversal entry dulu.
    void collectDroppedFiles(e.dataTransfer).then((dropped) => {
      if (dropped.files.length === 0 && dropped.dirs.length === 0) return;
      const { files, isFolder, dirs } = toUploadFiles(dropped);
      addFiles(files, isFolder, dirs);
    });
  }, [canUpload, addFiles]);

  const handleUploadClick = useCallback(() => {
    openFilePicker();
  }, [openFilePicker]);

  const handleUploadFolderClick = useCallback(() => {
    openFolderPicker();
  }, [openFolderPicker]);

  const handleCreateFolderComplete = useCallback(() => {
    setShowCreateFolderModal(false);
    fetchData();
  }, [fetchData]);

  const handleCreateTextFile = useCallback(() => {
    setShowCreateTextFileModal(true);
  }, []);

  const handleTextFileCreated = useCallback((file: { id: string }) => {
    setShowCreateTextFileModal(false);
    window.location.href = `/preview/${file.id}`;
  }, []);

  const handleOfficeFileCreated = useCallback((file: { id: string }) => {
    setShowCreateOfficeKind(null);
    fetchData();
    // Open the Collabora editor for the new document in a new tab.
    window.open(`/office/${file.id}`, "_blank", "noopener");
  }, [fetchData]);

  const allItems = useMemo(() => {
    return [
      ...folders.map((f) => ({ id: f.id, type: "folder" as const })),
      ...files.map((f) => ({ id: f.id, type: "file" as const })),
    ];
  }, [folders, files]);

  const handleBulkDelete = useCallback(async (ids: string[]) => {
    try {
      await postJson("/api/files/bulk-delete", { ids });
      fetchData();
    } catch (error) {
      console.error("Failed to delete:", error);
    }
  }, [fetchData]);

  // Restore this trashed folder (and any trashed ancestors) from the banner.
  const handleRestoreFromTrash = useCallback(async () => {
    try {
      await patchJson("/api/files/trash", { ids: [folderId], action: "restore" }).catch(() => undefined);
      setIsTrashed(false);
      fetchData();
    } catch {}
  }, [folderId, fetchData]);

  const doPermanentDelete = useCallback(async () => {
    if (!trashDeleteTarget) return;
    try {
      const ids =
        trashDeleteTarget.kind === "folder" ? [folderId] : trashDeleteTarget.ids;
      await patchJson("/api/files/trash", { ids, action: "delete" }).catch(() => undefined);
      if (trashDeleteTarget.kind === "folder") {
        navigate("/drive/trash");
      } else {
        clearSelection();
        fetchData();
      }
    } catch {}
    setTrashDeleteTarget(null);
  }, [trashDeleteTarget, folderId, navigate, clearSelection, fetchData]);

  // Selection bulk-delete inside a trashed folder → confirm permanent delete.
  const handleTrashBulkDelete = useCallback((ids: string[]) => {
    setTrashDeleteTarget({ kind: "selected", ids });
  }, []);

  // ActionBar destructive button in trash mode (no selection confirm there).
  const handleTrashActionBarDelete = useCallback(async (ids: string[]) => {
    try {
      await patchJson("/api/files/trash", { ids, action: "delete" });
    } catch {}
  }, []);

  useKeyboardShortcuts({
    allItems,
    onDelete: handleBulkDelete,
    onRefresh: fetchData,
  });

  const handleBulkMove = useCallback((ids: string[]) => {
    setBulkMoveIds(ids);
    setShowBulkMove(true);
  }, []);


  // Drag & drop move target for the breadcrumb crumbs (folder cards handle
  // their own drops). Move via the shared bulk-move API, then reconcile.
  const handleDropMove = useCallback(async (ids: string[], targetFolderId: string | null) => {
    if (ids.length === 0) return;
    try {
      await postJson("/api/files/bulk-move", { ids, folderId: targetFolderId });
      clearSelection();
      fetchData();
    } catch (error) {
      console.error("Move failed:", error instanceof ApiError ? error.message : error);
    }
  }, [clearSelection, fetchData]);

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
    <div
      className="flex flex-col h-full relative"
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={handleDrop}
    >
      {/* Drag overlay */}
      {isDraggingOver && canUpload && (
        <div className="absolute inset-0 z-40 bg-blue-500/20 border-2 border-dashed border-blue-500 rounded-lg flex items-center justify-center">
          <div className="text-center">
            <div className="w-16 h-16 bg-blue-500/30 rounded-full flex items-center justify-center mx-auto mb-4">
              <svg className={cn("w-8 h-8", isDark ? "text-blue-400" : "text-blue-600")} fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M7 16a4 4 0 01-.88-7.903A5 5 0 1115.9 6L16 6a5 5 0 011 9.9M15 13l-3-3m0 0l-3 3m3-3v12" />
              </svg>
            </div>
            <p className={cn("text-lg font-medium", isDark ? "text-white" : "text-slate-900")}>Drop files to upload</p>
            <p className={cn("text-sm", isDark ? "text-blue-200" : "text-blue-700")}>Release to upload to this folder</p>
          </div>
        </div>
      )}

      <Header
        title={folderInfo?.name || "Folder"}
        viewMode={viewMode}
        onViewModeChange={setViewMode}
        onUpload={canUpload ? handleUploadClick : undefined}
        onUploadFolder={canUpload ? handleUploadFolderClick : undefined}
        onCreateFolder={canUpload ? () => setShowCreateFolderModal(true) : undefined}
        onCreateTextFile={canUpload ? handleCreateTextFile : undefined}
        onCreateOfficeFile={canUpload ? setShowCreateOfficeKind : undefined}
        sortBy={sortBy}
        onSortChange={setSortBy}
        user={user}
        customRight={
          <ItemFilterChips
            sharedOnly={sharedOnly}
            starredOnly={starredOnly}
            onSharedOnlyChange={setSharedOnly}
            onStarredOnlyChange={setStarredOnly}
          />
        }
      />

      {/* Breadcrumb — sticky biar tetap kelihatan pas scroll, aktif highlight */}
      <div className={cn("sticky top-0 z-20 -mx-6 pl-8 pr-6 py-4 border-b backdrop-blur-md", isDark ? "bg-[#0A0A0A]/80 border-white/[0.03]/50" : "bg-white/80 border-slate-200/60")}>
        <Breadcrumb items={breadcrumbs} onDropItems={handleDropMove} />
      </div>

      <div
        data-scroll-container={`folder-${folderId}`}
        className={cn("flex-1 overflow-auto p-6 pt-4 transition-all duration-200", selectedCount > 0 && "pb-28 md:pb-6")}
        onClick={clearSelection}
      >

        {isTrashed && (
          <div
            className={cn(
              "mb-6 flex flex-wrap items-center justify-between gap-3 px-4 py-3 rounded-lg border",
              isDark ? "bg-amber-500/10 border-amber-500/30" : "bg-amber-50 border-amber-300/60"
            )}
          >
            <div className="flex items-center gap-2.5">
              <Trash2 className={cn("w-4 h-4 shrink-0", isDark ? "text-amber-400" : "text-amber-600")} />
              <p className={cn("text-sm font-medium", isDark ? "text-amber-200" : "text-amber-800")}>
                This folder is in Trash — contents can only be restored or permanently deleted.
              </p>
            </div>
            <div className="flex items-center gap-2">
              <button
                onClick={handleRestoreFromTrash}
                className={cn(
                  "flex items-center gap-1.5 px-3 py-1.5 text-sm rounded-lg transition-colors",
                  isDark ? "bg-blue-600 hover:bg-blue-700 text-white" : "bg-blue-600 hover:bg-blue-700 text-white"
                )}
              >
                <RotateCcw className="w-3.5 h-3.5" />
                Restore
              </button>
              <button
                onClick={() => setTrashDeleteTarget({ kind: "folder" })}
                className="flex items-center gap-1.5 px-3 py-1.5 text-sm rounded-lg bg-red-600 hover:bg-red-700 text-white transition-colors"
              >
                <Trash2 className="w-3.5 h-3.5" />
                Delete forever
              </button>
            </div>
          </div>
        )}

        {isLoading ? (
          <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-2">
            {Array.from({ length: 12 }).map((_, i) => (
              <div key={i} className={cn("p-3 rounded-lg border animate-pulse", isDark ? "bg-[#1A1A1A]/50 border-white/[0.04]/50" : "bg-slate-100 border-slate-200")}>
                <div className={cn("w-full aspect-square rounded-lg mb-2.5", isDark ? "bg-[#232323]/50" : "bg-slate-200")} />
                <div className={cn("h-4 rounded w-3/4 mb-1", isDark ? "bg-[#232323]/50" : "bg-slate-200")} />
                <div className={cn("h-3 rounded w-1/2", isDark ? "bg-[#232323]/50" : "bg-slate-200")} />
              </div>
            ))}
          </div>
        ) : sortedFolders.length === 0 && sortedFiles.length === 0 ? (
          <EmptyState
            icon={<FolderOpen className="w-12 h-12" />}
            title="This folder is empty"
            description={canUpload ? "Upload files or create a subfolder to get started" : "Nothing has been shared into this folder yet"}
            action={
              canUpload ? (
                <div className="flex gap-2">
                  <button
                    onClick={handleUploadClick}
                    className="flex items-center gap-1.5 px-3 py-1.5 text-sm bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors"
                  >
                    <Upload className="w-3.5 h-3.5" />
                    Upload files
                  </button>
                  <button
                    onClick={() => setShowCreateFolderModal(true)}
                    className={cn(
                      "flex items-center gap-1.5 px-3 py-1.5 text-sm rounded-lg transition-colors border",
                      isDark ? "text-zinc-300 hover:bg-[#1A1A1A] border-white/[0.04]" : "text-zinc-400 hover:bg-slate-100 border-slate-200"
                    )}
                  >
                    <FolderPlus className="w-3.5 h-3.5" />
                    New folder
                  </button>
                </div>
              ) : undefined
            }
          />
        ) : viewMode === "grid" ? (
          <FileGrid
            files={sortedFiles}
            folders={sortedFolders}
            onRefresh={fetchData}
            selectionOnly={isTrashed}
            onBulkDelete={isTrashed ? handleTrashBulkDelete : undefined}
            onFolderOpen={isTrashed ? (id) => navigate(`/drive/folder/${id}`) : undefined}
            scrollContainerKey={`folder-${folderId}`}
          />
        ) : (
          <FileList
            files={sortedFiles}
            folders={sortedFolders}
            onRefresh={fetchData}
            selectionOnly={isTrashed}
            onBulkDelete={isTrashed ? handleTrashBulkDelete : undefined}
            onFolderOpen={isTrashed ? (id) => navigate(`/drive/folder/${id}`) : undefined}
            scrollContainerKey={`folder-${folderId}`}
          />
        )}
      </div>

      <ActionBar
        onDelete={isTrashed ? handleTrashActionBarDelete : handleBulkDelete}
        onMove={handleBulkMove}
        onRefresh={fetchData}
        trashMode={isTrashed}
      />

      <ConfirmDialog
        open={trashDeleteTarget !== null}
        title={trashDeleteTarget?.kind === "folder" ? "Delete this folder forever?" : `Permanently delete ${trashDeleteTarget?.ids.length ?? 0} item(s)?`}
        description="This action cannot be undone. The folder and all its contents will be permanently removed."
        confirmLabel="Delete forever"
        onConfirm={doPermanentDelete}
        onCancel={() => setTrashDeleteTarget(null)}
      />

      {showCreateFolderModal && (
        <CreateFolderModal folderId={folderId} onClose={() => setShowCreateFolderModal(false)} onComplete={handleCreateFolderComplete} />
      )}

      {showCreateTextFileModal && (
        <CreateTextFileModal
          folderId={folderId}
          onClose={() => setShowCreateTextFileModal(false)}
          onCreated={handleTextFileCreated}
        />
      )}

      {showCreateOfficeKind && (
        <CreateOfficeFileModal
          folderId={folderId}
          kind={showCreateOfficeKind}
          onClose={() => setShowCreateOfficeKind(null)}
          onCreated={handleOfficeFileCreated}
        />
      )}

      {showBulkMove && (
        <BulkMoveDialog
          ids={bulkMoveIds}
          onClose={() => { setShowBulkMove(false); setBulkMoveIds([]); clearSelection(); }}
          onComplete={() => { setShowBulkMove(false); setBulkMoveIds([]); clearSelection(); fetchData(); }}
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

// Bulk Move Dialog
export default function FolderPage() {
  const { folderId } = useParams();
  return (
    <SelectionProvider>
      <MobileActionsProvider>
        <FolderContent folderId={folderId ?? ""} />
      </MobileActionsProvider>
    </SelectionProvider>
  );
}
