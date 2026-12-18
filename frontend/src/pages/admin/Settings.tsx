//! Mirror `app/admin/settings/page.tsx` — pengaturan global admin.

import { useState, useEffect, useCallback } from "react";
import { Header } from "@/components/layout/header";
import { useTheme } from "@/components/providers/theme-provider";
import { useToast } from "@/components/providers/toast-provider";
import { cn } from "@/lib/utils";
import { Save } from "lucide-react";

interface Settings {
  maintenance_mode: string;
  maintenance_block_shares: string;
  default_storage_limit: string;
  sync_mode?: string;
  sync_poll_interval?: string;
  file_version_retention?: string;
  google_oauth_client_id?: string;
  google_oauth_client_secret?: string;
  google_oauth_redirect_uri?: string;
  google_oauth_enabled?: string;
  google_oauth_configured?: boolean;
}

export default function AdminSettingsPage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";

  const [settings, setSettings] = useState<Settings>({
    maintenance_mode: "0",
    maintenance_block_shares: "0",
    default_storage_limit: "5368709120",
  });
  const [isLoading, setIsLoading] = useState(true);
  const [isSaving, setIsSaving] = useState(false);
  const { toast } = useToast();

  const fetchSettings = useCallback(async () => {
    try {
      const res = await fetch("/api/admin/settings");
      const data = await res.json();
      if (data.success) {
        setSettings(data.data);
      }
    } catch (error) {
      console.error("Failed to fetch settings:", error);
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    fetchSettings();
  }, [fetchSettings]);

  const handleSave = async () => {
    setIsSaving(true);
    try {
      const res = await fetch("/api/admin/settings", {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          maintenance_mode: settings.maintenance_mode,
          maintenance_block_shares: settings.maintenance_block_shares,
          default_storage_limit: settings.default_storage_limit,
          sync_mode: settings.sync_mode || "server_wins",
          sync_poll_interval: settings.sync_poll_interval || "300",
          file_version_retention: settings.file_version_retention || "10",
          google_oauth_client_id: settings.google_oauth_client_id || "",
          google_oauth_client_secret: settings.google_oauth_client_secret || "",
          google_oauth_redirect_uri: settings.google_oauth_redirect_uri || "",
          google_oauth_enabled: settings.google_oauth_enabled || "1",
        }),
      });
      const data = await res.json();
      if (data.success) {
        toast.success("Settings saved", "Admin settings have been updated.");
      } else {
        toast.error("Failed to save settings", data.error);
      }
    } catch (error) {
      console.error("Failed to save settings:", error);
      toast.error("Failed to save settings", "Please check your connection and try again.");
    } finally {
      setIsSaving(false);
    }
  };

  const defaultStorageGB = (
    Number(settings.default_storage_limit) /
    1024 /
    1024 /
    1024
  ).toFixed(1);

  if (isLoading) {
    return (
      <div className="h-full flex flex-col">
        <Header title="Admin Settings" showActions={false} />
        <div className="flex-1 overflow-auto p-6">
          <div className="max-w-5xl mx-auto space-y-6">
            <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
              {[1, 2].map((i) => (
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
      <Header title="Admin Settings" showActions={false} />
      <div className="flex-1 overflow-auto p-6">
        <div className="max-w-5xl mx-auto space-y-6">
          <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
            {/* Left — Sync (device & token management lives in Profile → Connected Devices) */}
            <Section title="Sync" isDark={isDark}>
              <div className="space-y-3">
                <Field label="Sync Mode" isDark={isDark}>
                  <select
                    value={settings.sync_mode || "server_wins"}
                    onChange={(e) => setSettings(prev => ({ ...prev, sync_mode: e.target.value }))}
                    className={cn("w-full px-3 py-2 text-sm rounded-lg border", isDark ? "bg-[#232323] border-white/[0.04] text-white" : "bg-white border-slate-300 text-slate-900")}
                  >
                    <option value="server_wins">Server wins (default)</option>
                    <option value="keep_both">Keep both (duplicate)</option>
                  </select>
                </Field>
                <Field label="Polling Interval (seconds)" isDark={isDark}>
                  <input type="number" min="30" step="30" value={settings.sync_poll_interval || "300"} onChange={e => setSettings(prev => ({ ...prev, sync_poll_interval: e.target.value }))} className={cn("w-full px-3 py-2 text-sm rounded-lg border", isDark ? "bg-[#232323] border-white/[0.04] text-white" : "bg-white border-slate-300 text-slate-900")} />
                </Field>
                <Field label="File Version Retention (keep last N)" isDark={isDark}>
                  <input type="number" min="1" max="100" value={settings.file_version_retention || "10"} onChange={e => setSettings(prev => ({ ...prev, file_version_retention: e.target.value }))} className={cn("w-full px-3 py-2 text-sm rounded-lg border", isDark ? "bg-[#232323] border-white/[0.04] text-white" : "bg-white border-slate-300 text-slate-900")} />
                </Field>
              </div>
            </Section>

            {/* Right — Google OAuth + Maintenance + Defaults */}
            <div className="space-y-6">
              <Section title="Google Calendar OAuth" isDark={isDark}>
                <div className="space-y-3">
                  <div className={cn("rounded-lg border px-3 py-2 text-xs", settings.google_oauth_configured ? "border-green-500/30 bg-green-500/10 text-green-500" : "border-amber-500/30 bg-amber-500/10 text-amber-500")}>
                    {settings.google_oauth_configured ? "Google OAuth configured — user accounts dapat Connect." : "Belum dikonfigurasi — isi Client ID dan Client Secret."}
                  </div>
                  <Field label="Google OAuth Client ID" isDark={isDark}>
                    <input
                      value={settings.google_oauth_client_id || ""}
                      onChange={e => setSettings(prev => ({ ...prev, google_oauth_client_id: e.target.value }))}
                      placeholder="xxx.apps.googleusercontent.com"
                      className={cn("w-full px-3 py-2 text-sm rounded-lg border", isDark ? "bg-[#232323] border-white/[0.04] text-white" : "bg-white border-slate-300 text-slate-900")}
                    />
                  </Field>
                  <Field label="Google OAuth Client Secret" isDark={isDark}>
                    <input
                      type="password"
                      value={settings.google_oauth_client_secret || ""}
                      onChange={e => setSettings(prev => ({ ...prev, google_oauth_client_secret: e.target.value }))}
                      placeholder={settings.google_oauth_configured ? "Secret tersimpan — kosongkan agar tidak berubah" : "GOCSPX-..."}
                      className={cn("w-full px-3 py-2 text-sm rounded-lg border", isDark ? "bg-[#232323] border-white/[0.04] text-white" : "bg-white border-slate-300 text-slate-900")}
                    />
                  </Field>
                  <Field label="OAuth Redirect URI" isDark={isDark}>
                    <input
                      value={settings.google_oauth_redirect_uri || "http://localhost:2713/api/calendar/google/callback"}
                      onChange={e => setSettings(prev => ({ ...prev, google_oauth_redirect_uri: e.target.value }))}
                      className={cn("w-full px-3 py-2 text-sm rounded-lg border", isDark ? "bg-[#232323] border-white/[0.04] text-white" : "bg-white border-slate-300 text-slate-900")}
                    />
                  </Field>
                  <p className={cn("text-xs", isDark ? "text-zinc-500" : "text-slate-500")}>Tambahkan Redirect URI yang sama persis pada Google Cloud → Credentials → OAuth client.</p>
                </div>
              </Section>
              <Section title="Maintenance" isDark={isDark}>
                {/* Toggle 1 — Maintenance Mode */}
                <div className="flex items-center justify-between gap-4">
                  <div className="min-w-0 flex-1">
                    <p
                      className={cn(
                        "text-sm font-medium",
                        isDark ? "text-white" : "text-slate-900"
                      )}
                    >
                      Maintenance Mode
                    </p>
                    <p
                      className={cn(
                        "text-xs mt-0.5",
                        isDark ? "text-zinc-400" : "text-zinc-500"
                      )}
                    >
                      Block non-admin users from accessing the dashboard
                    </p>
                  </div>
                  <button
                    onClick={() =>
                      setSettings((prev) => ({
                        ...prev,
                        maintenance_mode:
                          prev.maintenance_mode === "1" ? "0" : "1",
                      }))
                    }
                    className={cn(
                      "shrink-0 relative w-11 h-6 rounded-full transition-colors",
                      settings.maintenance_mode === "1"
                        ? "bg-blue-600"
                        : isDark
                        ? "bg-zinc-700"
                        : "bg-slate-300"
                    )}
                  >
                    <div
                      className={cn(
                        "absolute top-0.5 left-0.5 w-5 h-5 rounded-full bg-white transition-transform",
                        settings.maintenance_mode === "1" && "translate-x-5"
                      )}
                    />
                  </button>
                </div>

                {/* Toggle 2 — Block Share Links */}
                <div className="flex items-center justify-between gap-4 mt-4">
                  <div className="min-w-0 flex-1">
                    <p
                      className={cn(
                        "text-sm font-medium",
                        isDark ? "text-white" : "text-slate-900"
                      )}
                    >
                      Block Share Links
                    </p>
                    <p
                      className={cn(
                        "text-xs mt-0.5",
                        isDark ? "text-zinc-400" : "text-zinc-500"
                      )}
                    >
                      When ON, shared links are also blocked. When OFF, shared
                      links stay active even during maintenance.
                    </p>
                  </div>
                  <button
                    onClick={() =>
                      setSettings((prev) => ({
                        ...prev,
                        maintenance_block_shares:
                          prev.maintenance_block_shares === "1" ? "0" : "1",
                      }))
                    }
                    className={cn(
                      "shrink-0 relative w-11 h-6 rounded-full transition-colors",
                      settings.maintenance_block_shares === "1"
                        ? "bg-blue-600"
                        : isDark
                        ? "bg-zinc-700"
                        : "bg-slate-300"
                    )}
                  >
                    <div
                      className={cn(
                        "absolute top-0.5 left-0.5 w-5 h-5 rounded-full bg-white transition-transform",
                        settings.maintenance_block_shares === "1" &&
                          "translate-x-5"
                      )}
                    />
                  </button>
                </div>
              </Section>

              <Section title="Defaults" isDark={isDark}>
                <Field
                  label="Default Storage Limit (per new user)"
                  isDark={isDark}
                >
                  <div className="flex items-center gap-2">
                    <input
                      type="number"
                      min="0.1"
                      step="0.1"
                      value={defaultStorageGB}
                      onChange={(e) => {
                        const gb = parseFloat(e.target.value) || 1;
                        setSettings((prev) => ({
                          ...prev,
                          default_storage_limit: String(
                            gb * 1024 * 1024 * 1024
                          ),
                        }));
                      }}
                      className={cn(
                        "w-24 px-3 py-2 text-sm rounded-lg border focus:outline-none focus:ring-2 focus:ring-blue-500",
                        isDark
                          ? "bg-[#232323] border-white/[0.04] text-white"
                          : "bg-white border-slate-300 text-slate-900"
                      )}
                    />
                    <span
                      className={cn(
                        "text-sm",
                        isDark ? "text-zinc-400" : "text-zinc-500"
                      )}
                    >
                      GB
                    </span>
                  </div>
                </Field>
              </Section>
            </div>
          </div>

          {/* Save */}
          <button
            onClick={handleSave}
            disabled={isSaving}
            className={cn(
              "flex items-center gap-2 px-4 py-2 text-sm font-medium text-white rounded-lg transition-colors",
              isSaving
                ? "bg-blue-400 cursor-not-allowed"
                : "bg-blue-600 hover:bg-blue-700"
            )}
          >
            <Save className="w-4 h-4" />
            {isSaving ? "Saving..." : "Save Settings"}
          </button>
        </div>
      </div>
    </div>
  );
}

/* ─── Sub-components ─── */

function Section({
  title,
  isDark,
  children,
}: {
  title: string;
  isDark: boolean;
  children: React.ReactNode;
}) {
  return (
    <div
      className={cn(
        "rounded-xl border p-5",
        isDark ? "bg-[#141414] border-white/[0.04]" : "bg-white border-slate-200"
      )}
    >
      <h2
        className={cn(
          "text-sm font-semibold mb-4",
          isDark ? "text-white" : "text-slate-900"
        )}
      >
        {title}
      </h2>
      <div className="space-y-4">{children}</div>
    </div>
  );
}

function Field({
  label,
  isDark,
  children,
}: {
  label: string;
  isDark: boolean;
  children: React.ReactNode;
}) {
  return (
    <div>
      <label
        className={cn(
          "block text-sm font-medium mb-1.5",
          isDark ? "text-zinc-300" : "text-zinc-700"
        )}
      >
        {label}
      </label>
      {children}
    </div>
  );
}
