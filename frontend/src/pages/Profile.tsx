
import { useState, useEffect, useCallback } from "react";
import { Header } from "@/components/layout/header";
import { useTheme } from "@/components/providers/theme-provider";
import { useToast } from "@/components/providers/toast-provider";
import { cn, formatFileSize } from "@/lib/utils";
import { Upload, Save, Trash2, Lock, Eye, EyeOff, Check, X, Cloud, RefreshCw } from "lucide-react";

interface UserProfile {
  id: string;
  email: string;
  fullName: string | null;
  avatarPath: string | null;
  role: string;
  storageLimit: bigint;
  storageUsed: bigint;
}

export default function ProfilePage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";

  const [user, setUser] = useState<UserProfile | null>(null);
  const [fullName, setFullName] = useState("");
  const [currentPassword, setCurrentPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [isSaving, setIsSaving] = useState(false);
  const { toast } = useToast();
  const [showCurrentPassword, setShowCurrentPassword] = useState(false);
  const [showNewPassword, setShowNewPassword] = useState(false);
  const [showConfirmPassword, setShowConfirmPassword] = useState(false);
  const [googleStatus, setGoogleStatus] = useState<{ configured: boolean; connected: boolean; accountEmail?: string | null } | null>(null);
  const [connectingGoogle, setConnectingGoogle] = useState(false);

  const fetchUser = useCallback(async () => {
    try {
      const res = await fetch("/api/auth/me");
      const data = await res.json();
      if (data.success) {
        setUser(data.data.user);
        setFullName(data.data.user.fullName || "");
      }
    } catch {
      console.error("Failed to fetch user");
    }
  }, []);

  useEffect(() => {
    fetchUser();
    fetch("/api/calendar/google/status", { credentials: "include" })
      .then(r => r.json())
      .then(d => { if (d.success) setGoogleStatus(d.data); })
      .catch(() => {});
  }, [fetchUser]);

  const storageUsed = Number(user?.storageUsed || 0);
  const storageLimit = Number(user?.storageLimit || 5368709120);
  const storagePercentage = (storageUsed / storageLimit) * 100;

  const connectGoogle = async () => {
    setConnectingGoogle(true);
    const res = await fetch("/api/calendar/google/connect", { credentials: "include" })
      .then(r => r.json())
      .catch(() => ({ success: false, error: "Gagal membuka Google OAuth" }));
    setConnectingGoogle(false);
    if (!res.success) {
      toast.error("Google Calendar", res.error || "OAuth belum dikonfigurasi");
      return;
    }
    window.location.assign(res.data.authorizationUrl);
  };

  const disconnectGoogle = async () => {
    const res = await fetch("/api/calendar/google", { method: "DELETE", credentials: "include" })
      .then(r => r.json())
      .catch(() => ({ success: false }));
    if (res.success) {
      setGoogleStatus(prev => ({ ...(prev || { configured: true, connected: false }), connected: false, accountEmail: null }));
      toast.success("Google Calendar diputus", "Sinkronisasi Google dihentikan.");
    }
  };

  const handleSaveProfile = async () => {
    setIsSaving(true);
    try {
      const res = await fetch("/api/profile", {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ fullName }),
      });
      const data = await res.json();
      if (data.success) {
        setUser((prev) => (prev ? { ...prev, ...data.data } : prev));
        toast.success("Profile updated", "Your info has been saved.");
      } else {
        toast.error("Failed to update profile", data.error);
      }
    } catch {
      toast.error("Failed to update profile", "Please check your connection and try again.");
    } finally {
      setIsSaving(false);
    }
  };

  const handleChangePassword = async () => {
    if (!currentPassword || !newPassword) {
      toast.error("Incomplete fields", "Fill in all password fields.");
      return;
    }
    if (newPassword !== confirmPassword) {
      toast.error("Passwords do not match", "New password and confirmation must match.");
      return;
    }
    if (newPassword.length < 6) {
      toast.error("Password too short", "Password must be at least 6 characters.");
      return;
    }

    setIsSaving(true);
    try {
      const res = await fetch("/api/profile", {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ currentPassword, newPassword }),
      });
      const data = await res.json();
      if (data.success) {
        setCurrentPassword("");
        setNewPassword("");
        setConfirmPassword("");
        toast.success("Password changed", "Use your new password on next login.");
      } else {
        toast.error("Failed to change password", data.error);
      }
    } catch {
      toast.error("Failed to change password", "Please check your connection and try again.");
    } finally {
      setIsSaving(false);
    }
  };

  const handleAvatarUpload = async (file: File) => {
    const formData = new FormData();
    formData.append("file", file);
    try {
      const res = await fetch("/api/profile/avatar", { method: "POST", body: formData });
      const data = await res.json();
      if (data.success) {
        setUser((prev) => (prev ? { ...prev, avatarPath: data.data.avatarPath } : prev));
        toast.success("Avatar updated");
      } else {
        toast.error("Failed to upload avatar", data.error);
      }
    } catch {
      toast.error("Failed to upload avatar", "Please check your connection and try again.");
    }
  };

  const handleAvatarDelete = async () => {
    try {
      const res = await fetch("/api/profile/avatar", { method: "DELETE" });
      const data = await res.json();
      if (data.success) {
        setUser((prev) => (prev ? { ...prev, avatarPath: null } : prev));
        toast.success("Avatar removed");
      }
    } catch {
      toast.error("Failed to remove avatar", "Please check your connection and try again.");
    }
  };

  if (!user) {
    return (
      <div className="h-full flex flex-col">
        <Header title="My Profile" showActions={false} />
        <div className="flex-1 overflow-auto p-6">
          <div className="max-w-2xl mx-auto space-y-6">
            {[1, 2, 3].map((i) => (
              <div
                key={i}
                className={cn(
                  "h-40 rounded-lg animate-pulse",
                  isDark ? "bg-[#1A1A1A]" : "bg-slate-100"
                )}
              />
            ))}
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="h-full flex flex-col">
      <Header title="My Profile" showActions={false} />
      <div className="flex-1 overflow-auto p-6">
        <div className="max-w-6xl mx-auto grid grid-cols-1 lg:grid-cols-2 gap-6">
          {/* LEFT COLUMN */}
          <div className="space-y-6">
            {/* Avatar Section */}
            <Section title="Avatar" isDark={isDark}>
              <div className="flex flex-col items-center gap-4">
                <div className="relative">
                  <div
                    className={cn(
                      "w-24 h-24 rounded-full flex items-center justify-center overflow-hidden",
                      isDark ? "bg-[#232323]" : "bg-slate-100"
                    )}
                  >
                    {user.avatarPath ? (
                      <img
                        src={user.avatarPath}
                        alt="Avatar"
                        className="w-full h-full object-cover"
                      />
                    ) : (
                      <span className="text-4xl font-bold text-white bg-gradient-to-br from-green-500 to-teal-600 w-full h-full flex items-center justify-center">
                        {user.fullName
                          ? user.fullName.charAt(0).toUpperCase()
                          : user.email.charAt(0).toUpperCase()}
                      </span>
                    )}
                  </div>
                </div>
                <div className="flex gap-2 w-full">
                  <label
                    className={cn(
                      "flex-1 flex items-center justify-center gap-2 px-3 py-2 text-sm rounded-lg border cursor-pointer transition-colors",
                      isDark
                        ? "border-white/[0.04] text-zinc-300 hover:bg-[#232323]"
                        : "border-slate-300 text-zinc-400 hover:bg-slate-50"
                    )}
                  >
                    <Upload className="w-4 h-4" />
                    Upload
                    <input
                      type="file"
                      accept="image/png,image/jpeg,image/webp"
                      className="hidden"
                      onChange={(e) => {
                        const file = e.target.files?.[0];
                        if (file) handleAvatarUpload(file);
                      }}
                    />
                  </label>
                  {user.avatarPath && (
                    <button
                      onClick={handleAvatarDelete}
                      className={cn(
                        "flex items-center justify-center gap-2 px-3 py-2 text-sm rounded-lg border transition-colors",
                        isDark
                          ? "border-white/[0.04] text-red-400 hover:bg-[#232323]"
                          : "border-slate-300 text-red-500 hover:bg-slate-50"
                      )}
                    >
                      <Trash2 className="w-4 h-4" />
                    </button>
                  )}
                </div>
              </div>
            </Section>

            {/* Info Section */}
            <Section title="Information" isDark={isDark}>
              <Field label="Full Name" isDark={isDark}>
                <input
                  type="text"
                  value={fullName}
                  onChange={(e) => setFullName(e.target.value)}
                  placeholder="Your name"
                  className={cn(
                    "w-full px-3 py-2 text-sm rounded-lg border focus:outline-none focus:ring-2 focus:ring-blue-500",
                    isDark
                      ? "bg-[#232323] border-white/[0.04] text-white placeholder:text-zinc-500"
                      : "bg-white border-slate-300 text-slate-900 placeholder:text-zinc-400"
                  )}
                />
              </Field>
              <Field label="Email" isDark={isDark}>
                <input
                  type="email"
                  value={user.email}
                  disabled
                  className={cn(
                    "w-full px-3 py-2 text-sm rounded-lg border cursor-not-allowed",
                    isDark
                      ? "bg-[#1A1A1A] border-white/[0.04] text-zinc-400"
                      : "bg-slate-50 border-slate-200 text-zinc-500"
                  )}
                />
              </Field>
              <button
                onClick={handleSaveProfile}
                disabled={isSaving}
                className={cn(
                  "w-full flex items-center justify-center gap-2 px-4 py-2 text-sm font-medium text-white rounded-lg transition-colors",
                  isSaving
                    ? "bg-blue-400 cursor-not-allowed"
                    : "bg-blue-600 hover:bg-blue-700"
                )}
              >
                <Save className="w-4 h-4" />
                {isSaving ? "Saving..." : "Save Info"}
              </button>
            </Section>

            {/* Storage Section */}
            <Section title="Storage" isDark={isDark}>
              <div className="space-y-3">
                <div className="flex justify-between text-sm">
                  <span className={isDark ? "text-zinc-400" : "text-zinc-500"}>
                    {formatFileSize(storageUsed)} used
                  </span>
                  <span className={isDark ? "text-zinc-400" : "text-zinc-500"}>
                    {formatFileSize(storageLimit)} total
                  </span>
                </div>
                <div
                  className={cn(
                    "h-2.5 rounded-full overflow-hidden",
                    isDark ? "bg-[#232323]" : "bg-slate-200"
                  )}
                >
                  <div
                    className={cn(
                      "h-full transition-all duration-300",
                      storagePercentage > 90
                        ? "bg-red-500"
                        : storagePercentage > 70
                        ? "bg-yellow-500"
                        : "bg-blue-500"
                    )}
                    style={{ width: `${Math.min(storagePercentage, 100)}%` }}
                  />
                </div>
              </div>
            </Section>
          </div>

          {/* RIGHT COLUMN */}
          <div className="space-y-6">
            <Section title="Google Calendar" isDark={isDark}>
              <div className={cn("rounded-xl border p-4", isDark ? "border-white/[0.06] bg-[#232323]" : "border-slate-200 bg-slate-50")}>
                <div className="flex items-start gap-3">
                  <div className={cn("w-10 h-10 rounded-lg flex items-center justify-center", isDark ? "bg-blue-500/15 text-blue-400" : "bg-blue-100 text-blue-600")}>
                    <Cloud className="w-5 h-5" />
                  </div>
                  <div className="min-w-0 flex-1">
                    <p className="text-sm font-medium">Akun Google</p>
                    {googleStatus?.connected ? (
                      <p className="mt-1 text-xs text-green-500 truncate">Terhubung{googleStatus.accountEmail ? `: ${googleStatus.accountEmail}` : ""}</p>
                    ) : googleStatus?.configured === false ? (
                      <p className="mt-1 text-xs text-amber-500">OAuth Google belum dikonfigurasi oleh admin.</p>
                    ) : (
                      <p className="mt-1 text-xs opacity-60">Belum terhubung. Login sekali untuk sinkronisasi.</p>
                    )}
                  </div>
                </div>

                {googleStatus?.connected ? (
                  <div className="mt-4 grid grid-cols-2 gap-2">
                    <button onClick={async () => { const r = await fetch('/api/calendar/google/sync', { method: 'POST', credentials: 'include' }).then(v => v.json()).catch(() => ({ success: false, error: 'Sync gagal' })); if (r.success) toast.success('Google sinkron', `${r.data.importedCalendars} kalender, ${r.data.importedEvents} event diperbarui.`); else toast.error('Sinkronisasi gagal', r.error); }} className="h-10 rounded-lg bg-blue-600 hover:bg-blue-700 text-white text-sm font-medium flex items-center justify-center gap-2"><RefreshCw className="w-4 h-4"/>Sync Now</button>
                    <button onClick={disconnectGoogle} className="h-10 rounded-lg border border-red-500/30 text-red-500 hover:bg-red-500/10 text-sm font-medium">Putuskan</button>
                  </div>
                ) : (
                  <button
                    onClick={connectGoogle}
                    disabled={connectingGoogle || googleStatus?.configured === false}
                    className="mt-4 w-full h-10 rounded-lg bg-blue-600 disabled:opacity-40 hover:bg-blue-700 text-white text-sm font-medium flex items-center justify-center gap-2"
                  >
                    {connectingGoogle ? <RefreshCw className="w-4 h-4 animate-spin" /> : <Cloud className="w-4 h-4" />}
                    {googleStatus?.configured === false ? "OAuth belum disetel" : "Connect Google"}
                  </button>
                )}
              </div>
            </Section>

            {/* Password Section */}
            <Section title="Change Password" isDark={isDark}>
              <Field label="Current Password" isDark={isDark}>
                <div className="relative">
                  <input
                    type={showCurrentPassword ? "text" : "password"}
                    value={currentPassword}
                    onChange={(e) => setCurrentPassword(e.target.value)}
                    placeholder="Current password"
                    className={cn(
                      "w-full px-3 py-2 pr-10 text-sm rounded-lg border focus:outline-none focus:ring-2 focus:ring-blue-500",
                      isDark
                        ? "bg-[#232323] border-white/[0.04] text-white placeholder:text-zinc-500"
                        : "bg-white border-slate-300 text-slate-900 placeholder:text-zinc-400"
                    )}
                  />
                  <button
                    type="button"
                    onClick={() => setShowCurrentPassword(!showCurrentPassword)}
                    className={cn(
                      "absolute right-2 top-1/2 -translate-y-1/2 p-1 rounded-md transition-colors",
                      isDark ? "text-zinc-400 hover:text-zinc-300" : "text-zinc-500 hover:text-zinc-400"
                    )}
                  >
                    {showCurrentPassword ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                  </button>
                </div>
              </Field>
              <Field label="New Password" isDark={isDark}>
                <div className="relative">
                  <input
                    type={showNewPassword ? "text" : "password"}
                    value={newPassword}
                    onChange={(e) => setNewPassword(e.target.value)}
                    placeholder="New password (min. 6 characters)"
                    className={cn(
                      "w-full px-3 py-2 pr-10 text-sm rounded-lg border focus:outline-none focus:ring-2 focus:ring-blue-500",
                      isDark
                        ? "bg-[#232323] border-white/[0.04] text-white placeholder:text-zinc-500"
                        : "bg-white border-slate-300 text-slate-900 placeholder:text-zinc-400"
                    )}
                  />
                  <button
                    type="button"
                    onClick={() => setShowNewPassword(!showNewPassword)}
                    className={cn(
                      "absolute right-2 top-1/2 -translate-y-1/2 p-1 rounded-md transition-colors",
                      isDark ? "text-zinc-400 hover:text-zinc-300" : "text-zinc-500 hover:text-zinc-400"
                    )}
                  >
                    {showNewPassword ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                  </button>
                </div>
              </Field>
              <Field label="Confirm New Password" isDark={isDark}>
                <div className="relative">
                  <input
                    type={showConfirmPassword ? "text" : "password"}
                    value={confirmPassword}
                    onChange={(e) => setConfirmPassword(e.target.value)}
                    placeholder="Confirm new password"
                    className={cn(
                      "w-full px-3 py-2 pr-10 text-sm rounded-lg border focus:outline-none focus:ring-2 focus:ring-blue-500",
                      confirmPassword &&
                        (newPassword === confirmPassword
                          ? "border-green-500 focus:ring-green-500"
                          : "border-red-500 focus:ring-red-500"),
                      isDark
                        ? "bg-[#232323] text-white placeholder:text-zinc-500"
                        : "bg-white text-slate-900 placeholder:text-zinc-400",
                      !confirmPassword && (isDark ? "border-white/[0.04]" : "border-slate-300")
                    )}
                  />
                  <button
                    type="button"
                    onClick={() => setShowConfirmPassword(!showConfirmPassword)}
                    className={cn(
                      "absolute right-2 top-1/2 -translate-y-1/2 p-1 rounded-md transition-colors",
                      isDark ? "text-zinc-400 hover:text-zinc-300" : "text-zinc-500 hover:text-zinc-400"
                    )}
                  >
                    {showConfirmPassword ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                  </button>
                </div>
                {confirmPassword && (
                  <p className={cn(
                    "flex items-center gap-1.5 mt-1.5 text-xs",
                    newPassword === confirmPassword ? "text-green-500" : "text-red-500"
                  )}>
                    {newPassword === confirmPassword ? (
                      <><Check className="w-3.5 h-3.5" /> Passwords match</>
                    ) : (
                      <><X className="w-3.5 h-3.5" /> Passwords do not match</>
                    )}
                  </p>
                )}
              </Field>
              <button
                onClick={handleChangePassword}
                disabled={isSaving}
                className={cn(
                  "w-full flex items-center justify-center gap-2 px-4 py-2 text-sm font-medium text-white rounded-lg transition-colors",
                  isSaving
                    ? "bg-blue-400 cursor-not-allowed"
                    : "bg-blue-600 hover:bg-blue-700"
                )}
              >
                <Lock className="w-4 h-4" />
                Change Password
              </button>
            </Section>

            {/* Connected Devices (Android) */}
            <ConnectedDevicesSection isDark={isDark} />
          </div>

        </div>
      </div>
    </div>
  );
}

function ConnectedDevicesSection({ isDark }: { isDark: boolean }) {
  const [devices, setDevices] = useState<any[]>([]);
  useEffect(() => {
    fetch("/api/user/tokens", { credentials: "include" })
      .then(r => r.json())
      .then(d => { if (d.success) setDevices(d.data.tokens); })
      .catch(() => {});
  }, []);
  const handleRevoke = async (id: string) => {
    await fetch(`/api/user/tokens?id=${id}`, { method: "DELETE", credentials: "include" });
    setDevices(devices.filter((d: any) => d.id !== id));
  };
  return (
    <Section title="Connected Devices" isDark={isDark}>
      <p className={cn("text-xs mb-3", isDark ? "text-zinc-400" : "text-zinc-500")}>
        Akun ini terhubung ke {devices.length} smartphone. Login di Android pakai <span className="font-mono text-[11px]">Server URL + Email + Password</span> akan muncul di sini.
      </p>
      {devices.length === 0 ? (
        <p className={cn("text-xs text-zinc-500 text-center py-3 border border-dashed rounded-lg", isDark ? "border-white/[0.06]" : "border-slate-300")}>Belum ada device terhubung</p>
      ) : (
        <div className="space-y-2">
          {devices.map((d: any) => (
            <div key={d.id} className={cn("flex items-center justify-between p-3 rounded-lg border", isDark ? "bg-[#1A1A1A] border-white/[0.04]" : "bg-slate-50 border-slate-200")}>
              <div>
                <p className={cn("text-sm font-medium flex items-center gap-2", isDark ? "text-white" : "text-slate-900")}>📱 {d.name} <span className={cn("text-[10px] px-1.5 py-0.5 rounded", isDark ? "bg-white/10 text-zinc-400" : "bg-slate-200 text-zinc-600")}>{d.prefix}...</span></p>
                <p className="text-xs text-zinc-500">Last used: {d.lastUsedAt ? new Date(d.lastUsedAt).toLocaleString() : "Belum pernah"} • {d.scopes}</p>
              </div>
              <button onClick={() => handleRevoke(d.id)} className={cn("p-1.5 rounded-lg", isDark ? "text-zinc-400 hover:text-red-400 hover:bg-[#232323]" : "text-zinc-500 hover:text-red-500 hover:bg-slate-100")}><Trash2 className="w-4 h-4" /></button>
            </div>
          ))}
        </div>
      )}
    </Section>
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
