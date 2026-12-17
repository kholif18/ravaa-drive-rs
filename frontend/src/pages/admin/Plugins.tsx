//! Mirror `app/admin/plugins/page.tsx` — sakelar plugin global admin.

import { useState, useEffect, useCallback } from "react";
import { Header } from "@/components/layout/header";
import { useTheme } from "@/components/providers/theme-provider";
import { useToast } from "@/components/providers/toast-provider";
import { cn } from "@/lib/utils";
import {
  Puzzle,
  Info,
  Check,
  X,
} from "lucide-react";

interface PluginInfo {
  id: string;
  name: string;
  version: string;
  description: string;
  enabled: boolean;
  category?: string;
  author?: string;
}

interface PluginStats {
  total: number;
  enabled: number;
  disabled: number;
}

export default function AdminPluginsPage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const { toast } = useToast();

  const [plugins, setPlugins] = useState<PluginInfo[]>([]);
  const [stats, setStats] = useState<PluginStats>({ total: 0, enabled: 0, disabled: 0 });
  const [isLoading, setIsLoading] = useState(true);
  const [isToggling, setIsToggling] = useState<string | null>(null);
  const [selectedPlugin, setSelectedPlugin] = useState<PluginInfo | null>(null);

  const fetchPlugins = useCallback(async () => {
    try {
      const res = await fetch("/api/admin/plugins");
      const data = await res.json();
      if (data.success) {
        setPlugins(data.data.plugins);
        setStats(data.data.stats);
      }
    } catch (error) {
      console.error("Failed to fetch plugins:", error);
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    fetchPlugins();
  }, [fetchPlugins]);

  const togglePlugin = async (pluginId: string, enabled: boolean) => {
    setIsToggling(pluginId);
    try {
      const res = await fetch("/api/admin/plugins", {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ pluginId, enabled }),
      });
      const data = await res.json();
      if (data.success) {
        const plugin = plugins.find((p) => p.id === pluginId);
        toast.success(
          enabled ? "Plugin enabled" : "Plugin disabled",
          plugin ? `"${plugin.name}" has been ${enabled ? "enabled" : "disabled"}.` : undefined
        );
        fetchPlugins();
      } else {
        toast.error("Failed to toggle plugin", data.error);
      }
    } catch (error) {
      console.error("Failed to toggle plugin:", error);
      toast.error("Failed to toggle plugin", "Please check your connection and try again.");
    } finally {
      setIsToggling(null);
    }
  };

  if (isLoading) {
    return (
      <div className="h-full flex flex-col">
        <Header title="Plugins" showActions={false} />
        <div className="flex-1 overflow-auto p-6">
          <div className="max-w-5xl mx-auto space-y-6">
            <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
              {[1, 2, 3].map((i) => (
                <div
                  key={i}
                  className={cn(
                    "h-48 rounded-xl animate-pulse",
                    isDark ? "bg-[#1A1A1A]" : "bg-slate-100"
                  )}
                />
              ))}
            </div>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="h-full flex flex-col">
      <Header title="Plugins" showActions={false} />
      <div className="flex-1 overflow-auto p-6">
        <div className="max-w-5xl mx-auto space-y-6">
          {/* Stats */}
          <div className="grid grid-cols-3 gap-4">
            <StatCard
              label="Total Plugins"
              value={stats.total}
              icon={<Puzzle className="w-5 h-5" />}
              isDark={isDark}
            />
            <StatCard
              label="Enabled"
              value={stats.enabled}
              icon={<Check className="w-5 h-5 text-green-500" />}
              isDark={isDark}
            />
            <StatCard
              label="Disabled"
              value={stats.disabled}
              icon={<X className="w-5 h-5 text-zinc-500" />}
              isDark={isDark}
            />
          </div>

          {/* Plugin List */}
          <div className="space-y-4">
            {plugins.length === 0 ? (
              <EmptyState isDark={isDark} />
            ) : (
              plugins.map((plugin) => (
                <PluginCard
                  key={plugin.id}
                  plugin={plugin}
                  isDark={isDark}
                  isToggling={isToggling === plugin.id}
                  onToggle={(enabled) => togglePlugin(plugin.id, enabled)}
                  onInfo={() => setSelectedPlugin(plugin)}
                />
              ))
            )}
          </div>
        </div>
      </div>

      {/* Plugin Info Modal */}
      {selectedPlugin && (
        <PluginInfoModal
          plugin={selectedPlugin}
          isDark={isDark}
          onClose={() => setSelectedPlugin(null)}
        />
      )}
    </div>
  );
}

/* ─── Sub-components ─── */

function StatCard({
  label,
  value,
  icon,
  isDark,
}: {
  label: string;
  value: number;
  icon: React.ReactNode;
  isDark: boolean;
}) {
  return (
    <div
      className={cn(
        "rounded-xl border p-4",
        isDark ? "bg-[#141414] border-white/[0.04]" : "bg-white border-slate-200"
      )}
    >
      <div className="flex items-center gap-3">
        <div
          className={cn(
            "p-2 rounded-lg",
            isDark ? "bg-[#1A1A1A]" : "bg-slate-100"
          )}
        >
          {icon}
        </div>
        <div>
          <p
            className={cn(
              "text-2xl font-bold",
              isDark ? "text-white" : "text-slate-900"
            )}
          >
            {value}
          </p>
          <p
            className={cn(
              "text-xs",
              isDark ? "text-zinc-400" : "text-zinc-500"
            )}
          >
            {label}
          </p>
        </div>
      </div>
    </div>
  );
}

function PluginCard({
  plugin,
  isDark,
  isToggling,
  onToggle,
  onInfo,
}: {
  plugin: PluginInfo;
  isDark: boolean;
  isToggling: boolean;
  onToggle: (enabled: boolean) => void;
  onInfo: () => void;
}) {
  return (
    <div
      className={cn(
        "rounded-xl border p-4 transition-all",
        isDark ? "bg-[#141414] border-white/[0.04]" : "bg-white border-slate-200",
        plugin.enabled && "ring-2 ring-blue-500/20"
      )}
    >
      <div className="flex items-start justify-between gap-4">
        <div className="flex-1 min-w-0">
          <div className="flex items-center gap-2">
            <div
              className={cn(
                "p-2 rounded-lg",
                isDark ? "bg-[#1A1A1A]" : "bg-slate-100"
              )}
            >
              <Puzzle className="w-5 h-5 text-blue-500" />
            </div>
            <div>
              <h3
                className={cn(
                  "font-medium",
                  isDark ? "text-white" : "text-slate-900"
                )}
              >
                {plugin.name}
              </h3>
              <p
                className={cn(
                  "text-xs",
                  isDark ? "text-zinc-400" : "text-zinc-500"
                )}
              >
                v{plugin.version}
                {plugin.author && ` • ${plugin.author}`}
              </p>
            </div>
          </div>
          <p
            className={cn(
              "text-sm mt-2 line-clamp-2",
              isDark ? "text-zinc-400" : "text-zinc-500"
            )}
          >
            {plugin.description}
          </p>
        </div>

        <div className="flex items-center gap-2">
          <button
            onClick={onInfo}
            className={cn(
              "p-2 rounded-lg transition-colors",
              isDark ? "hover:bg-[#1A1A1A]" : "hover:bg-slate-100"
            )}
            title="Plugin Info"
          >
            <Info className="w-4 h-4 text-zinc-400" />
          </button>
          <button
            onClick={() => onToggle(!plugin.enabled)}
            disabled={isToggling}
            className={cn(
              "shrink-0 relative w-11 h-6 rounded-full transition-colors",
              isToggling && "opacity-50 cursor-not-allowed",
              plugin.enabled
                ? "bg-blue-600"
                : isDark
                ? "bg-zinc-700"
                : "bg-slate-300"
            )}
          >
            <div
              className={cn(
                "absolute top-0.5 left-0.5 w-5 h-5 rounded-full bg-white transition-transform",
                plugin.enabled && "translate-x-5"
              )}
            />
          </button>
        </div>
      </div>
    </div>
  );
}

function EmptyState({ isDark }: { isDark: boolean }) {
  return (
    <div
      className={cn(
        "rounded-xl border p-8 text-center",
        isDark ? "bg-[#141414] border-white/[0.04]" : "bg-white border-slate-200"
      )}
    >
      <Puzzle
        className={cn(
          "w-12 h-12 mx-auto mb-4",
          isDark ? "text-zinc-400" : "text-zinc-300"
        )}
      />
      <h3
        className={cn(
          "text-lg font-medium mb-2",
          isDark ? "text-white" : "text-slate-900"
        )}
      >
        No plugins installed
      </h3>
      <p
        className={cn(
          "text-sm",
          isDark ? "text-zinc-400" : "text-zinc-500"
        )}
      >
        Install plugins to extend Ravaa Drive functionality.
      </p>
    </div>
  );
}

function PluginInfoModal({
  plugin,
  isDark,
  onClose,
}: {
  plugin: PluginInfo;
  isDark: boolean;
  onClose: () => void;
}) {
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center">
      <div className="absolute inset-0 bg-black/50" onClick={onClose} />
      <div
        className={cn(
          "relative w-full max-w-md rounded-xl border p-6 shadow-xl",
          isDark ? "bg-[#141414] border-white/[0.04]" : "bg-white border-slate-200"
        )}
      >
        <div className="flex items-center justify-between mb-4">
          <div className="flex items-center gap-3">
            <div
              className={cn(
                "p-2 rounded-lg",
                isDark ? "bg-[#1A1A1A]" : "bg-slate-100"
              )}
            >
              <Puzzle className="w-5 h-5 text-blue-500" />
            </div>
            <div>
              <h2
                className={cn(
                  "font-semibold",
                  isDark ? "text-white" : "text-slate-900"
                )}
              >
                {plugin.name}
              </h2>
              <p
                className={cn(
                  "text-xs",
                  isDark ? "text-zinc-400" : "text-zinc-500"
                )}
              >
                v{plugin.version}
              </p>
            </div>
          </div>
          <button
            onClick={onClose}
            className={cn(
              "p-2 rounded-lg transition-colors",
              isDark ? "hover:bg-[#1A1A1A]" : "hover:bg-slate-100"
            )}
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="space-y-4">
          <div>
            <p
              className={cn(
                "text-sm font-medium mb-1",
                isDark ? "text-zinc-300" : "text-zinc-300"
              )}
            >
              Description
            </p>
            <p
              className={cn(
                "text-sm",
                isDark ? "text-zinc-400" : "text-zinc-400"
              )}
            >
              {plugin.description}
            </p>
          </div>

          <div className="grid grid-cols-2 gap-4">
            <div>
              <p
                className={cn(
                  "text-sm font-medium mb-1",
                  isDark ? "text-zinc-300" : "text-zinc-300"
                )}
              >
                Status
              </p>
              <div className="flex items-center gap-2">
                {plugin.enabled ? (
                  <>
                    <Check className="w-4 h-4 text-green-500" />
                    <span
                      className={cn(
                        "text-sm",
                        isDark ? "text-zinc-400" : "text-zinc-400"
                      )}
                    >
                      Enabled
                    </span>
                  </>
                ) : (
                  <>
                    <X className="w-4 h-4 text-zinc-500" />
                    <span
                      className={cn(
                        "text-sm",
                        isDark ? "text-zinc-400" : "text-zinc-400"
                      )}
                    >
                      Disabled
                    </span>
                  </>
                )}
              </div>
            </div>

            {plugin.category && (
              <div>
                <p
                  className={cn(
                    "text-sm font-medium mb-1",
                    isDark ? "text-zinc-300" : "text-zinc-300"
                  )}
                >
                  Category
                </p>
                <p
                  className={cn(
                    "text-sm",
                    isDark ? "text-zinc-400" : "text-zinc-400"
                  )}
                >
                  {plugin.category}
                </p>
              </div>
            )}
          </div>
        </div>

        <div className="mt-6 flex justify-end">
          <button
            onClick={onClose}
            className={cn(
              "px-4 py-2 text-sm font-medium rounded-lg transition-colors",
              isDark
                ? "bg-[#1A1A1A] text-white hover:bg-[#232323]"
                : "bg-slate-100 text-white hover:bg-slate-200"
            )}
          >
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
