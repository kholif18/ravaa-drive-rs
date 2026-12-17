import { useState, useEffect } from "react";
import { ChevronRight, Home, Loader2 } from "lucide-react";
import { KoraFolderIcon } from "./kora-icon";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { Modal, ModalHeader, ModalBody, ModalFooter } from "@/components/ui/modal";

interface FolderItem {
  id: string;
  name: string;
  parentId: string | null;
  _count: {
    files: number;
    children: number;
  };
}

interface BulkMoveDialogProps {
  ids: string[];
  onClose: () => void;
  onComplete: () => void;
}

export function BulkMoveDialog({ ids, onClose, onComplete }: BulkMoveDialogProps) {
  const [folders, setFolders] = useState<FolderItem[]>([]);
  const [currentFolderId, setCurrentFolderId] = useState<string | null>(null);
  const [breadcrumbs, setBreadcrumbs] = useState<{ id: string | null; name: string }[]>([
    { id: null, name: "My Drive" },
  ]);
  const [isMoving, setIsMoving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { theme } = useTheme();
  const isDark = theme === "dark";

  const fetchFolders = async (parentId: string | null) => {
    const params = new URLSearchParams();
    params.set("folderId", parentId || "root");

    try {
      const res = await fetch(`/api/files?${params}`);
      const data = await res.json();
      if (data.success) {
        const all: FolderItem[] = data.data.folders || [];
        const blocked = new Set(ids);
        setFolders(all.filter((f) => !blocked.has(f.id)));
      }
    } catch {}
  };

  useEffect(() => {
    fetchFolders(currentFolderId);
  }, [currentFolderId]);

  const navigateToFolder = (folderId: string, folderName: string) => {
    setCurrentFolderId(folderId);
    setBreadcrumbs((prev) => [...prev, { id: folderId, name: folderName }]);
    setError(null);
  };

  const navigateToBreadcrumb = (index: number) => {
    const target = breadcrumbs[index];
    setCurrentFolderId(target.id);
    setBreadcrumbs((prev) => prev.slice(0, index + 1));
    setError(null);
  };

  const handleMove = async () => {
    setIsMoving(true);
    setError(null);
    try {
      const response = await fetch("/api/files/bulk-move", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids, folderId: currentFolderId }),
      });
      const data = await response.json();
      if (data.success) {
        onComplete();
      } else {
        setError(data.error || "Failed to move items");
      }
    } catch (err) {
      console.error("Failed to move:", err);
      setError("An error occurred. Please try again.");
    } finally {
      setIsMoving(false);
    }
  };

  const title = ids.length === 1 ? `Move 1 item` : `Move ${ids.length} items`;

  return (
    <Modal onClose={onClose} size="md">
      <ModalHeader title={title} onClose={onClose} />

      {/* Breadcrumbs */}
      <div
        className={cn(
          "px-4 py-1.5 border-b flex items-center gap-0.5 text-xs overflow-x-auto shrink-0",
          isDark ? "border-white/[0.04]" : "border-slate-200"
        )}
      >
        {breadcrumbs.map((crumb, index) => (
          <div key={index} className="flex items-center gap-0.5 shrink-0">
            {index > 0 && <ChevronRight className="w-3 h-3 text-zinc-500" />}
            <button
              onClick={() => navigateToBreadcrumb(index)}
              className={cn(
                "px-1 py-0.5 rounded transition-colors",
                isDark ? "hover:bg-[#232323]" : "hover:bg-slate-100",
                index === breadcrumbs.length - 1
                  ? isDark
                    ? "text-white font-medium"
                    : "text-slate-900 font-medium"
                  : isDark
                    ? "text-zinc-400"
                    : "text-zinc-500"
              )}
            >
              {index === 0 ? (
                <span className="flex items-center gap-0.5">
                  <Home className="w-3 h-3" />
                  {crumb.name}
                </span>
              ) : (
                crumb.name
              )}
            </button>
          </div>
        ))}
      </div>

      {/* Folder List */}
      <ModalBody className="p-1.5 max-h-52">
        {error && (
          <div
            className={cn(
              "mx-1 mb-2 p-2 border rounded-lg text-xs",
              isDark
                ? "bg-red-500/20 border-red-500/50 text-red-200"
                : "bg-red-50 border-red-200 text-red-600"
            )}
          >
            {error}
          </div>
        )}
        {folders.length === 0 ? (
          <div className="text-center py-6 text-zinc-500 text-xs">No folders here</div>
        ) : (
          <div className="space-y-0.5">
            {folders.map((folder) => (
              <button
                key={folder.id}
                onClick={() => navigateToFolder(folder.id, folder.name)}
                className={cn(
                  "w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg transition-colors text-left",
                  isDark ? "hover:bg-[#232323]" : "hover:bg-slate-100"
                )}
              >
                <KoraFolderIcon className="w-5 h-5 shrink-0" />
                <span
                  className={cn(
                    "text-xs truncate flex-1",
                    isDark ? "text-white" : "text-slate-900"
                  )}
                >
                  {folder.name}
                </span>
                <ChevronRight className="w-3.5 h-3.5 text-zinc-500 shrink-0" />
              </button>
            ))}
          </div>
        )}
      </ModalBody>

      {/* Footer */}
      <ModalFooter>
        <button
          onClick={onClose}
          className={cn(
            "px-3 py-1.5 text-xs rounded-lg transition-colors",
            isDark
              ? "text-zinc-300 hover:text-white hover:bg-[#232323]"
              : "text-zinc-600 hover:text-slate-900 hover:bg-slate-100"
          )}
        >
          Cancel
        </button>
        <button
          onClick={handleMove}
          disabled={isMoving}
          className="px-3 py-1.5 text-xs bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors flex items-center gap-1.5 disabled:opacity-50"
        >
          {isMoving ? (
            <>
              <Loader2 className="w-3 h-3 animate-spin" />
              Moving...
            </>
          ) : (
            "Move here"
          )}
        </button>
      </ModalFooter>
    </Modal>
  );
}
