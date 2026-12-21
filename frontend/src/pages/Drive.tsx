
import { useState, useEffect, useCallback, useMemo } from "react";
import { Header } from "@/components/layout/header";
import type { SortOption } from "@/components/layout/header";
import { FileGrid } from "@/components/drive/file-grid";
import { FileList } from "@/components/drive/file-list";
import { CreateFolderModal } from "@/components/drive/create-folder-modal";
import { CreateTextFileModal } from "@/components/drive/create-text-file-modal";
import { CreateOfficeFileModal } from "@/components/drive/create-office-file-modal";
import type { OfficeTemplateKind } from "@/lib/office-templates";
import { ActionBar } from "@/components/drive/action-bar";
import { ShareDialog } from "@/components/drive/share-dialog";
import { BulkMoveDialog } from "@/components/drive/bulk-move-dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { MenuAt, ContextMenuItem } from "@/components/ui/context-menu";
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
import { HardDrive, Upload, FolderPlus, FileText, FileSpreadsheet, Presentation } from "lucide-react";

interface UserInfo {
  fullName: string | null;
  email: string;
  role: string;
  storageLimit: string;
  storageUsed: string;
}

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

function DriveContent() {
  const { theme } = useTheme();
  const { clearSelection } = useSelection();
  const { selected, count: selectedCount } = useSelectionSnapshot();
  const { addFiles, openFilePicker, openFolderPicker, setFolderTarget, registerRefresh } = useUpload();
  const [viewMode, setViewMode] = useState<"grid" | "list">("grid");
  const [sortBy, setSortBy] = useState<SortOption>("name-asc");
  const [files, setFiles] = useState<FileItem[]>([]);
  const [folders, setFolders] = useState<FolderItem[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [showCreateFolderModal, setShowCreateFolderModal] = useState(false);
  const [showCreateTextFileModal, setShowCreateTextFileModal] = useState(false);
  const [showCreateOfficeKind, setShowCreateOfficeKind] = useState<OfficeTemplateKind | null>(null);
  const [user, setUser] = useState<UserInfo | null>(null);
  const [isDraggingOver, setIsDraggingOver] = useState(false);
  const [showBulkMove, setShowBulkMove] = useState(false);
  const [bulkMoveIds, setBulkMoveIds] = useState<string[]>([]);
  const [showShareDialog, setShowShareDialog] = useState(false);
  const [contextMenu, setContextMenu] = useState<{ x: number; y: number } | null>(null);

  const isDark = theme === "dark";

  const fetchData = useCallback(async () => {
    try {
      const response = await fetch("/api/files?folderId=root");
      const data = await response.json();
      if (data.success) {
        setFiles(data.data.files);
        setFolders(data.data.folders);
      }
    } catch (error) {
      console.error("Failed to fetch files:", error);
    } finally {
      setIsLoading(false);
    }
  }, []);

  const fetchUser = useCallback(async () => {
    try {
      const res = await fetch("/api/auth/me");
      const data = await res.json();
      if (data.success) {
        setUser(data.data.user);
      }
    } catch {}
  }, []);

  useEffect(() => {
    Promise.all([fetchData(), fetchUser()]);
  }, [fetchData, fetchUser]);

  // Point the GLOBAL upload widget at My Drive root and wire the page
  // refresh. Widget itself is mounted once in the root layout — navigating
  // away keeps in-flight uploads running (background upload).
  useEffect(() => {
    setFolderTarget(null);
    registerRefresh(fetchData);
    return () => registerRefresh(null);
  }, [fetchData, setFolderTarget, registerRefresh]);

  // Restore scroll position after data loads (e.g. returning from preview).
  // Uses requestAnimationFrame to wait for the DOM to paint the content.
  useEffect(() => {
    if (isLoading) return;
    const key = "ravaa-drive-scroll:drive";
    const saved = sessionStorage.getItem(key);
    if (saved !== null) {
      sessionStorage.removeItem(key);
      requestAnimationFrame(() => {
        const el = document.querySelector(`[data-scroll-container="drive"]`);
        if (el) el.scrollTop = Number(saved);
      });
    }
  }, [isLoading]);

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
    if (isInternalItemDrag(e)) return; // handled by folder drop targets
    // Folder dari OS tidak muncul di dataTransfer.files — traversal entry
    // dulu (lib/drop) agar drop folder ikut ter-upload seperti folder picker.
    void collectDroppedFiles(e.dataTransfer).then((dropped) => {
      if (dropped.length === 0) return;
      const { files, isFolder } = toUploadFiles(dropped);
      addFiles(files, isFolder);
    });
  }, [addFiles]);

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
      const response = await fetch("/api/files/bulk-delete", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids }),
      });
      const data = await response.json();
      if (data.success) {
        fetchData();
      }
    } catch (error) {
      console.error("Failed to delete:", error);
    }
  }, [fetchData]);

  useKeyboardShortcuts({
    allItems,
    onDelete: handleBulkDelete,
    onRefresh: fetchData,
  });

  const handleBulkMove = useCallback((ids: string[]) => {
    setBulkMoveIds(ids);
    setShowBulkMove(true);
  }, []);


  const handleContextMenu = useCallback((e: React.MouseEvent) => {
    // Prevent default browser context menu
    e.preventDefault();
    // Open our custom menu at click coordinates
    setContextMenu({ x: e.clientX, y: e.clientY });
    // Clear any existing selection (right‑click in empty area should deselect)
    clearSelection();
  }, [clearSelection]);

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
      {isDraggingOver && (
        <div className="absolute inset-0 z-40 bg-blue-500/20 border-2 border-dashed border-blue-500 rounded-lg flex items-center justify-center">
          <div className="text-center">
            <div className="w-16 h-16 bg-blue-500/30 rounded-full flex items-center justify-center mx-auto mb-4">
              <svg className={cn("w-8 h-8", isDark ? "text-blue-400" : "text-blue-600")} fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M7 16a4 4 0 01-.88-7.903A5 5 0 1115.9 6L16 6a5 5 0 011 9.9M15 13l-3-3m0 0l-3 3m3-3v12" />
              </svg>
            </div>
            <p className={cn("text-lg font-medium", isDark ? "text-white" : "text-slate-900")}>Drop files to upload</p>
            <p className={cn("text-sm", isDark ? "text-blue-200" : "text-blue-700")}>Release to upload to My Drive</p>
          </div>
        </div>
      )}

      <Header
        title="My Drive"
        viewMode={viewMode}
        onViewModeChange={setViewMode}
        onUpload={handleUploadClick}
        onUploadFolder={handleUploadFolderClick}
        onCreateFolder={() => setShowCreateFolderModal(true)}
        onCreateTextFile={handleCreateTextFile}
        onCreateOfficeFile={setShowCreateOfficeKind}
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

      <div
        data-scroll-container="drive"
        className={cn("flex-1 overflow-auto p-6 transition-all duration-200", selectedCount > 0 && "pb-28 md:pb-6")}
        onClick={clearSelection}
        onContextMenu={handleContextMenu}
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
        ) : sortedFolders.length === 0 && sortedFiles.length === 0 ? (
          <EmptyState
            icon={<HardDrive className="w-12 h-12" />}
            title="Your drive is empty"
            description="Upload files or create a folder to get started"
            action={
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
            }
          />
        ) : viewMode === "grid" ? (
          <FileGrid files={sortedFiles} folders={sortedFolders} onRefresh={fetchData} scrollContainerKey="drive" />
        ) : (
          <FileList files={sortedFiles} folders={sortedFolders} onRefresh={fetchData} scrollContainerKey="drive" />
        )}
      </div>

      <ActionBar
        onDelete={handleBulkDelete}
        onMove={handleBulkMove}
        onRefresh={fetchData}
      />

      {showCreateFolderModal && (
        <CreateFolderModal
          folderId={null}
          onClose={() => setShowCreateFolderModal(false)}
          onComplete={handleCreateFolderComplete}
        />
      )}

      {showCreateTextFileModal && (
        <CreateTextFileModal
          folderId={null}
          onClose={() => setShowCreateTextFileModal(false)}
          onCreated={handleTextFileCreated}
        />
      )}

      {showCreateOfficeKind && (
        <CreateOfficeFileModal
          folderId={null}
          kind={showCreateOfficeKind}
          onClose={() => setShowCreateOfficeKind(null)}
          onCreated={handleOfficeFileCreated}
        />
      )}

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
            fetchData();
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

      {contextMenu && (
        <MenuAt
          x={contextMenu.x}
          y={contextMenu.y}
          onClose={() => setContextMenu(null)}
        >
          <ContextMenuItem onClick={() => {
            setShowCreateFolderModal(true);
            setContextMenu(null);
          }}>
            <FolderPlus className="w-4 h-4" />
            New Folder
          </ContextMenuItem>
          <ContextMenuItem onClick={() => {
            handleUploadClick();
            setContextMenu(null);
          }}>
            <Upload className="w-4 h-4" />
            Upload Files
          </ContextMenuItem>
          <ContextMenuItem onClick={() => {
            handleUploadFolderClick();
            setContextMenu(null);
          }}>
            <svg className="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M3 7v10a2 2 0 002 2h14a2 2 0 002-2V9a2 2 0 00-2-2h-6l-2-2H5a2 2 0 00-2 2z" />
            </svg>
            Upload Folder
          </ContextMenuItem>
          <div className={cn("my-1 border-t", theme === "dark" ? "border-white/[0.03]" : "border-slate-200")} />
          <ContextMenuItem onClick={() => {
            setShowCreateTextFileModal(true);
            setContextMenu(null);
          }}>
            <FileText className="w-4 h-4" />
            New Text File
          </ContextMenuItem>
          <div className={cn("my-1 border-t", theme === "dark" ? "border-white/[0.03]" : "border-slate-200")} />
          <ContextMenuItem onClick={() => {
            setShowCreateOfficeKind("word");
            setContextMenu(null);
          }}>
            <FileText className="w-4 h-4 text-blue-400" />
            New Word Document
          </ContextMenuItem>
          <ContextMenuItem onClick={() => {
            setShowCreateOfficeKind("spreadsheet");
            setContextMenu(null);
          }}>
            <FileSpreadsheet className="w-4 h-4 text-green-400" />
            New Spreadsheet
          </ContextMenuItem>
          <ContextMenuItem onClick={() => {
            setShowCreateOfficeKind("presentation");
            setContextMenu(null);
          }}>
            <Presentation className="w-4 h-4 text-orange-400" />
            New Presentation
          </ContextMenuItem>
        </MenuAt>
      )}
    </div>
  );
}

export default function DrivePage() {
  return (
    <SelectionProvider>
      <MobileActionsProvider>
        <DriveContent />
      </MobileActionsProvider>
    </SelectionProvider>
  );
}
