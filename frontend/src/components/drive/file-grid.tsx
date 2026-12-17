import { useState, useEffect, useRef, memo, useMemo, useCallback, lazy, Suspense } from "react";
import { useNavigate } from "react-router-dom";
import {
  Star,
  Trash2,
  Download,
  Share2,
  Pencil,
  FileText,
  History,
  Copy,
  FolderInput,
  Info,
  RotateCcw,
  PenLine,
} from "lucide-react";
import { cn, formatFileSize, isImageFile, isVideoFile, isPdfFile, isOfficeFile, isTextFile } from "@/lib/utils";
import { saveScrollPosition } from "@/lib/scroll-preserve";
import { useTheme } from "@/components/providers/theme-provider";
import { useSelection, useSelectedItem } from "@/components/providers/selection-provider";
import { useMobileActions } from "@/components/providers/mobile-actions-provider";
import { useAreaSelection } from "@/hooks/use-area-selection";
import { useLongPress } from "@/hooks/use-long-press";
import { useDropTarget, RAVAA_DRAG_MIME, moveItemsToFolder } from "@/hooks/use-item-drag";
import { KoraFolderIcon, KoraFileIcon, getKoraFileAccent } from "./kora-icon";
import { VideoThumb } from "./video-thumb";
import { SharedBadge } from "./shared-badge";
import { ItemCardMenu, type CardMenuAction } from "./item-card-menu";
import { bulkDownload } from "./bulk-download";

// Lazy-load heavy dialog components — they only mount when opened, so
// keeping them out of the main bundle cuts initial JS by ~100-200 KB.
const ShareDialog = lazy(() => import("./share-dialog").then((m) => ({ default: m.ShareDialog })));
const MoveDialog = lazy(() => import("./move-dialog").then((m) => ({ default: m.MoveDialog })));
const BulkMoveDialog = lazy(() => import("./bulk-move-dialog").then((m) => ({ default: m.BulkMoveDialog })));
const DetailsPanel = lazy(() => import("./details-panel").then((m) => ({ default: m.DetailsPanel })));
const VersionsDialog = lazy(() => import("./versions-dialog").then((m) => ({ default: m.VersionsDialog })));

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

interface FileGridProps {
  files: FileItem[];
  folders: FolderItem[];
  onRefresh: () => void;
  /** Selection-only mode (trash): clicks/taps never navigate, only select. */
  selectionOnly?: boolean;
  /** Trash context: clicking a folder opens its contents instead of selecting. */
  onFolderOpen?: (folderId: string) => void;
  /** Page-level bulk delete (e.g. permanent delete with confirm in trash).
      When omitted, cards fall back to the default bulk-delete API. */
  onBulkDelete?: (ids: string[]) => void;
  /** Key of the nearest [data-scroll-container] for scroll preservation. */
  scrollContainerKey?: string;
}

// Mobile view (< md breakpoint, same as the mobile action bar) has no
// Ctrl/Shift keys or marquee drag — taps open folders/files, long-press
// selects so multiple items can be picked one by one (Google Drive mobile
// style). Desktop (≥ md) keeps click-select / double-click-open behavior.
// Reactive hook — updates on viewport resize/orientation. Desktop branches
// are untouched when it returns false (≥768px). Initial value is `false`
// on both server and first client render to avoid hydration mismatch; the
// effect syncs to the real viewport right after mount (before any user
// interaction).
function useIsMobileView(): boolean {
  const [isMobile, setIsMobile] = useState<boolean>(false);
  useEffect(() => {
    const mql = window.matchMedia("(max-width: 767px)");
    const handler = (e: MediaQueryListEvent) => setIsMobile(e.matches);
    if (mql.addEventListener) mql.addEventListener("change", handler);
    else (mql as unknown as { addListener: (h: (e: MediaQueryListEvent) => void) => void }).addListener(handler);
    setIsMobile(mql.matches);
    return () => {
      if (mql.removeEventListener) mql.removeEventListener("change", handler);
      else (mql as unknown as { removeListener: (h: (e: MediaQueryListEvent) => void) => void }).removeListener(handler);
    };
  }, []);
  return isMobile;
}

const FileThumbnail = memo(function FileThumbnail({ file }: { file: FileItem }) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const isImage = isImageFile(file.name);
  const isVideo = isVideoFile(file.name);
  const isPdf = isPdfFile(file.name);

  const [thumbFailed, setThumbFailed] = useState(false);

  if (isImage && !thumbFailed) {
    return (
      <div className={cn("w-full aspect-square rounded-lg overflow-hidden", isDark ? "bg-[#232323]/50" : "bg-slate-200")}>
        <img
          src={`/api/files/${file.id}/thumb`}
          alt={file.name}
          width={480}
          height={480}
          loading="lazy"
          decoding="async"
          onError={() => setThumbFailed(true)}
          className="w-full h-full object-cover"
        />
      </div>
    );
  }

  // Fallback when the file is not an image OR its thumbnail failed to load
  // (e.g. corrupt source, unsupported codec) — Kora icon instead of broken img.
  if (isImage) {
    return (
      <div className={cn("w-full aspect-square rounded-lg overflow-hidden flex items-center justify-center", isDark ? "bg-[#232323]/50" : "bg-slate-200")}>
        <KoraFileIcon name={file.name} mimeType={file.mimeType} className="w-16 h-16" />
      </div>
    );
  }

  if (isVideo) {
    return <VideoThumb fileId={file.id} fileName={file.name} mimeType={file.mimeType} variant="card" />;
  }

  if (isPdf) {
    const accent = getKoraFileAccent(file.name, file.mimeType);
    return (
      <div
        className="w-full aspect-square rounded-lg overflow-hidden flex flex-col items-center justify-center gap-2"
        style={{ backgroundColor: accent.bg }}
      >
        <FileText className="w-12 h-12" style={{ color: accent.text }} />
        <span className="text-[10px] font-medium uppercase" style={{ color: accent.text }}>
          PDF
        </span>
      </div>
    );
  }

  // Everything else (docx, md, txt, xlsx, ...): a large Kora icon fills the
  // card area, with the extension label under it — same behavior as PDF.
  const extension = file.name.includes(".")
    ? file.name.split(".").pop()!.toUpperCase().slice(0, 6)
    : "";
  const accent = getKoraFileAccent(file.name, file.mimeType);

  return (
    <div
      className="w-full aspect-square rounded-lg overflow-hidden flex flex-col items-center justify-center gap-2"
      style={{ backgroundColor: accent.bg }}
    >
      <KoraFileIcon name={file.name} mimeType={file.mimeType} className="w-16 h-16" />
      {extension && (
        <span className="text-[10px] font-medium uppercase" style={{ color: accent.text }}>
          {extension}
        </span>
      )}
    </div>
  );
});

const FolderCard = memo(function FolderCard({
  folder,
  onRefresh,
  selectionOnly = false,
  onBulkDelete,
  onFolderOpen,
}: {
  folder: FolderItem;
  onRefresh: () => void;
  selectionOnly?: boolean;
  onBulkDelete?: (ids: string[]) => void;
  onFolderOpen?: (folderId: string) => void;
}) {
  const navigate = useNavigate();
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const { select, clearSelection, getSelectedItems, getSelectedCount } = useSelection();
  const { updateItemActions, removeItemActions } = useMobileActions();
  const selected = useSelectedItem(folder.id);
  const [shareItems, setShareItems] = useState<{ id: string; type: "file" | "folder" }[] | null>(null);
  const [isRenaming, setIsRenaming] = useState(false);
  const [newName, setNewName] = useState(folder.name);
  const [isDragging, setIsDragging] = useState(false);
  const [menuPos, setMenuPos] = useState<{ x: number; y: number } | null>(null);
  const [showBulkMove, setShowBulkMove] = useState(false);
  const [bulkMoveIds, setBulkMoveIds] = useState<string[]>([]);
  const isMobileView = useIsMobileView();

  // Optimistic rename: show new name instantly, reconcile with server in background.
  const [optimisticName, setOptimisticName] = useState(folder.name);
  useEffect(() => { setOptimisticName(folder.name); }, [folder.name]);

  // Single-item restore from trash — the trash API also restores the
  // trashed folder chain above this folder.
  const handleRestoreFolder = useCallback(async () => {
    try {
      await fetch("/api/files/trash", {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids: [folder.id], action: "restore" }),
      });
      onRefresh();
    } catch {}
  }, [folder.id, onRefresh]);

  // Mobile: long-press selects this item (Google Drive behavior) — the
  // bottom action bar appears with item actions. The release click is
  // swallowed via longPressedRef — see handleClick.
  const { handlers: longPressHandlers, longPressedRef } = useLongPress({
    onLongPress: () => {
      if (!selected) select(folder.id, "folder", { ctrlKey: true });
    },
    disabled: !isMobileView,
  });

  // Desktop: right-click selects an unselected item exclusively (Google
  // Drive behavior) and opens the menu at the cursor.
  const handleContextMenu = useCallback((e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    // Android long-press fires a native contextmenu with pointerType "touch" —
    // the per-item menu is now the mobile bottom bar's "⋯ More", so skip only
    // that. Real right-clicks (pointerType "mouse") keep the menu on desktop.
    if ((e.nativeEvent as PointerEvent).pointerType === "touch") return;
    if (!selected) select(folder.id, "folder");
    setMenuPos({ x: e.clientX, y: e.clientY });
  }, [folder.id, select, selected]);

  const handleRename = useCallback(async () => {
    if (newName.trim() && newName !== optimisticName) {
      setOptimisticName(newName.trim());
      setIsRenaming(false);
      try {
        const res = await fetch(`/api/folders/${folder.id}`, {
          method: "PATCH",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ name: newName.trim() }),
        });
        if (res.ok) onRefresh();
        else setOptimisticName(optimisticName);
      } catch {
        setOptimisticName(optimisticName);
      }
    } else {
      setIsRenaming(false);
    }
  }, [newName, optimisticName, folder.id, onRefresh]);

  const handleClick = useCallback((e: React.MouseEvent) => {
    e.stopPropagation();
    // Right-click also fires a click event — the context menu already
    // handled selection, so swallow it (button 2).
    if (e.button !== 0) return;
    // Swallow the click that fires on release right after a long-press
    if (longPressedRef.current) {
      longPressedRef.current = false;
      return;
    }
    if (e.ctrlKey || e.metaKey || e.shiftKey) {
      select(folder.id, "folder", { ctrlKey: e.ctrlKey || e.metaKey, shiftKey: e.shiftKey });
      return;
    }
    // ── Mobile selection mode ──────────────────────────────────────────
    // Once a long-press has entered selection mode (any item selected),
    // every subsequent short tap on mobile must toggle selection — never
    // navigate into a folder (Google Drive mobile behaviour). This check
    // is placed BEFORE the desktop double-click and the old mobile open
    // branch so it always wins when selection mode is active. Desktop
    // (isMobileView=false) falls through unchanged.
    if (isMobileView && getSelectedCount() > 0) {
      select(folder.id, "folder", { ctrlKey: true });
      return;
    }
    if (selectionOnly) {
      // Trash context with onFolderOpen: single click opens the folder's
      // contents (Google Drive lets you browse trashed folders). Without
      // it (plain trash page) taps & double-clicks toggle selection.
      // When mobile selection mode is active the early return above has
      // already handled the tap (toggle), so this branch is only reached
      // when no selection exists.
      if (onFolderOpen) {
        onFolderOpen(folder.id);
        return;
      }
      select(folder.id, "folder", { ctrlKey: isMobileView || e.detail === 2 });
      return;
    }
    if (e.detail === 2) {
      // Desktop double click - navigate to folder
      navigate(`/drive/folder/${folder.id}`);
      return;
    }
    if (isMobileView) {
      // Touch: not in selection mode — a single tap opens the folder.
      navigate(`/drive/folder/${folder.id}`);
      return;
    }
    // Desktop single click - select only this item
    select(folder.id, "folder");
  }, [folder.id, select, navigate, isMobileView, getSelectedCount, longPressedRef, selectionOnly, onFolderOpen]);

  // Drag & drop move (Google Drive style): dragging a selected folder
  // carries the whole selection, otherwise just this folder. Drop targets
  // are other folder cards and the breadcrumb.
  const handleDragStart = useCallback((e: React.DragEvent) => {
    e.stopPropagation();
    const items = getSelectedItems();
    const ids = items.length > 0 ? items.map((s) => s.id) : [folder.id];
    e.dataTransfer.setData(RAVAA_DRAG_MIME, JSON.stringify(ids));
    e.dataTransfer.effectAllowed = "move";
    setIsDragging(true);
  }, [folder.id, getSelectedItems]);

  const handleDragEnd = useCallback(() => {
    setIsDragging(false);
  }, []);

  const handleDropMove = useCallback(async (ids: string[]) => {
    // Never drop a folder into itself — nested cases are rejected by the API.
    if (ids.includes(folder.id)) return;
    const ok = await moveItemsToFolder(ids, folder.id);
    if (ok) {
      clearSelection();
      onRefresh();
    }
  }, [folder.id, clearSelection, onRefresh]);

  const { isDragOver, handleDragEnter, handleDragOver, handleDragLeave, handleDrop } =
    useDropTarget<HTMLDivElement>(handleDropMove, selectionOnly);

  // "Make a copy": duplicate this folder (with its whole subtree) next to it.
  const handleCopy = useCallback(async () => {
    try {
      const res = await fetch("/api/files/copy", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids: [{ id: folder.id, type: "folder" }] }),
      });
      if (res.ok) onRefresh();
    } catch {}
  }, [folder.id, onRefresh]);

  // Bulk: duplicate every selected item next to its original.
  const handleBulkCopy = useCallback(async () => {
    const ids = getSelectedItems().map((s) => ({ id: s.id, type: s.type }));
    try {
      const res = await fetch("/api/files/copy", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids }),
      });
      if (res.ok) {
        clearSelection();
        onRefresh();
      }
    } catch {}
  }, [getSelectedItems, clearSelection, onRefresh]);

  // Bulk: trash files / hard-delete folders (matches the ActionBar).
  const handleBulkDelete = useCallback(async () => {
    const ids = getSelectedItems().map((s) => s.id);
    if (onBulkDelete) {
      // Page-level handler (e.g. permanent delete with confirm in trash).
      onBulkDelete(ids);
      return;
    }
    try {
      await fetch("/api/files/bulk-delete", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids }),
      });
      clearSelection();
      onRefresh();
    } catch {}
  }, [getSelectedItems, onBulkDelete, clearSelection, onRefresh]);

  // Adaptive menu: bulk actions when this item is part of a multi-selection,
  // single-item actions otherwise. Built as a getter so the mobile ⋯ menu
  // can recompute it from the LIVE selection when opened.
  const buildMenuActions = (): CardMenuAction[] => {
    const selectedItems = getSelectedItems();
    const isBulk = selectedItems.length > 1 && selectedItems.some((s) => s.id === folder.id);
    if (isBulk) {
      return [
        {
          label: "Share",
          icon: <Share2 />,
          onClick: () => setShareItems(selectedItems.map((s) => ({ id: s.id, type: s.type }))),
        },
        {
          label: "Make a copy",
          icon: <Copy />,
          onClick: handleBulkCopy,
        },
        {
          label: "Download",
          icon: <Download />,
          onClick: () => bulkDownload(getSelectedItems().map((s) => s.id)),
        },
        {
          label: "Move",
          icon: <FolderInput />,
          onClick: () => {
            setBulkMoveIds(getSelectedItems().map((s) => s.id));
            setShowBulkMove(true);
          },
        },
        {
          label: "Delete",
          icon: <Trash2 />,
          variant: "danger",
          onClick: handleBulkDelete,
        },
      ];
    }
    // Trash: only Restore, Delete forever, Download are relevant.
    if (selectionOnly) {
      return [
        {
          label: "Restore",
          icon: <RotateCcw />,
          onClick: handleRestoreFolder,
        },
        {
          label: "Delete forever",
          icon: <Trash2 />,
          variant: "danger",
          onClick: handleBulkDelete,
        },
        {
          label: "Download",
          icon: <Download />,
          onClick: () => window.open(`/api/folders/${folder.id}/download`, "_blank"),
        },
      ];
    }
    return [
      { label: "Rename", icon: <Pencil />, onClick: () => setIsRenaming(true) },
      {
        label: "Share",
        icon: <Share2 />,
        onClick: () => setShareItems([{ id: folder.id, type: "folder" }]),
      },
      { label: "Make a copy", icon: <Copy />, onClick: handleCopy },
      {
        label: "Download",
        icon: <Download />,
        onClick: () => window.open(`/api/folders/${folder.id}/download`, "_blank"),
      },
      {
        label: "Delete",
        icon: <Trash2 />,
        variant: "danger" as const,
        onClick: handleBulkDelete,
      },
    ];
  };
  const menuActions = buildMenuActions();

  // Keep the mobile ⋯ menu in sync with this card's actions (ref write —
  // never triggers re-renders). The getter recomputes single/bulk from the
  // live selection when the ⋯ menu is opened.
  useEffect(() => {
    updateItemActions(folder.id, buildMenuActions);
    return () => removeItemActions(folder.id);
  });

  return (
    <>
      <div
        onClick={handleClick}
        onContextMenu={handleContextMenu}
        {...(isMobileView ? longPressHandlers : {})}
        draggable={!isMobileView && !selectionOnly && !isRenaming}
        onDragStart={handleDragStart}
        onDragEnd={handleDragEnd}
        onDragEnter={handleDragEnter}
        onDragOver={handleDragOver}
        onDragLeave={handleDragLeave}
        onDrop={handleDrop}
        className={cn(
          "group p-3 rounded-lg border transition-all duration-150 relative cursor-pointer select-none touch-manipulation [-webkit-touch-callout:none]",
          selected ? "ring-2 ring-blue-500" : "",
          isDragOver && "ring-2 ring-blue-500 bg-blue-500/10",
          isDragging && "opacity-50",
          isDark
            ? "bg-[#1A1A1A]/50 hover:bg-[#1A1A1A] border-white/[0.04]/50 hover:border-white/[0.04]"
            : "bg-white hover:bg-slate-50 border-slate-200 hover:border-slate-300"
        )}
        data-selectable-id={folder.id}
        data-selectable-type="folder"
      >
        <div className="flex flex-col items-center justify-center py-2 mb-1">
          <KoraFolderIcon className="w-12 h-12" />
        </div>
        {(folder._count.shares ?? 0) > 0 && (
          <SharedBadge className="absolute top-2 left-2" />
        )}
        {isRenaming ? (
          <input
            type="text"
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            onBlur={handleRename}
              onKeyDown={(e) => {
                if (e.key === "Enter") handleRename();
                if (e.key === "Escape") {
                  setNewName(optimisticName);
                  setIsRenaming(false);
                }
              }}
              autoFocus
              className={cn(
                "w-full text-sm border border-blue-500 rounded px-2 py-0.5 focus:outline-none",
                isDark ? "bg-[#232323] text-white" : "bg-white text-slate-900"
              )}
              onClick={(e) => e.stopPropagation()}
            />
          ) : (
            <h3
              className={cn(
                "text-sm font-medium truncate group-hover:text-blue-400 transition-colors text-center",
                isDark ? "text-white" : "text-slate-900"
            )}
          >
            {optimisticName}
          </h3>
        )}
        <p className={cn("text-xs mt-0.5 text-center", isDark ? "text-zinc-400" : "text-slate-500")}>
          {folder._count.files + folder._count.children} items
        </p>
      </div>
      {shareItems && (
        <Suspense fallback={null}>
          <ShareDialog
            items={shareItems}
            fileName={shareItems.length === 1 ? folder.name : undefined}
            onClose={() => setShareItems(null)}
          />
        </Suspense>
      )}
      {menuPos && (
        <ItemCardMenu
          x={menuPos.x}
          y={menuPos.y}
          actions={menuActions}
          onClose={() => setMenuPos(null)}
        />
      )}
      {showBulkMove && (
        <Suspense fallback={null}>
          <BulkMoveDialog
            ids={bulkMoveIds}
            onClose={() => {
              setShowBulkMove(false);
              setBulkMoveIds([]);
            }}
            onComplete={() => {
              setShowBulkMove(false);
              setBulkMoveIds([]);
              clearSelection();
              onRefresh();
            }}
          />
        </Suspense>
      )}
    </>
  );
});

const FileCard = memo(function FileCard({
  file,
  onRefresh,
  selectionOnly = false,
  onBulkDelete,
  scrollContainerKey,
}: {
  file: FileItem;
  onRefresh: () => void;
  selectionOnly?: boolean;
  onBulkDelete?: (ids: string[]) => void;
  scrollContainerKey?: string;
}) {
  const navigate = useNavigate();
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const { select, clearSelection, getSelectedItems, getSelectedCount } = useSelection();
  const { updateItemActions, removeItemActions } = useMobileActions();
  const selected = useSelectedItem(file.id);
  const [shareItems, setShareItems] = useState<{ id: string; type: "file" | "folder" }[] | null>(null);
  const [showMove, setShowMove] = useState(false);
  const [showBulkMove, setShowBulkMove] = useState(false);
  const [bulkMoveIds, setBulkMoveIds] = useState<string[]>([]);
  const [showDetails, setShowDetails] = useState(false);
  const [showVersions, setShowVersions] = useState(false);
  const [isRenaming, setIsRenaming] = useState(false);
  const [newName, setNewName] = useState(file.name);
  const [isDragging, setIsDragging] = useState(false);
  const [menuPos, setMenuPos] = useState<{ x: number; y: number } | null>(null);
  const isShared = (file._count?.shares ?? 0) > 0;
  const isMobileView = useIsMobileView();

  // Optimistic star: update UI instantly, reconcile with server in background.
  const [optimisticStarred, setOptimisticStarred] = useState(file.isStarred);
  useEffect(() => { setOptimisticStarred(file.isStarred); }, [file.isStarred]);

  // Optimistic rename: show new name instantly, reconcile with server in background.
  const [optimisticName, setOptimisticName] = useState(file.name);
  useEffect(() => { setOptimisticName(file.name); }, [file.name]);

  // Mobile: long-press selects this item (Google Drive behavior) — the
  // bottom action bar appears with item actions. The release click is
  // swallowed via longPressedRef — see handleClick.
  const { handlers: longPressHandlers, longPressedRef } = useLongPress({
    onLongPress: () => {
      if (!selected) select(file.id, "file", { ctrlKey: true });
    },
    disabled: !isMobileView,
  });

  // Desktop: right-click selects an unselected item exclusively (Google
  // Drive behavior) and opens the menu at the cursor.
  const handleContextMenu = useCallback((e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    // Android long-press fires a native contextmenu with pointerType "touch" —
    // the per-item menu is now the mobile bottom bar's "⋯ More", so skip only
    // that. Real right-clicks (pointerType "mouse") keep the menu on desktop.
    if ((e.nativeEvent as PointerEvent).pointerType === "touch") return;
    if (!selected) select(file.id, "file");
    setMenuPos({ x: e.clientX, y: e.clientY });
  }, [file.id, select, selected]);

  const handleRename = useCallback(async () => {
    if (newName.trim() && newName !== optimisticName) {
      setOptimisticName(newName.trim());
      setIsRenaming(false);
      try {
        const res = await fetch(`/api/files/${file.id}`, {
          method: "PATCH",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ name: newName.trim() }),
        });
        if (res.ok) onRefresh();
        else setOptimisticName(optimisticName);
      } catch {
        setOptimisticName(optimisticName);
      }
    } else {
      setIsRenaming(false);
    }
  }, [newName, optimisticName, file.id, onRefresh]);

  const handleStar = useCallback(async () => {
    const newStarred = !optimisticStarred;
    setOptimisticStarred(newStarred);
    try {
      const res = await fetch(`/api/files/${file.id}`, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ isStarred: newStarred }),
      });
      if (res.ok) onRefresh();
      else setOptimisticStarred(!newStarred);
    } catch {
      setOptimisticStarred(!newStarred);
    }
  }, [file.id, optimisticStarred, onRefresh]);

  // Move to trash immediately — no confirmation (recoverable from trash).
  const handleDelete = useCallback(async () => {
    await fetch(`/api/files/${file.id}`, {
      method: "PATCH",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ isTrashed: true }),
    });
    onRefresh();
  }, [file.id, onRefresh]);

  const handleDownload = useCallback(() => {
    window.open(`/api/files/${file.id}/download`, "_blank");
  }, [file.id]);

  // Trash only: restore a single file back to its original folder.
  const handleRestore = useCallback(async () => {
    await fetch("/api/files/trash", {
      method: "PATCH",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ ids: [file.id], action: "restore" }),
    });
    onRefresh();
  }, [file.id, onRefresh]);

  // "Make a copy": duplicate this file in the same folder (Google Drive style).
  const handleCopy = useCallback(async () => {
    try {
      const res = await fetch("/api/files/copy", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids: [{ id: file.id, type: "file" }] }),
      });
      if (res.ok) onRefresh();
    } catch {}
  }, [file.id, onRefresh]);

  // Bulk: duplicate every selected item next to its original.
  const handleBulkCopy = useCallback(async () => {
    const ids = getSelectedItems().map((s) => ({ id: s.id, type: s.type }));
    try {
      const res = await fetch("/api/files/copy", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids }),
      });
      if (res.ok) {
        clearSelection();
        onRefresh();
      }
    } catch {}
  }, [getSelectedItems, clearSelection, onRefresh]);

  // Bulk: trash files / hard-delete folders (matches the ActionBar).
  const handleBulkDelete = useCallback(async () => {
    const ids = getSelectedItems().map((s) => s.id);
    if (onBulkDelete) {
      // Page-level handler (e.g. permanent delete with confirm in trash).
      onBulkDelete(ids);
      return;
    }
    try {
      await fetch("/api/files/bulk-delete", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids }),
      });
      clearSelection();
      onRefresh();
    } catch {}
  }, [getSelectedItems, onBulkDelete, clearSelection, onRefresh]);

  // Trash only: bulk restore every selected file.
  const handleBulkRestore = useCallback(async () => {
    const ids = getSelectedItems().map((s) => s.id);
    await fetch("/api/files/trash", {
      method: "PATCH",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ ids, action: "restore" }),
    });
    clearSelection();
    onRefresh();
  }, [getSelectedItems, clearSelection, onRefresh]);

// Adaptive menu: bulk actions when this item is part of a multi-selection,
  // single-item actions otherwise. Built as a getter so the mobile ⋯ menu
  // can recompute it from the LIVE selection when opened.
  const buildMenuActions = (): CardMenuAction[] => {
    const selectedItems = getSelectedItems();
    const isBulk = selectedItems.length > 1 && selectedItems.some((s) => s.id === file.id);
    if (isBulk) {
      if (selectionOnly) {
        // Trash: only restore / permanent delete make sense in bulk.
        return [
          {
            label: "Restore",
            icon: <RotateCcw />,
            onClick: handleBulkRestore,
          },
          {
            label: "Delete forever",
            icon: <Trash2 />,
            variant: "danger",
            onClick: handleBulkDelete,
          },
        ];
      }
      return [
        {
          label: "Share",
          icon: <Share2 />,
          onClick: () => setShareItems(selectedItems.map((s) => ({ id: s.id, type: s.type }))),
        },
{
            label: "Make a copy",
            icon: <Copy />,
            onClick: handleBulkCopy,
          },
          {
            label: "Download",
            icon: <Download />,
            onClick: () => bulkDownload(getSelectedItems().map((s) => s.id)),
          },
          {
            label: "Move",
            icon: <FolderInput />,
            onClick: () => {
              setBulkMoveIds(getSelectedItems().map((s) => s.id));
              setShowBulkMove(true);
            },
          },
          {
            label: "Delete",
            icon: <Trash2 />,
            variant: "danger",
            onClick: handleBulkDelete,
          },
        ];
    }
    // Trash: only Restore, Delete forever, Details, Download are relevant.
    if (selectionOnly) {
      return [
        {
          label: "Restore",
          icon: <RotateCcw />,
          onClick: handleRestore,
        },
        {
          label: "Delete forever",
          icon: <Trash2 />,
          variant: "danger",
          onClick: handleBulkDelete,
        },
        { label: "Details", icon: <Info />, onClick: () => setShowDetails(true) },
        { label: "Download", icon: <Download />, onClick: handleDownload },
      ];
    }
    const single: CardMenuAction[] = [
      { label: "Rename", icon: <Pencil />, onClick: () => setIsRenaming(true) },
      {
        label: optimisticStarred ? "Unstar" : "Star",
        icon: <Star className={optimisticStarred ? "fill-yellow-400 text-yellow-400" : ""} />,
        onClick: handleStar,
      },
      ...(isOfficeFile(file.name) && !isTextFile(file.name)
        ? [
            {
              label: "Edit in Office",
              icon: <PenLine />,
              onClick: () => window.open(`/office/${file.id}`, "_blank", "noopener"),
            },
          ]
        : []),
      {
        label: "Share",
        icon: <Share2 />,
        onClick: () => setShareItems([{ id: file.id, type: "file" }]),
      },
      { label: "Make a copy", icon: <Copy />, onClick: handleCopy },
      {
        label: "Move",
        icon: <FolderInput />,
        onClick: () => setShowMove(true),
      },
      { label: "Details", icon: <Info />, onClick: () => setShowDetails(true) },
      { label: "Version history", icon: <History />, onClick: () => setShowVersions(true) },
      { label: "Download", icon: <Download />, onClick: handleDownload },
      {
        label: "Delete",
        icon: <Trash2 />,
        variant: "danger" as const,
        onClick: handleDelete,
      },
    ];
    return single;
  };
  const menuActions = buildMenuActions();

  // Keep the mobile ⋯ menu in sync with this card's actions (ref write —
  // never triggers re-renders). The getter recomputes single/bulk from the
  // live selection when the ⋯ menu is opened.
  useEffect(() => {
    updateItemActions(file.id, buildMenuActions);
    return () => removeItemActions(file.id);
  });

  const handleClick = useCallback((e: React.MouseEvent) => {
    e.stopPropagation();
    // Right-click also fires a click event — the context menu already
    // handled selection, so swallow it (button 2).
    if (e.button !== 0) return;
    // Swallow the click that fires on release right after a long-press
    if (longPressedRef.current) {
      longPressedRef.current = false;
      return;
    }
    if (e.ctrlKey || e.metaKey || e.shiftKey) {
      select(file.id, "file", { ctrlKey: e.ctrlKey || e.metaKey, shiftKey: e.shiftKey });
      return;
    }
    // ── Mobile selection mode ──────────────────────────────────────────
    // Once a long-press has entered selection mode (any item selected),
    // every subsequent short tap on mobile must toggle selection — never
    // open/preview (Google Drive mobile behaviour). Placed before the
    // desktop double-click and mobile open branches so selection always
    // wins. Desktop (isMobileView=false) falls through unchanged.
    if (isMobileView && getSelectedCount() > 0) {
      select(file.id, "file", { ctrlKey: true });
      return;
    }
    if (selectionOnly) {
      // Trash: never navigate — taps & double-clicks toggle selection
      select(file.id, "file", { ctrlKey: isMobileView || e.detail === 2 });
      return;
    }
    if (e.detail === 2) {
      // Desktop double click - office files open directly in Collabora (new tab),
      // everything else goes to the preview page (same tab).
      if (isOfficeFile(file.name) && !isTextFile(file.name)) {
        window.open(`/office/${file.id}`, "_blank", "noopener");
      } else {
        if (scrollContainerKey) saveScrollPosition(scrollContainerKey);
        navigate(`/preview/${file.id}`);
      }
      return;
    }
    if (isMobileView) {
      // Touch: not in selection mode — a single tap opens the file.
      if (isOfficeFile(file.name) && !isTextFile(file.name)) {
        window.open(`/office/${file.id}`, "_blank", "noopener");
      } else {
        if (scrollContainerKey) saveScrollPosition(scrollContainerKey);
        navigate(`/preview/${file.id}`);
      }
      return;
    }
    // Desktop single click - select only this item
    select(file.id, "file");
  }, [file.id, select, navigate, isMobileView, getSelectedCount, longPressedRef, selectionOnly, scrollContainerKey]);

  // Drag & drop move: dragging a selected file carries the whole selection
  // (Google Drive behavior), otherwise just this file. Drop targets are
  // folder cards and the breadcrumb.
  const handleDragStart = useCallback((e: React.DragEvent) => {
    e.stopPropagation();
    const items = getSelectedItems();
    const ids = items.length > 0 ? items.map((s) => s.id) : [file.id];
    e.dataTransfer.setData(RAVAA_DRAG_MIME, JSON.stringify(ids));
    e.dataTransfer.effectAllowed = "move";
    setIsDragging(true);
  }, [file.id, getSelectedItems]);

  const handleDragEnd = useCallback(() => {
    setIsDragging(false);
  }, []);

  return (
    <>
      <div
        onClick={handleClick}
        onContextMenu={handleContextMenu}
        {...(isMobileView ? longPressHandlers : {})}
        draggable={!isMobileView && !selectionOnly && !isRenaming}
        onDragStart={handleDragStart}
        onDragEnd={handleDragEnd}
        className={cn(
          "group p-3 rounded-lg border transition-all duration-150 relative cursor-pointer select-none touch-manipulation [-webkit-touch-callout:none]",
          selected ? "ring-2 ring-blue-500" : "",
          isDragging && "opacity-50",
          isDark
            ? "bg-[#1A1A1A]/50 hover:bg-[#1A1A1A] border-white/[0.04]/50 hover:border-white/[0.04]"
            : "bg-white hover:bg-slate-50 border-slate-200 hover:border-slate-300"
        )}
        data-selectable-id={file.id}
        data-selectable-type="file"
      >
        <div className="relative mb-2.5">
          <FileThumbnail file={file} />
          {isShared && <SharedBadge className="absolute top-1.5 left-1.5 z-10" />}
        </div>

        <div className="flex items-center gap-2">
          {isRenaming ? (
            <input
              type="text"
              value={newName}
              onChange={(e) => setNewName(e.target.value)}
              onBlur={handleRename}
              onKeyDown={(e) => {
                if (e.key === "Enter") handleRename();
                if (e.key === "Escape") {
                  setNewName(optimisticName);
                  setIsRenaming(false);
                }
              }}
              autoFocus
              className={cn(
                "flex-1 text-sm border border-blue-500 rounded px-2 py-0.5 focus:outline-none min-w-0",
                isDark ? "bg-[#232323] text-white" : "bg-white text-slate-900"
              )}
              onClick={(e) => e.stopPropagation()}
            />
          ) : (
            <h3
              className={cn(
                "text-sm font-medium truncate group-hover:text-blue-400 transition-colors",
                isDark ? "text-white" : "text-slate-900"
              )}
            >
              {optimisticName}
            </h3>
          )}
        </div>

        <p className={cn("text-xs mt-1", isDark ? "text-zinc-400" : "text-slate-500")}>
          {formatFileSize(Number(file.fileSize))}
        </p>
      </div>
      {shareItems && (
        <Suspense fallback={null}>
          <ShareDialog
            items={shareItems}
            fileName={shareItems.length === 1 ? file.name : undefined}
            onClose={() => setShareItems(null)}
          />
        </Suspense>
      )}
      {showMove && (
        <Suspense fallback={null}>
          <MoveDialog
            fileId={file.id}
            fileName={file.name}
            onClose={() => setShowMove(false)}
            onComplete={() => {
              setShowMove(false);
              onRefresh();
            }}
          />
        </Suspense>
      )}
      {showBulkMove && (
        <Suspense fallback={null}>
          <BulkMoveDialog
            ids={bulkMoveIds}
            onClose={() => {
              setShowBulkMove(false);
              setBulkMoveIds([]);
            }}
            onComplete={() => {
              setShowBulkMove(false);
              setBulkMoveIds([]);
              clearSelection();
              onRefresh();
            }}
          />
        </Suspense>
      )}
      {menuPos && (
        <ItemCardMenu
          x={menuPos.x}
          y={menuPos.y}
          actions={menuActions}
          onClose={() => setMenuPos(null)}
        />
      )}
      {showDetails && (
        <Suspense fallback={null}>
          <DetailsPanel
            file={{
              id: file.id,
              name: file.name,
              mimeType: file.mimeType,
              fileSize: file.fileSize,
              isStarred: optimisticStarred,
              createdAt: file.createdAt,
              updatedAt: file.createdAt,
              folderId: null,
              ownerId: "",
              _count: file._count,
            }}
            onClose={() => setShowDetails(false)}
          />
        </Suspense>
      )}
      {showVersions && (
        <Suspense fallback={null}>
          <VersionsDialog
            fileId={file.id}
            fileName={file.name}
            onClose={() => setShowVersions(false)}
            onChanged={onRefresh}
          />
        </Suspense>
      )}
    </>
  );
});

export const FileGrid = memo(function FileGrid({ files, folders, onRefresh, selectionOnly = false, onBulkDelete, onFolderOpen, scrollContainerKey }: FileGridProps) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const { setAllItems } = useSelection();
  const containerRef = useRef<HTMLDivElement>(null);

  const allItems = useMemo(() => {
    const items = [
      ...folders.map((f) => ({ id: f.id, type: "folder" as const })),
      ...files.map((f) => ({ id: f.id, type: "file" as const })),
    ];
    return items;
  }, [folders, files]);

  useEffect(() => {
    setAllItems(allItems);
  }, [allItems, setAllItems]);

  const { isDragging, rectEl } = useAreaSelection({
    containerRef,
  });

  return (
    <div
      ref={containerRef}
      className={cn("relative space-y-6", isDragging && "drag-selecting")}
    >
      {/* Selection rectangle — positioned imperatively via ref (no React
          re-renders while dragging) */}
      <div
        ref={rectEl}
        className="absolute z-30 border-2 border-blue-500 bg-blue-500/10 pointer-events-none"
        style={{ display: "none" }}
      />
      {folders.length > 0 && (
        <div>
          <div className="flex items-center gap-2 mb-2 px-1">
            <h2 className={cn("text-xs font-semibold uppercase tracking-wider", isDark ? "text-zinc-400" : "text-slate-500")}>
              Folders
            </h2>
          </div>
          <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-2">
            {folders.map((folder) => (
              <FolderCard key={folder.id} folder={folder} onRefresh={onRefresh} selectionOnly={selectionOnly} onBulkDelete={onBulkDelete} onFolderOpen={onFolderOpen} />
            ))}
          </div>
        </div>
      )}

      {files.length > 0 && (
        <div>
          <div className="flex items-center gap-2 mb-2 px-1">
            <h2 className={cn("text-xs font-semibold uppercase tracking-wider", isDark ? "text-zinc-400" : "text-slate-500")}>
              Files
            </h2>
          </div>
          <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-2">
            {files.map((file) => (
              <FileCard key={file.id} file={file} onRefresh={onRefresh} selectionOnly={selectionOnly} onBulkDelete={onBulkDelete} scrollContainerKey={scrollContainerKey} />
            ))}
          </div>
        </div>
      )}
    </div>
  );
});
