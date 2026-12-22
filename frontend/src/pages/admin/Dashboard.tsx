//! Mirror `app/admin/page.tsx` — dashboard admin (stat cards, quick links,
//! system storage + status).

import { useState, useEffect, useCallback } from "react";
import { Link } from "react-router-dom";
import { Header } from "@/components/layout/header";
import {
  Users,
  HardDrive,
  FileText,
  Folder,
  Database,
  Share2,
  Activity,
  CircleCheck,
  Server,
  SlidersHorizontal,
} from "lucide-react";
import { formatFileSize, cn } from "@/lib/utils";
import { getJson } from "@/lib/api";
import { useTheme } from "@/components/providers/theme-provider";

interface AdminStats {
  totalUsers: number;
  activeUsers: number;
  totalFiles: number;
  totalFolders: number;
  totalStorage: number;
  totalSystemStorage: number;
  totalStorageUsed: number;
  totalShares: number;
  uptimeSeconds: number;
  dbStatus: string;
  hostStorage: {
    total: number;
    used: number;
    free: number;
    percentUsed: number;
    mountPath: string;
  } | null;
}

function formatUptime(seconds: number): string {
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (days > 0) return `${days}d ${hours}h ${minutes}m`;
  if (hours > 0) return `${hours}h ${minutes}m`;
  return `${minutes}m`;
}

export default function AdminDashboardPage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const [stats, setStats] = useState<AdminStats | null>(null);
  const [isLoading, setIsLoading] = useState(true);

  const fetchStats = useCallback(async () => {
    try {
      const data = await getJson<{ data: { stats: any } }>("/api/admin/stats");
      if (data) {
        setStats(data.data.stats);
      }
    } catch (error) {
      console.error("Failed to fetch stats:", error);
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    fetchStats();
  }, [fetchStats]);

  const statCards = [
    {
      label: "Total Users",
      value: stats?.totalUsers || 0,
      icon: Users,
      color: "from-blue-500 to-blue-600",
    },
    {
      label: "Active Users",
      value: stats?.activeUsers || 0,
      icon: CircleCheck,
      color: "from-cyan-500 to-cyan-600",
    },
    {
      label: "Total Files",
      value: stats?.totalFiles || 0,
      icon: FileText,
      color: "from-green-500 to-green-600",
    },
    {
      label: "Total Folders",
      value: stats?.totalFolders || 0,
      icon: Folder,
      color: "from-yellow-500 to-yellow-600",
    },
  ];

  const adminLinks = [
    {
      label: "Manage Users",
      desc: "Add, edit, remove users & set quotas",
      href: "/admin/users",
      icon: Users,
      color: "from-cyan-500 to-cyan-600",
    },
    {
      label: "Storage Locations",
      desc: "Manage disks, system-only mode & move files between disks",
      href: "/admin/storage",
      icon: Server,
      color: "from-emerald-500 to-emerald-600",
    },
    {
      label: "Settings",
      desc: "General application settings",
      href: "/admin/settings",
      icon: SlidersHorizontal,
      color: "from-purple-500 to-purple-600",
    },
  ];

  const sysUsed = stats?.totalStorageUsed ?? 0;
  const sysLimit = stats?.totalSystemStorage ?? 1;
  const sysPercent = sysLimit > 0 ? Math.min((sysUsed / sysLimit) * 100, 100) : 0;

  const host = stats?.hostStorage ?? null;
  const hostPercent = host && host.total > 0 ? Math.min(host.percentUsed, 100) : 0;

  return (
    <div className="flex flex-col h-full">
      <Header title="Admin Dashboard" showActions={false} />

      <div className="flex-1 overflow-auto p-4 md:p-6">
        {isLoading ? (
          <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
            {Array.from({ length: 4 }).map((_, i) => (
              <div key={i} className={cn("p-4 rounded-xl border animate-pulse", isDark ? "bg-[#1A1A1A]/50 border-white/[0.04]" : "bg-slate-50 border-slate-200")}>
                <div className={cn("w-10 h-10 rounded-xl mb-3", isDark ? "bg-[#232323]" : "bg-slate-200")} />
                <div className={cn("h-3 rounded w-1/2 mb-2", isDark ? "bg-[#232323]" : "bg-slate-200")} />
                <div className={cn("h-6 rounded w-1/3", isDark ? "bg-[#232323]" : "bg-slate-200")} />
              </div>
            ))}
          </div>
        ) : (
          <>
            <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
              {statCards.map((card) => (
                <div
                  key={card.label}
                  className={cn(
                    "rounded-xl border p-4 transition-colors",
                    isDark
                      ? "bg-[#141414] border-white/[0.04]/50 hover:border-white/[0.04]"
                      : "bg-white border-slate-200 hover:border-slate-300"
                  )}
                >
                  <div className={`p-2.5 bg-gradient-to-br ${card.color} rounded-xl w-fit mb-3`}>
                    <card.icon className="w-5 h-5 text-white" />
                  </div>
                  <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-zinc-500")}>{card.label}</p>
                  <p className={cn("text-xl font-bold mt-0.5", isDark ? "text-white" : "text-slate-900")}>{card.value}</p>
                </div>
              ))}
            </div>

            {/* ── Admin menu (quick links to sub-pages) ─────────────── */}
            <div className="mt-4">
              <h2 className={cn("text-sm font-semibold mb-2", isDark ? "text-white" : "text-slate-900")}>
                Admin Menu
              </h2>
              <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
                {adminLinks.map((link) => (
                  <Link
                    key={link.href}
                    to={link.href}
                    className={cn(
                      "flex items-start gap-3 rounded-xl border p-4 transition-colors",
                      isDark
                        ? "bg-[#141414] border-white/[0.04]/50 hover:border-white/[0.04] hover:bg-[#1A1A1A]/60"
                        : "bg-white border-slate-200 hover:border-slate-300 hover:bg-slate-50"
                    )}
                  >
                    <div className={`p-2.5 bg-gradient-to-br ${link.color} rounded-xl w-fit flex-shrink-0`}>
                      <link.icon className="w-5 h-5 text-white" />
                    </div>
                    <div className="min-w-0">
                      <p className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}>
                        {link.label}
                      </p>
                      <p className={cn("text-xs mt-0.5", isDark ? "text-zinc-400" : "text-zinc-500")}>
                        {link.desc}
                      </p>
                    </div>
                  </Link>
                ))}
              </div>
            </div>

            <div className="grid grid-cols-1 lg:grid-cols-2 gap-4 mt-4">
              {/* ── System storage ─────────────────────────────────── */}
              <div className={cn("rounded-xl border p-4", isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200")}>
                <div className="flex items-center gap-2 mb-3">
                  <div className="p-2 bg-gradient-to-br from-purple-500 to-purple-600 rounded-xl w-fit">
                    <HardDrive className="w-5 h-5 text-white" />
                  </div>
                  <div>
                    <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-zinc-500")}>System Storage</p>
                    <p className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}>
                      {formatFileSize(sysUsed)} / {formatFileSize(sysLimit)}
                    </p>
                  </div>
                </div>
                <div className={cn("h-2 rounded-full overflow-hidden", isDark ? "bg-[#1A1A1A]" : "bg-slate-100")}>
                  <div
                    className={cn(
                      "h-full transition-all duration-300",
                      sysPercent > 90 ? "bg-red-500" : sysPercent > 70 ? "bg-yellow-500" : "bg-purple-500"
                    )}
                    style={{ width: `${sysPercent}%` }}
                  />
                </div>
                <p className={cn("text-xs mt-2", isDark ? "text-zinc-400" : "text-zinc-500")}>
                  Provisioned quota (sum of all users) · {sysPercent.toFixed(1)}% used ·{" "}
                  {formatFileSize(Math.max(sysLimit - sysUsed, 0))} free
                </p>

                {host && (
                  <>
                    <div className={cn("my-3 border-t", isDark ? "border-white/[0.04]/50" : "border-slate-200")} />
                    <div className="flex items-center gap-2 mb-2">
                      <Server className={cn("w-4 h-4", isDark ? "text-emerald-400" : "text-emerald-500")} />
                      <div className="flex-1 min-w-0">
                        <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-zinc-500")}>Host disk</p>
                        <p className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}>
                          {formatFileSize(host.used)} / {formatFileSize(host.total)}
                        </p>
                      </div>
                    </div>
                    <div className={cn("h-2 rounded-full overflow-hidden", isDark ? "bg-[#1A1A1A]" : "bg-slate-100")}>
                      <div
                        className={cn(
                          "h-full transition-all duration-300",
                          hostPercent > 90 ? "bg-red-500" : hostPercent > 70 ? "bg-yellow-500" : "bg-emerald-500"
                        )}
                        style={{ width: `${hostPercent}%` }}
                      />
                    </div>
                    <p className={cn("text-xs mt-2", isDark ? "text-zinc-400" : "text-zinc-500")}>
                      {hostPercent.toFixed(1)}% used · {formatFileSize(host.free)} free ·{" "}
                      <span className="font-mono text-[10px] break-all">{host.mountPath}</span>
                    </p>
                  </>
                )}
              </div>

              {/* ── System status ──────────────────────────────────── */}
              <div className={cn("rounded-xl border p-4", isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200")}>
                <div className="flex items-center gap-2 mb-3">
                  <div className="p-2 bg-gradient-to-br from-emerald-500 to-emerald-600 rounded-xl w-fit">
                    <Activity className="w-5 h-5 text-white" />
                  </div>
                  <p className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}>System Status</p>
                </div>
                <div className="space-y-2 text-sm">
                  <div className="flex items-center justify-between">
                    <span className={cn("flex items-center gap-2", isDark ? "text-zinc-400" : "text-zinc-500")}>
                      <Database className="w-3.5 h-3.5" /> Database
                    </span>
                    <span className={cn("flex items-center gap-1.5 font-medium", stats?.dbStatus === "ok" ? "text-emerald-500" : "text-red-500")}>
                      <span className={cn("w-1.5 h-1.5 rounded-full", stats?.dbStatus === "ok" ? "bg-emerald-500" : "bg-red-500")} />
                      {stats?.dbStatus === "ok" ? "Online" : "Offline"}
                    </span>
                  </div>
                  <div className="flex items-center justify-between">
                    <span className={cn("flex items-center gap-2", isDark ? "text-zinc-400" : "text-zinc-500")}>
                      <Activity className="w-3.5 h-3.5" /> Uptime
                    </span>
                    <span className={cn("font-medium tabular-nums", isDark ? "text-zinc-200" : "text-zinc-300")}>
                      {formatUptime(stats?.uptimeSeconds ?? 0)}
                    </span>
                  </div>
                  <div className="flex items-center justify-between">
                    <span className={cn("flex items-center gap-2", isDark ? "text-zinc-400" : "text-zinc-500")}>
                      <Users className="w-3.5 h-3.5" /> Active users
                    </span>
                    <span className={cn("font-medium tabular-nums", isDark ? "text-zinc-200" : "text-zinc-300")}>
                      {stats?.activeUsers ?? 0} / {stats?.totalUsers ?? 0}
                    </span>
                  </div>
                  <div className="flex items-center justify-between">
                    <span className={cn("flex items-center gap-2", isDark ? "text-zinc-400" : "text-zinc-500")}>
                      <Share2 className="w-3.5 h-3.5" /> Active shares
                    </span>
                    <span className={cn("font-medium tabular-nums", isDark ? "text-zinc-200" : "text-zinc-300")}>
                      {stats?.totalShares ?? 0}
                    </span>
                  </div>
                </div>
              </div>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
