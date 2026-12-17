import { useState, useEffect, useCallback } from "react";
import { Header } from "@/components/layout/header";
import { KoraFileIcon } from "@/components/drive/kora-icon";
import { formatFileSize, cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import {
  CopyX,
  Loader2,
  RefreshCw,
  Trash2,
  AlertTriangle,
  CheckSquare,
} from "lucide-react";

interface DupFile {
  id: string;
  name: string;
  mimeType: string;
  fileSize: number;
  updatedAt: string;
}

interface DupGroup {
  hash: string;
  size: number;
  count: number;
  files: DupFile[];
}

interface DupData {
  groups: DupGroup[];
  totalFiles: number;
  hashedNow: number;
  remainingToHash: number;
}

interface UserInfo {
  fullName: string | null;
  email: string;
  role: string;
  storageLimit: string;
  storageUsed: string;
}

export default function DuplicatesPage() {
  const { theme } = useTheme();
  const [data, setData] = useState<DupData | null>(null);
  const [user, setUser] = useState<UserInfo | null>(null);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [isDeleting, setIsDeleting] = useState(false);
  const isDark = theme === "dark";

  const fetchData = useCallback(async () => {
    try {
      const res = await fetch("/api/files/duplicates");
      const json = await res.json();
      if (json.success) {
        setData(json.data);
        setSelected(new Set());
      } else {
        setError(json.error || "Failed to scan duplicates");
      }
    } catch {
      setError("Failed to scan duplicates");
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    Promise.all([
      fetchData(),
      fetch("/api/auth/me")
        .then((res) => res.json())
        .then((json) => {
          if (json.success) setUser(json.data.user);
        })
        .catch(() => {}),
    ]);
  }, [fetchData]);

  const toggle = useCallback((id: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  // Select every file in the group except the newest (the one to keep).
  const selectAllButNewest = useCallback((files: DupFile[]) => {
    setSelected((prev) => {
      const next = new Set(prev);
      for (const f of files) next.add(f.id);
      const newest = [...files].sort(
        (a, b) => new Date(b.updatedAt).getTime() - new Date(a.updatedAt).getTime()
      )[0];
      if (newest) next.delete(newest.id);
      return next;
    });
  }, []);

  // Select-all for a whole group: checks every file, unchecks when all are checked.
  const toggleGroup = useCallback((files: DupFile[]) => {
    setSelected((prev) => {
      const next = new Set(prev);
      const allSelected = files.every((f) => next.has(f.id));
      for (const f of files) {
        if (allSelected) next.delete(f.id);
        else next.add(f.id);
      }
      return next;
    });
  }, []);

  const handleDelete = async () => {
    setIsDeleting(true);
    try {
      const res = await fetch("/api/files/bulk-delete", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids: [...selected] }),
      });
      const json = await res.json();
      if (json.success) await fetchData();
    } catch {
      // keep the list as-is; user can retry
    } finally {
      setIsDeleting(false);
    }
  };

  const groups = data?.groups ?? [];
  const dupFileCount = groups.reduce((sum, g) => sum + g.count, 0);
  const wastedBytes = groups.reduce((sum, g) => sum + g.size * (g.count - 1), 0);

  return (
    <div className="flex flex-col h-full">
      <Header title="Duplicates" showActions={false} user={user} />

      <div className="flex-1 overflow-auto p-6">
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
          <div className="space-y-5">
            {/* ── Summary ───────────────────────────────────────────── */}
            {data && data.remainingToHash > 0 && (
              <div className={cn("flex items-center gap-2 rounded-lg border p-3 text-sm", isDark ? "border-amber-700/50 bg-amber-950/30 text-amber-300" : "border-amber-200 bg-amber-50 text-amber-700")}>
                <Loader2 className="w-4 h-4 animate-spin flex-shrink-0" />
                <span className="flex-1">
                  Still scanning — {data.remainingToHash} file(s) left to hash.
                </span>
                <button
                  onClick={fetchData}
                  className={cn("flex items-center gap-1.5 text-xs font-semibold rounded-lg px-2.5 py-1.5", isDark ? "bg-amber-800/40 hover:bg-amber-800/60" : "bg-amber-100 hover:bg-amber-200")}
                >
                  <RefreshCw className="w-3 h-3" />
                  Refresh
                </button>
              </div>
            )}

            {groups.length === 0 ? (
              <div className={cn("rounded-xl border p-10 text-center", isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200")}>
                <CopyX className={cn("w-10 h-10 mx-auto mb-3", isDark ? "text-zinc-400" : "text-zinc-300")} />
                <h2 className={cn("text-sm font-semibold mb-1", isDark ? "text-white" : "text-slate-900")}>
                  No duplicate files
                </h2>
                <p className={cn("text-sm", isDark ? "text-zinc-400" : "text-zinc-500")}>
                  Files with identical content are grouped here.
                </p>
              </div>
            ) : (
              <>
                <div className={cn("flex items-center justify-between rounded-xl border p-4", isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200")}>
                  <div>
                    <h2 className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}>
                      {groups.length} duplicate group{groups.length === 1 ? "" : "s"}
                    </h2>
                    <p className={cn("text-xs mt-0.5", isDark ? "text-zinc-400" : "text-zinc-500")}>
                      {dupFileCount} files · {formatFileSize(wastedBytes)} wasted if you keep one per group
                    </p>
                  </div>
                  {selected.size > 0 && (
                    <button
                      onClick={handleDelete}
                      disabled={isDeleting}
                      className={cn(
                        "flex items-center gap-1.5 px-3 py-1.5 text-sm rounded-lg transition-colors",
                        isDeleting ? "opacity-50 cursor-not-allowed" : "bg-red-600 hover:bg-red-700 text-white"
                      )}
                    >
                      <Trash2 className="w-4 h-4" />
                      {isDeleting ? "Deleting..." : `Delete ${selected.size}`}
                    </button>
                  )}
                </div>

                <div className="space-y-5">
                  {groups.map((group) => (
                    <div key={group.hash} className={cn("rounded-xl border overflow-hidden", isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200")}>
                    <div className={cn("flex items-center justify-between gap-2 px-4 py-2.5 border-b text-xs", isDark ? "border-white/[0.04]/50" : "border-slate-200")}>
                      <label
                        title="Select all copies in this group"
                        className={cn(
                          "flex items-center gap-2 cursor-pointer select-none",
                          isDark ? "text-zinc-300" : "text-zinc-400"
                        )}
                      >
                        <input
                          type="checkbox"
                          checked={group.files.every((f) => selected.has(f.id))}
                          onChange={() => toggleGroup(group.files)}
                          className="w-4 h-4 rounded accent-blue-500 flex-shrink-0"
                        />
                        <span className="font-semibold">
                          {group.count} copies · {formatFileSize(group.size)} each
                        </span>
                      </label>
                      <button
                        onClick={() => selectAllButNewest(group.files)}
                        className={cn(
                          "flex items-center gap-1.5 font-semibold rounded-lg px-2 py-1 transition-colors flex-shrink-0",
                          isDark ? "text-blue-400 hover:bg-[#1A1A1A]" : "text-blue-600 hover:bg-slate-100"
                        )}
                      >
                        <CheckSquare className="w-3.5 h-3.5" />
                        Keep newest
                      </button>
                    </div>
                    <div className={cn("divide-y", isDark ? "divide-slate-800" : "divide-slate-100")}>
                      {group.files.map((f) => (
                        <label
                          key={f.id}
                          className={cn(
                            "flex items-center gap-3 px-4 py-2.5 cursor-pointer transition-colors",
                            isDark ? "hover:bg-[#1A1A1A]/60" : "hover:bg-slate-50"
                          )}
                        >
                          <input
                            type="checkbox"
                            checked={selected.has(f.id)}
                            onChange={() => toggle(f.id)}
                            className="w-4 h-4 rounded accent-blue-500 flex-shrink-0"
                          />
                          <KoraFileIcon name={f.name} mimeType={f.mimeType} className="w-6 h-6 flex-shrink-0" />
                          <span className={cn("flex-1 min-w-0 truncate text-sm font-medium", isDark ? "text-zinc-200" : "text-zinc-300")}>
                            {f.name}
                          </span>
                          <span className={cn("text-xs tabular-nums flex-shrink-0", isDark ? "text-zinc-400" : "text-zinc-500")}>
                            {formatFileSize(f.fileSize)}
                          </span>
                        </label>
                      ))}
                    </div>
                  </div>
                ))}
                </div>
              </>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
