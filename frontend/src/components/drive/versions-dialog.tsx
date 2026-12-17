import { useCallback, useEffect, useState } from "react";
import { History, Download, RotateCcw, Trash2, Loader2 } from "lucide-react";
import { Modal, ModalHeader, ModalBody } from "@/components/ui/modal";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { KoraFileIcon } from "./kora-icon";
import { cn, formatFileSize, formatDate } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";

interface VersionItem {
  id: string;
  filePath: string;
  fileSize: bigint;
  mimeType: string;
  createdAt: string;
}

interface VersionsResponse {
  current: {
    id: string;
    name: string;
    fileSize: bigint;
    mimeType: string;
    updatedAt: string;
    ownerId: string;
  };
  versions: VersionItem[];
  canDeleteVersions: boolean;
}

interface VersionsDialogProps {
  fileId: string;
  fileName: string;
  onClose: () => void;
  /** Called after a restore so parent pages can refresh their data. */
  onChanged?: () => void;
}

export function VersionsDialog({ fileId, fileName, onClose, onChanged }: VersionsDialogProps) {
  const [data, setData] = useState<VersionsResponse | null>(null);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [restoringId, setRestoringId] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<VersionItem | null>(null);
  const { theme } = useTheme();
  const isDark = theme === "dark";

  const fetchVersions = useCallback(async () => {
    try {
      const res = await fetch(`/api/files/${fileId}/versions`);
      const json = await res.json();
      if (json.success) {
        setData(json.data);
        setError(null);
      } else {
        setError(json.error || "Failed to load versions");
      }
    } catch {
      setError("Failed to load versions");
    } finally {
      setIsLoading(false);
    }
  }, [fileId]);

  useEffect(() => {
    fetchVersions();
  }, [fetchVersions]);

  const handleRestore = async (version: VersionItem) => {
    setRestoringId(version.id);
    try {
      const res = await fetch(`/api/files/${fileId}/versions/${version.id}/restore`, {
        method: "POST",
      });
      const json = await res.json();
      if (json.success) {
        await fetchVersions();
        onChanged?.();
      } else {
        setError(json.error || "Failed to restore version");
      }
    } catch {
      setError("Failed to restore version");
    } finally {
      setRestoringId(null);
    }
  };

  const handleDeleteVersion = async () => {
    if (!deleteTarget) return;
    try {
      const res = await fetch(`/api/files/${fileId}/versions/${deleteTarget.id}`, {
        method: "DELETE",
      });
      const json = await res.json();
      if (json.success) {
        setDeleteTarget(null);
        await fetchVersions();
      } else {
        setError(json.error || "Failed to delete version");
      }
    } catch {
      setError("Failed to delete version");
    }
  };

  const versionCount = data ? 1 + data.versions.length : 0;

  return (
    <>
      <Modal onClose={onClose} size="lg">
        <ModalHeader
          title="Version history"
          subtitle={`${fileName} · ${versionCount} ${versionCount === 1 ? "version" : "versions"}`}
          onClose={onClose}
          icon={<History className="w-4 h-4 text-blue-400" />}
        />
        <ModalBody className="p-2">
          {isLoading ? (
            <div className="flex items-center justify-center py-10">
              <Loader2 className="w-5 h-5 text-zinc-400 animate-spin" />
            </div>
          ) : error ? (
            <p
              className={cn(
                "text-sm text-center py-8 px-4",
                isDark ? "text-red-400" : "text-red-500"
              )}
            >
              {error}
            </p>
          ) : data ? (
            <div className="space-y-1">
              {/* Current version */}
              <div className="flex items-center gap-3 px-3 py-2.5 rounded-lg bg-blue-500/10 border border-blue-500/20">
                <div className="flex-shrink-0">
                  <KoraFileIcon name={fileName} mimeType={data.current.mimeType} className="w-8 h-8" />
                </div>
                <div className="flex-1 min-w-0">
                  <p
                    className={cn(
                      "text-sm font-medium flex items-center gap-2",
                      isDark ? "text-white" : "text-slate-900"
                    )}
                  >
                    Current version
                    <span
                      className={cn(
                        "text-[10px] px-1.5 py-0.5 rounded-full font-semibold uppercase",
                        isDark
                          ? "bg-blue-500/20 text-blue-300"
                          : "bg-blue-100 text-blue-700"
                      )}
                    >
                      Active
                    </span>
                  </p>
                  <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-zinc-500")}>
                    {formatFileSize(Number(data.current.fileSize))} · {formatDate(data.current.updatedAt)}
                  </p>
                </div>
              </div>

              {/* Older versions */}
              {data.versions.length === 0 ? (
                <p className="text-sm text-zinc-500 text-center py-6">
                  No previous versions — upload a file with the same name to create one.
                </p>
              ) : (
                data.versions.map((version) => (
                  <div
                    key={version.id}
                    className={cn(
                      "flex items-center gap-3 px-3 py-2.5 rounded-lg transition-colors",
                      isDark ? "hover:bg-[#232323]/40" : "hover:bg-slate-100"
                    )}
                  >
                    <div className="flex-shrink-0">
                      <KoraFileIcon name={fileName} mimeType={version.mimeType} className="w-8 h-8" />
                    </div>
                    <div className="flex-1 min-w-0">
                      <p
                        className={cn(
                          "text-sm font-medium",
                          isDark ? "text-zinc-200" : "text-zinc-800"
                        )}
                      >
                        {formatDate(version.createdAt)}
                      </p>
                      <p className="text-xs text-zinc-500">
                        {formatFileSize(Number(version.fileSize))}
                      </p>
                    </div>
                    <div className="flex items-center gap-1 shrink-0">
                      <a
                        href={`/api/files/${fileId}/versions/${version.id}/download`}
                        title="Download this version"
                        className={cn(
                          "p-1.5 rounded-lg transition-colors",
                          isDark
                            ? "text-zinc-400 hover:text-slate-900 hover:bg-[#232323]"
                            : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
                        )}
                      >
                        <Download className="w-4 h-4" />
                      </a>
                      <button
                        onClick={() => handleRestore(version)}
                        disabled={restoringId === version.id}
                        title="Restore this version"
                        className={cn(
                          "p-1.5 rounded-lg transition-colors",
                          restoringId === version.id
                            ? "text-zinc-500"
                            : isDark
                              ? "text-zinc-400 hover:text-blue-400 hover:bg-[#232323]"
                              : "text-zinc-500 hover:text-blue-600 hover:bg-slate-100"
                        )}
                      >
                        {restoringId === version.id ? (
                          <Loader2 className="w-4 h-4 animate-spin" />
                        ) : (
                          <RotateCcw className="w-4 h-4" />
                        )}
                      </button>
                      {data.canDeleteVersions && (
                        <button
                          onClick={() => setDeleteTarget(version)}
                          title="Delete this version permanently"
                          className={cn(
                            "p-1.5 rounded-lg transition-colors",
                            isDark
                              ? "text-zinc-400 hover:text-red-400 hover:bg-[#232323]"
                              : "text-zinc-500 hover:text-red-500 hover:bg-slate-100"
                          )}
                        >
                          <Trash2 className="w-4 h-4" />
                        </button>
                      )}
                    </div>
                  </div>
                ))
              )}
            </div>
          ) : null}
        </ModalBody>
      </Modal>

      {deleteTarget && (
        <ConfirmDialog
          open
          title="Delete this version?"
          description={`Version from ${formatDate(deleteTarget.createdAt)} (${formatFileSize(Number(deleteTarget.fileSize))}) will be permanently removed. This cannot be undone.`}
          confirmLabel="Delete"
          variant="danger"
          onConfirm={handleDeleteVersion}
          onCancel={() => setDeleteTarget(null)}
        />
      )}
    </>
  );
}
