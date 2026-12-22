//! Mirror `app/(dashboard)/drive/storage/page.tsx` — statistik penyimpanan
//! per-user (Tools → Storage).

import { useState, useEffect, useCallback } from "react";
import { Header } from "@/components/layout/header";
import { KoraFileIcon } from "@/components/drive/kora-icon";
import { formatFileSize, formatDate, cn } from "@/lib/utils";
import { ApiError, getJson } from "@/lib/api";
import { useTheme } from "@/components/providers/theme-provider";
import { STORAGE_CATEGORIES } from "@/lib/file-categories";
import type { StorageCategoryKey } from "@/lib/file-categories";
import { ChartPie, HardDrive, FileText, Loader2, AlertTriangle } from "lucide-react";

interface CategoryStat {
  key: StorageCategoryKey;
  label: string;
  color: string;
  size: number;
  count: number;
  percent: number;
}

interface LargestFile {
  id: string;
  name: string;
  mimeType: string;
  fileSize: number;
  updatedAt: string;
}

interface StorageStats {
  totalFiles: number;
  totalSize: number;
  storageLimit: number;
  storageUsed: number;
  categories: CategoryStat[];
  largest: LargestFile[];
}

interface UserInfo {
  fullName: string | null;
  email: string;
  role: string;
  storageLimit: string;
  storageUsed: string;
}

export default function StorageStatsPage() {
  const { theme } = useTheme();
  const [stats, setStats] = useState<StorageStats | null>(null);
  const [user, setUser] = useState<UserInfo | null>(null);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const isDark = theme === "dark";

  const fetchStats = useCallback(async () => {
    try {
      const data = await getJson<{ data: any }>("/api/files/storage-stats");
      if (data) setStats(data.data);
      else setError("Failed to load storage stats");
    } catch (e: any) {
      setError(e instanceof ApiError ? e.message : "Failed to load storage stats");
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    Promise.all([
      fetchStats(),
      getJson<{ data: { user: any } }>("/api/auth/me")
        .then((data) => {
          if (data) setUser(data.data.user);
        })
        .catch(() => {}),
    ]);
  }, [fetchStats]);

  const used = stats?.storageUsed ?? 0;
  const limit = stats?.storageLimit ?? 1;
  const percent = limit > 0 ? Math.min((used / limit) * 100, 100) : 0;
  const remaining = Math.max(limit - used, 0);

  return (
    <div className="flex flex-col h-full">
      <Header title="Storage" showActions={false} user={user} />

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
        ) : stats ? (
          <div className="space-y-6">
            <div className="grid gap-6 lg:grid-cols-2">
              {/* ── Quota card ─────────────────────────────────────────── */}
              <div className={cn("rounded-xl border p-5", isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200")}>
                <div className="flex items-center gap-2 mb-3">
                  <HardDrive className={cn("w-4 h-4", isDark ? "text-blue-400" : "text-blue-500")} />
                  <h2 className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}>Storage usage</h2>
                </div>
                <div className="flex items-end justify-between mb-2">
                  <p className={cn("text-2xl font-bold tabular-nums", isDark ? "text-white" : "text-slate-900")}>
                    {formatFileSize(used)}
                  </p>
                  <p className={cn("text-sm", isDark ? "text-zinc-400" : "text-zinc-600")}>
                    of {formatFileSize(limit)}
                  </p>
                </div>
                <div className={cn("h-2.5 rounded-full overflow-hidden mb-3", isDark ? "bg-[#1A1A1A]" : "bg-slate-100")}>
                  <div
                    className={cn(
                      "h-full transition-all duration-300",
                      percent > 90 ? "bg-red-500" : percent > 70 ? "bg-yellow-500" : "bg-blue-500"
                    )}
                    style={{ width: `${percent}%` }}
                  />
                </div>
                <div className="flex gap-6 text-xs">
                  <span className={isDark ? "text-zinc-400" : "text-zinc-600"}>
                    <b className={isDark ? "text-zinc-200" : "text-zinc-800"}>{formatFileSize(remaining)}</b> free
                  </span>
                  <span className={isDark ? "text-zinc-400" : "text-zinc-600"}>
                    <b className={isDark ? "text-zinc-200" : "text-zinc-800"}>{stats.totalFiles}</b> files
                  </span>
                  <span className={isDark ? "text-zinc-400" : "text-zinc-600"}>
                    <b className={isDark ? "text-zinc-200" : "text-zinc-800"}>{percent.toFixed(1)}%</b> used
                  </span>
                </div>
              </div>

              {/* ── Breakdown by category ──────────────────────────────── */}
              <div className={cn("rounded-xl border p-5", isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200")}>
                <div className="flex items-center gap-2 mb-4">
                  <ChartPie className={cn("w-4 h-4", isDark ? "text-blue-400" : "text-blue-500")} />
                  <h2 className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}>By file type</h2>
                </div>
                {stats.totalSize === 0 ? (
                  <p className={cn("text-sm", isDark ? "text-zinc-500" : "text-zinc-600")}>No files yet.</p>
                ) : (
                  <div className="space-y-3">
                    {STORAGE_CATEGORIES.map((cat) => {
                      const stat = stats.categories.find((c) => c.key === cat.key);
                      if (!stat || stat.size === 0) return null;
                      return (
                        <div key={cat.key}>
                          <div className="flex justify-between text-xs mb-1">
                            <span className={cn("font-medium", isDark ? "text-zinc-300" : "text-zinc-700")}>
                              {cat.label}
                              <span className={cn("ml-1.5", isDark ? "text-zinc-500" : "text-zinc-500")}>
                                · {stat.count} file{stat.count === 1 ? "" : "s"}
                              </span>
                            </span>
                            <span className={cn("tabular-nums", isDark ? "text-zinc-400" : "text-zinc-600")}>
                              {formatFileSize(stat.size)} · {stat.percent.toFixed(1)}%
                            </span>
                          </div>
                          <div className={cn("h-1.5 rounded-full overflow-hidden", isDark ? "bg-[#1A1A1A]" : "bg-slate-100")}>
                            <div className={cn("h-full rounded-full", cat.color)} style={{ width: `${stat.percent}%` }} />
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            </div>

            {/* ── Largest files ──────────────────────────────────────── */}
            <div className={cn("rounded-xl border p-5", isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200")}>
              <div className="flex items-center gap-2 mb-4">
                <FileText className={cn("w-4 h-4", isDark ? "text-blue-400" : "text-blue-500")} />
                <h2 className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}>Largest files</h2>
              </div>
              {stats.largest.length === 0 ? (
                <p className={cn("text-sm", isDark ? "text-zinc-500" : "text-zinc-400")}>No files yet.</p>
              ) : (
                <div className="space-y-1">
                  {stats.largest.map((file, i) => (
                    <a
                      key={file.id}
                      href={`/preview/${file.id}`}
                      className={cn(
                        "flex items-center gap-3 rounded-lg px-2 py-2 transition-colors",
                        isDark ? "hover:bg-[#1A1A1A]/60" : "hover:bg-slate-50"
                      )}
                    >
                      <span className={cn("text-xs w-5 text-right tabular-nums flex-shrink-0", isDark ? "text-zinc-500" : "text-zinc-500")}>
                        {i + 1}
                      </span>
                      <KoraFileIcon name={file.name} mimeType={file.mimeType} className="w-6 h-6 flex-shrink-0" />
                      <span className={cn("flex-1 min-w-0 truncate text-sm font-medium", isDark ? "text-zinc-200" : "text-zinc-800")}>
                        {file.name}
                      </span>
                      <span className={cn("text-xs flex-shrink-0 tabular-nums", isDark ? "text-zinc-400" : "text-zinc-600")}>
                        {formatFileSize(file.fileSize)}
                      </span>
                      <span className={cn("text-xs flex-shrink-0 hidden sm:inline", isDark ? "text-zinc-500" : "text-zinc-500")}>
                        {formatDate(file.updatedAt)}
                      </span>
                    </a>
                  ))}
                </div>
              )}
            </div>
          </div>
        ) : null}
      </div>
    </div>
  );
}
