//! Mirror `app/admin/storage/page.tsx` — kelola lokasi penyimpanan admin.

import { useState, useEffect, useCallback } from "react";
import { Header } from "@/components/layout/header";
import { formatFileSize, cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { useToast } from "@/components/providers/toast-provider";
import {
  Server,
  HardDrive,
  Plus,
  Trash2,
  Loader2,
  AlertTriangle,
  FolderPlus,
  ArrowRightLeft,
} from "lucide-react";
import { Modal, ModalHeader, ModalBody, ModalFooter } from "@/components/ui/modal";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";

interface DiskInfo {
  total: number;
  used: number;
  free: number;
  percentUsed: number;
}

interface StorageLocation extends DiskInfo {
  id: string;
  path: string;
  enabled: boolean;
  isDefault: boolean;
  writable: boolean;
  exists: boolean;
  fileCount: number;
}

interface MountPoint {
  mountPoint: string;
  fsType: string;
  device: string;
  writable: boolean;
  isUsed: boolean;
  stats: DiskInfo | null;
}

export default function AdminStoragePage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const [locations, setLocations] = useState<StorageLocation[]>([]);
  const [mounts, setMounts] = useState<MountPoint[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [manualPath, setManualPath] = useState("");
  const { toast } = useToast();
  const [moveSource, setMoveSource] = useState<StorageLocation | null>(null);
  const [moveTarget, setMoveTarget] = useState("");
  const [isMoving, setIsMoving] = useState(false);
  const [removeTarget, setRemoveTarget] = useState<StorageLocation | null>(null);

  const fetchData = useCallback(async () => {
    try {
      const res = await fetch("/api/admin/storage-locations");
      const json = await res.json();
      if (json.success) {
        setLocations(json.data.locations);
        setMounts(json.data.mounts);
        setError(null);
      } else {
        setError(json.error || "Failed to load storage info");
      }
    } catch {
      setError("Failed to load storage info");
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    fetchData();
  }, [fetchData]);

  const addPath = async (pathToAdd: string) => {
    setBusyId(pathToAdd);
    try {
      const res = await fetch("/api/admin/storage-locations", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ path: pathToAdd }),
      });
      const json = await res.json();
      if (json.success) {
        toast.success("Location added", `"${pathToAdd}" added. New uploads will use the disk with the most free space.`);
        setManualPath("");
        await fetchData();
      } else {
        toast.error("Failed to add location", json.error);
      }
    } catch {
      toast.error("Failed to add location", "Please check your connection and try again.");
    } finally {
      setBusyId(null);
    }
  };

  const removeLocation = async (loc: StorageLocation) => {
    setBusyId(loc.id);
    try {
      const res = await fetch("/api/admin/storage-locations", {
        method: "DELETE",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ id: loc.id }),
      });
      const json = await res.json();
      if (json.success) {
        toast.success("Location removed", `"${loc.path}" has been removed.`);
        await fetchData();
      } else {
        toast.error("Failed to remove location", json.error);
      }
    } catch {
      toast.error("Failed to remove location", "Please check your connection and try again.");
    } finally {
      setBusyId(null);
    }
  };

  const handleRemoveClick = (loc: StorageLocation) => {
    if (loc.fileCount > 0) {
      toast.error(
        "Cannot remove location",
        `Location "${loc.path}" still contains ${loc.fileCount} file${loc.fileCount === 1 ? "" : "s"}. Move them first with ⇄ (Move files), then try removing it again.`
      );
      return;
    }
    setRemoveTarget(loc);
  };

  const doRemove = async () => {
    if (!removeTarget) return;
    const loc = removeTarget;
    setRemoveTarget(null);
    await removeLocation(loc);
  };

  const toggleDefaultStorage = async (enabled: boolean) => {
    setBusyId("default");
    try {
      const res = await fetch("/api/admin/storage-locations", {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ defaultEnabled: enabled }),
      });
      const json = await res.json();
      if (json.success) {
        toast.success(
          "Storage settings updated",
          enabled
            ? "System disk (Default) is accepting uploads again."
            : "System disk is now System only — new uploads go to other disks."
        );
        await fetchData();
      } else {
        toast.error("Failed to update settings", json.error);
      }
    } catch {
      toast.error("Failed to update settings", "Please check your connection and try again.");
    } finally {
      setBusyId(null);
    }
  };

  const openMove = (loc: StorageLocation) => {
    const targets = locations.filter((l) => l.id !== loc.id);
    setMoveSource(loc);
    setMoveTarget(targets[0]?.id || "");
  };

  const doMove = async () => {
    if (!moveSource || !moveTarget) return;
    setIsMoving(true);
    try {
      const res = await fetch("/api/admin/storage-locations/move", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ fromId: moveSource.id, toId: moveTarget }),
      });
      const json = await res.json();
      if (json.success) {
        toast.success(
          "Files moved",
          `Moved ${json.data.movedFiles} file${json.data.movedFiles === 1 ? "" : "s"} & ${json.data.movedVersions} version${json.data.movedVersions === 1 ? "" : "s"} to the target. Source is now empty — you can remove it from this panel.`
        );
        setMoveSource(null);
        await fetchData();
      } else {
        toast.error("Failed to move files", json.error);
      }
    } catch {
      toast.error("Failed to move files", "Please check your connection and try again.");
    } finally {
      setIsMoving(false);
    }
  };

  const bar = (pct: number, dangerAt = 90) => (
    <div className={cn("h-1.5 rounded-full overflow-hidden", isDark ? "bg-[#1A1A1A]" : "bg-slate-100")}>
      <div
        className={cn(
          "h-full rounded-full transition-all duration-300",
          pct > dangerAt ? "bg-red-500" : pct > 70 ? "bg-yellow-500" : "bg-emerald-500"
        )}
        style={{ width: `${Math.min(pct, 100)}%` }}
      />
    </div>
  );

  const card = cn("rounded-xl border p-4", isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200");

  return (
    <div className="flex flex-col h-full">
      <Header title="Storage Locations" showActions={false} />

      <div className="flex-1 overflow-auto p-4 md:p-6 space-y-6">
        {isLoading ? (
          <div className="flex items-center justify-center h-40">
            <Loader2 className={cn("w-6 h-6 animate-spin", isDark ? "text-zinc-500" : "text-zinc-400")} />
          </div>
        ) : error ? (
          <div className={cn("flex items-center gap-2 rounded-lg border p-4 text-sm", isDark ? "border-red-800/50 bg-red-950/30 text-red-300" : "border-red-200 bg-red-50 text-red-600")}>
            <AlertTriangle className="w-4 h-4" />
            {error}
          </div>
        ) : (
          <>
            {/* ── Active locations ─────────────────────────────────── */}
            <div className="space-y-3">
              <div className="flex items-center gap-2">
                <HardDrive className={cn("w-4 h-4", isDark ? "text-blue-400" : "text-blue-500")} />
                <h2 className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}>
                  Active locations
                </h2>
                <span className={cn("text-xs", isDark ? "text-zinc-500" : "text-zinc-400")}>
                  — new uploads go to the disk with the most free space
                </span>
              </div>

              {locations.map((loc) => (
                <div key={loc.id} className={card}>
                  <div className="flex items-start justify-between gap-3">
                    <div className="flex items-center gap-2 min-w-0">
                      <Server className={cn("w-4 h-4 flex-shrink-0", loc.isDefault ? (isDark ? "text-blue-400" : "text-blue-500") : (isDark ? "text-emerald-400" : "text-emerald-500"))} />
                      <div className="min-w-0">
                        <p className={cn("text-sm font-semibold truncate", isDark ? "text-white" : "text-slate-900")}>
                          {loc.path}
                          {loc.isDefault && (
                            <span className={cn("ml-2 text-[10px] font-semibold uppercase tracking-wide px-1.5 py-0.5 rounded", isDark ? "bg-blue-500/20 text-blue-300" : "bg-blue-100 text-blue-600")}>
                              Default
                            </span>
                          )}
                          {loc.isDefault && !loc.enabled && (
                            <span className={cn("ml-1.5 text-[10px] font-semibold uppercase tracking-wide px-1.5 py-0.5 rounded", isDark ? "bg-amber-500/20 text-amber-300" : "bg-amber-100 text-amber-600")}>
                              System only
                            </span>
                          )}
                        </p>
                        <p className={cn("text-xs mt-0.5", isDark ? "text-zinc-400" : "text-zinc-500")}>
                          {loc.exists ? `${formatFileSize(loc.used)} / ${formatFileSize(loc.total)} · ${formatFileSize(loc.free)} free` : "Directory missing"}
                          {loc.writable && loc.exists ? " · writable" : ""}
                          {!loc.writable && loc.exists ? " · NOT writable" : ""}
                          {" · "}{loc.fileCount} file{loc.fileCount === 1 ? "" : "s"}
                          {loc.isDefault && !loc.enabled ? " · not used for new uploads" : ""}
                        </p>
                      </div>
                    </div>
                    <div className="flex items-center gap-1 flex-shrink-0">
                      {loc.isDefault ? (
                        <button
                          onClick={() => toggleDefaultStorage(!loc.enabled)}
                          disabled={busyId === loc.id}
                          title={loc.enabled ? "Make system only — new uploads won't go to the system disk" : "Allow new uploads on the system disk"}
                          className={cn(
                            "flex items-center gap-1.5 text-xs font-medium rounded-lg px-2.5 py-1.5 transition-colors",
                            loc.enabled
                              ? isDark ? "text-zinc-400 hover:text-slate-900 hover:bg-[#232323]" : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
                              : isDark ? "bg-amber-500/20 text-amber-300 hover:bg-amber-500/30" : "bg-amber-100 text-amber-700 hover:bg-amber-200"
                          )}
                        >
                          {busyId === loc.id ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <HardDrive className="w-3.5 h-3.5" />}
                          {loc.enabled ? "Exclude uploads" : "Accept uploads"}
                        </button>
                      ) : (
                        <>
                          <button
                            onClick={() => openMove(loc)}
                            disabled={busyId === loc.id || loc.fileCount === 0}
                            title={loc.fileCount === 0 ? "No files to move" : "Move all files to another disk"}
                            className={cn(
                              "p-2 rounded-lg transition-colors flex-shrink-0",
                              busyId === loc.id || loc.fileCount === 0
                                ? "opacity-40 cursor-not-allowed"
                                : isDark ? "text-zinc-400 hover:text-slate-900 hover:bg-[#232323]" : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
                            )}
                          >
                            <ArrowRightLeft className="w-4 h-4" />
                          </button>
                          <button
                            onClick={() => handleRemoveClick(loc)}
                            disabled={busyId === loc.id}
                            title="Remove location (only possible when empty)"
                            className={cn(
                              "p-2 rounded-lg transition-colors flex-shrink-0",
                              isDark ? "text-zinc-400 hover:text-red-400 hover:bg-red-950/40" : "text-zinc-500 hover:text-red-600 hover:bg-red-50"
                            )}
                          >
                            {busyId === loc.id ? <Loader2 className="w-4 h-4 animate-spin" /> : <Trash2 className="w-4 h-4" />}
                          </button>
                        </>
                      )}
                    </div>
                  </div>
                  <div className="mt-2">{bar(loc.percentUsed)}</div>
                </div>
              ))}
            </div>

            {/* ── Detected disks ───────────────────────────────────── */}
            <div className="space-y-3">
              <div className="flex items-center gap-2">
                <FolderPlus className={cn("w-4 h-4", isDark ? "text-blue-400" : "text-blue-500")} />
                <h2 className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}>
                  Detected disks
                </h2>
                <span className={cn("text-xs", isDark ? "text-zinc-500" : "text-zinc-400")}>
                  — disks mounted on the server (from /proc/mounts)
                </span>
              </div>

              {mounts.length === 0 ? (
                <div className={cn("rounded-xl border p-6 text-center text-sm", isDark ? "bg-[#141414] border-white/[0.04]/50 text-zinc-400" : "bg-white border-slate-200 text-zinc-500")}>
                  No other disks detected. Attach a new HDD and mount it on the server (e.g. <span className="font-mono text-xs">mount /dev/sdb1 /mnt/storage</span>), then refresh this page.
                </div>
              ) : (
                mounts.map((m) => (
                  <div key={m.mountPoint} className={card}>
                    <div className="flex items-start justify-between gap-3">
                      <div className="flex items-center gap-2 min-w-0">
                        <Server className={cn("w-4 h-4 flex-shrink-0", isDark ? "text-zinc-400" : "text-zinc-500")} />
                        <div className="min-w-0">
                          <p className={cn("text-sm font-semibold truncate", isDark ? "text-white" : "text-slate-900")}>
                            {m.mountPoint}
                            <span className={cn("ml-2 text-[10px] font-mono px-1.5 py-0.5 rounded", isDark ? "bg-[#1A1A1A] text-zinc-400" : "bg-slate-100 text-zinc-500")}>
                              {m.fsType}
                            </span>
                          </p>
                          <p className={cn("text-xs mt-0.5 truncate", isDark ? "text-zinc-400" : "text-zinc-500")}>
                            {m.stats ? `${formatFileSize(m.stats.used)} / ${formatFileSize(m.stats.total)} · ${formatFileSize(m.stats.free)} free` : "cannot read"}
                            {m.writable && m.stats ? " · writable" : ""}
                            {!m.writable && m.stats ? " · NOT writable" : ""}
                            {m.device !== m.mountPoint ? ` · ${m.device}` : ""}
                          </p>
                        </div>
                      </div>
                      <button
                        onClick={() => addPath(m.mountPoint)}
                        disabled={busyId === m.mountPoint || !m.writable || !m.stats || m.isUsed}
                        className={cn(
                          "flex items-center gap-1.5 text-sm font-semibold rounded-lg px-3 py-1.5 flex-shrink-0 transition-colors",
                          m.isUsed
                            ? "opacity-40 cursor-not-allowed"
                            : "bg-blue-600 hover:bg-blue-700 text-white"
                        )}
                      >
                        {busyId === m.mountPoint ? (
                          <Loader2 className="w-3.5 h-3.5 animate-spin" />
                        ) : (
                          <Plus className="w-3.5 h-3.5" />
                        )}
                        {m.isUsed ? "Active" : "Add"}
                      </button>
                    </div>
                    {m.stats && <div className="mt-2">{bar(m.stats.percentUsed)}</div>}
                  </div>
                ))
              )}

              {/* Manual path */}
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  if (manualPath.trim()) addPath(manualPath.trim());
                }}
                className="flex items-center gap-2"
              >
                <input
                  value={manualPath}
                  onChange={(e) => setManualPath(e.target.value)}
                  placeholder="Or enter a manual path (e.g. /mnt/hdd1/uploads)"
                  className={cn(
                    "flex-1 min-w-0 rounded-lg border px-3 py-2 text-sm outline-none focus:ring-2 focus:ring-blue-500/40",
                    isDark ? "bg-[#141414] border-white/[0.04] text-white placeholder:text-zinc-500" : "bg-white border-slate-300 text-slate-900 placeholder:text-zinc-400"
                  )}
                />
                <button
                  type="submit"
                  disabled={!manualPath.trim() || busyId !== null}
                  className={cn(
                    "flex items-center gap-1.5 text-sm font-semibold rounded-lg px-3 py-2 flex-shrink-0 transition-colors disabled:opacity-50",
                    "bg-blue-600 hover:bg-blue-700 text-white"
                  )}
                >
                  <Plus className="w-3.5 h-3.5" />
                  Add
                </button>
              </form>
            </div>
          </>
        )}

        {/* ── Remove location confirm ─────────────────────────────── */}
        <ConfirmDialog
          open={!!removeTarget}
          title="Remove location?"
          description={
            removeTarget
              ? `Location "${removeTarget.path}" will stop being used for new uploads. It is empty, so no files are affected.`
              : undefined
          }
          confirmLabel="Remove"
          cancelLabel="Cancel"
          variant="danger"
          onCancel={() => setRemoveTarget(null)}
          onConfirm={doRemove}
        />

        {/* ── Move files modal ─────────────────────────────────────── */}
        {moveSource && (
          <Modal onClose={() => !isMoving && setMoveSource(null)} size="sm">
            <ModalHeader
              title="Move files to another disk"
              onClose={() => !isMoving && setMoveSource(null)}
            />
            <ModalBody className="px-4 py-3 space-y-3">
              <div className={cn("text-xs rounded-lg border p-2.5", isDark ? "border-white/[0.04] bg-[#1A1A1A]/50 text-zinc-300" : "border-slate-200 bg-slate-50 text-zinc-400")}>
                Source: <span className="font-mono">{moveSource.path}</span>
                <span className="block mt-0.5">{moveSource.fileCount} file{moveSource.fileCount === 1 ? "" : "s"} · {formatFileSize(moveSource.used)} used</span>
              </div>
              <div>
                <label className={cn("block text-xs font-medium mb-1", isDark ? "text-zinc-300" : "text-zinc-400")}>
                  Move to:
                </label>
                <select
                  value={moveTarget}
                  onChange={(e) => setMoveTarget(e.target.value)}
                  disabled={isMoving}
                  className={cn(
                    "w-full px-3 py-2 rounded-lg border text-sm outline-none focus:ring-2 focus:ring-blue-500/40",
                    isDark ? "bg-[#141414] border-white/[0.04] text-white" : "bg-white border-slate-300 text-slate-900"
                  )}
                >
                  {locations
                    .filter((l) => l.id !== moveSource.id)
                    .map((l) => (
                      <option key={l.id} value={l.id}>
                        {l.isDefault ? `${l.path} (Default)` : l.path} — {l.fileCount} file{l.fileCount === 1 ? "" : "s"} · {formatFileSize(l.free)} free
                      </option>
                    ))}
                </select>
              </div>
              <p className={cn("text-xs", isDark ? "text-amber-300/90" : "text-amber-600")}>
                Files are copied to the target, verified by size, then removed from the source. The source is temporarily not used for new uploads while this runs — it can take a while depending on the number of files.
              </p>
            </ModalBody>
            <ModalFooter>
              <button
                onClick={() => setMoveSource(null)}
                disabled={isMoving}
                className={cn(
                  "px-3 py-1.5 rounded-lg text-sm font-medium transition-colors",
                  isDark ? "text-zinc-300 hover:bg-[#232323]" : "text-zinc-400 hover:bg-slate-100"
                )}
              >
                Cancel
              </button>
              <button
                onClick={doMove}
                disabled={isMoving || !moveTarget}
                className={cn(
                  "flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-sm font-semibold text-white transition-colors",
                  "bg-blue-600 hover:bg-blue-700 disabled:opacity-50 disabled:cursor-not-allowed"
                )}
              >
                {isMoving && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                {isMoving ? "Moving..." : "Move files"}
              </button>
            </ModalFooter>
          </Modal>
        )}
      </div>
    </div>
  );
}
