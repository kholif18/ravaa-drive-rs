//! Mirror `app/admin/users/page.tsx` — CRUD user admin.
//!
//! Catatan: `storageLimit`/`storageUsed` datang sebagai string (BigInt JSON
//! lama); `Number(...)` dipakai persis seperti kode lama.

import { useState, useEffect, useCallback } from "react";
import { Header } from "@/components/layout/header";
import { useToast } from "@/components/providers/toast-provider";
import { useTheme } from "@/components/providers/theme-provider";
import { Plus, Pencil, Trash2, Loader2, Eye, EyeOff } from "lucide-react";
import { cn, formatFileSize, formatDate } from "@/lib/utils";
import { Modal, ModalHeader, ModalBody, ModalFooter } from "@/components/ui/modal";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";

interface UserItem {
  id: string;
  email: string;
  fullName: string | null;
  role: string;
  storageLimit: string;
  storageUsed: string;
  isActive: boolean;
  createdAt: string;
  enabledPlugins?: { pluginId: string; enabled: boolean }[];
}

interface HeaderUser {
  fullName: string | null;
  email: string;
  role: string;
}

export default function AdminUsersPage() {
  const { toast } = useToast();
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const [users, setUsers] = useState<UserItem[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [showCreateModal, setShowCreateModal] = useState(false);
  const [editingUser, setEditingUser] = useState<UserItem | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<UserItem | null>(null);
  const [headerUser, setHeaderUser] = useState<HeaderUser | null>(null);

  useEffect(() => {
    fetch("/api/auth/me", { credentials: "include" })
      .then((r) => r.json())
      .then((d) => {
        if (d.success) setHeaderUser(d.data.user);
      })
      .catch(() => {});
  }, []);

  const fetchUsers = useCallback(async () => {
    try {
      const response = await fetch("/api/admin/users");
      const data = await response.json();
      if (data.success) {
        setUsers(data.data.users);
      }
    } catch (error) {
      console.error("Failed to fetch users:", error);
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    fetchUsers();
  }, [fetchUsers]);

  const handleDelete = (user: UserItem) => {
    setDeleteTarget(user);
  };

  const doDelete = async () => {
    if (!deleteTarget) return;
    const target = deleteTarget;
    try {
      const res = await fetch(`/api/admin/users/${target.id}`, { method: "DELETE" });
      const data = await res.json();
      if (data.success) {
        toast.success("User deleted", `"${target.fullName || target.email}" has been removed.`);
        fetchUsers();
      } else {
        toast.error("Failed to delete user", data.error);
      }
    } catch (error) {
      console.error("Failed to delete user:", error);
      toast.error("Failed to delete user", "Please check your connection and try again.");
    } finally {
      setDeleteTarget(null);
    }
  };

  return (
    <div className="flex flex-col h-full">
      <Header title="Manage Users" showActions={false} user={headerUser} />

      <div className="flex-1 overflow-auto p-4 md:p-6">
        <div className="flex items-center justify-between mb-4">
          <p className="text-xs text-zinc-500">
            {users.length} user{users.length !== 1 ? "s" : ""}
          </p>
          <button
            onClick={() => setShowCreateModal(true)}
            className="flex items-center gap-1.5 px-3 py-1.5 text-xs bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors"
          >
            <Plus className="w-3.5 h-3.5" />
            Add User
          </button>
        </div>

        <div
          className={cn(
            "rounded-xl border overflow-hidden",
            isDark ? "bg-[#1A1A1A]/50 border-white/[0.04]" : "bg-white border-slate-200"
          )}
        >
          <div className="overflow-x-auto">
            <table className="w-full text-xs">
              <thead>
                <tr className={cn("border-b", isDark ? "border-white/[0.04]" : "border-slate-200")}>
                  {["User", "Role", "Storage", "Status", "Joined"].map((h, i) => (
                    <th
                      key={h}
                      className={cn(
                        "text-left px-4 py-2.5 font-medium",
                        i === 1 && "hidden sm:table-cell",
                        i === 2 && "hidden md:table-cell",
                        i === 3 && "hidden lg:table-cell",
                        i === 4 && "hidden xl:table-cell",
                        isDark ? "text-zinc-400" : "text-zinc-500"
                      )}
                    >
                      {h}
                    </th>
                  ))}
                  <th
                    className={cn(
                      "text-right px-4 py-2.5 font-medium w-20",
                      isDark ? "text-zinc-400" : "text-zinc-500"
                    )}
                  ></th>
                </tr>
              </thead>
              <tbody>
                {isLoading ? (
                  Array.from({ length: 5 }).map((_, i) => (
                    <tr key={i} className={cn("border-b", isDark ? "border-white/[0.04]/50" : "border-slate-100")}>
                      <td className="px-4 py-2.5">
                        <div className="flex items-center gap-2.5">
                          <div className={cn("w-7 h-7 rounded-full animate-pulse", isDark ? "bg-[#232323]" : "bg-slate-200")} />
                          <div>
                            <div className={cn("h-3 rounded w-20 mb-1 animate-pulse", isDark ? "bg-[#232323]" : "bg-slate-200")} />
                            <div className={cn("h-2.5 rounded w-28 animate-pulse", isDark ? "bg-[#232323]" : "bg-slate-200")} />
                          </div>
                        </div>
                      </td>
                      <td className="px-4 py-2.5 hidden sm:table-cell"><div className={cn("h-4 rounded w-12 animate-pulse", isDark ? "bg-[#232323]" : "bg-slate-200")} /></td>
                      <td className="px-4 py-2.5 hidden md:table-cell"><div className={cn("h-3 rounded w-24 animate-pulse", isDark ? "bg-[#232323]" : "bg-slate-200")} /></td>
                      <td className="px-4 py-2.5 hidden lg:table-cell"><div className={cn("h-4 rounded w-12 animate-pulse", isDark ? "bg-[#232323]" : "bg-slate-200")} /></td>
                      <td className="px-4 py-2.5 hidden xl:table-cell"><div className={cn("h-3 rounded w-16 animate-pulse", isDark ? "bg-[#232323]" : "bg-slate-200")} /></td>
                      <td className="px-4 py-2.5"><div className={cn("h-4 rounded w-8 ml-auto animate-pulse", isDark ? "bg-[#232323]" : "bg-slate-200")} /></td>
                    </tr>
                  ))
                ) : users.length === 0 ? (
                  <tr>
                    <td colSpan={6} className="px-4 py-12 text-center text-zinc-500">
                      No users found
                    </td>
                  </tr>
                ) : (
                  users.map((user) => (
                    <tr
                      key={user.id}
                      className={cn(
                        "border-b transition-colors",
                        isDark
                          ? "border-white/[0.04]/50 hover:bg-[#232323]/30"
                          : "border-slate-100 hover:bg-slate-50"
                      )}
                    >
                      <td className="px-4 py-2">
                        <div className="flex items-center gap-2.5">
                          <div className="w-7 h-7 bg-gradient-to-br from-green-500 to-teal-600 rounded-full flex items-center justify-center text-[10px] font-semibold text-white shrink-0">
                            {user.fullName
                              ? user.fullName.charAt(0).toUpperCase()
                              : user.email.charAt(0).toUpperCase()}
                          </div>
                          <div className="min-w-0">
                            <p className={cn("font-medium truncate", isDark ? "text-white" : "text-slate-900")}>
                              {user.fullName || "No name"}
                            </p>
                            <p className="text-zinc-500 truncate">{user.email}</p>
                          </div>
                        </div>
                      </td>
                      <td className="px-4 py-2 hidden sm:table-cell">
                        <span
                          className={cn(
                            "px-1.5 py-0.5 text-[10px] font-medium rounded-full",
                            user.role === "admin"
                              ? isDark
                                ? "bg-purple-500/20 text-purple-400"
                                : "bg-purple-100 text-purple-600"
                              : isDark
                                ? "bg-zinc-700/50 text-zinc-400"
                                : "bg-zinc-100 text-zinc-600"
                          )}
                        >
                          {user.role}
                        </span>
                      </td>
                      <td className="px-4 py-2 hidden md:table-cell">
                        <div className="min-w-[120px]">
                          <div className="flex justify-between text-[10px] text-zinc-500 mb-0.5">
                            <span>{formatFileSize(Number(user.storageUsed))}</span>
                            <span>{formatFileSize(Number(user.storageLimit))}</span>
                          </div>
                          <div
                            className={cn(
                              "h-1 rounded-full overflow-hidden",
                              isDark ? "bg-[#232323]" : "bg-slate-200"
                            )}
                          >
                            <div
                              className={cn(
                                "h-full rounded-full",
                                (Number(user.storageUsed) / Number(user.storageLimit)) > 0.9
                                  ? "bg-red-500"
                                  : "bg-blue-500"
                              )}
                              style={{
                                width: `${Math.min(
                                  (Number(user.storageUsed) / Number(user.storageLimit)) * 100,
                                  100
                                )}%`,
                              }}
                            />
                          </div>
                        </div>
                      </td>
                      <td className="px-4 py-2 hidden lg:table-cell">
                        <span
                          className={cn(
                            "px-1.5 py-0.5 text-[10px] font-medium rounded-full",
                            user.isActive
                              ? isDark
                                ? "bg-green-500/20 text-green-400"
                                : "bg-green-100 text-green-600"
                              : isDark
                                ? "bg-red-500/20 text-red-400"
                                : "bg-red-100 text-red-600"
                          )}
                        >
                          {user.isActive ? "Active" : "Inactive"}
                        </span>
                      </td>
                      <td className="px-4 py-2 text-zinc-500 hidden xl:table-cell">
                        {formatDate(user.createdAt)}
                      </td>
                      <td className="px-4 py-2">
                        <div className="flex items-center justify-end gap-0.5">
                          <button
                            onClick={() => setEditingUser(user)}
                            className={cn(
                              "p-1.5 rounded-lg transition-colors",
                              isDark
                                ? "text-zinc-400 hover:text-slate-900 hover:bg-[#232323]"
                                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
                            )}
                            title="Edit"
                          >
                            <Pencil className="w-3.5 h-3.5" />
                          </button>
                          <button
                            onClick={() => handleDelete(user)}
                            className={cn(
                              "p-1.5 rounded-lg transition-colors",
                              isDark
                                ? "text-zinc-400 hover:text-red-400 hover:bg-[#232323]"
                                : "text-zinc-500 hover:text-red-500 hover:bg-slate-100"
                            )}
                            title="Delete"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </td>
                    </tr>
                  ))
                )}
              </tbody>
            </table>
          </div>
        </div>
      </div>

      {(showCreateModal || editingUser) && (
        <UserModal
          user={editingUser}
          onClose={() => {
            setShowCreateModal(false);
            setEditingUser(null);
          }}
          onComplete={() => {
            setShowCreateModal(false);
            setEditingUser(null);
            fetchUsers();
          }}
        />
      )}

      <ConfirmDialog
        open={deleteTarget !== null}
        title="Delete this user?"
        description={
          deleteTarget
            ? `"${deleteTarget.fullName || deleteTarget.email}" will be permanently deleted along with their files. This cannot be undone.`
            : undefined
        }
        confirmLabel="Delete user"
        onConfirm={doDelete}
        onCancel={() => setDeleteTarget(null)}
      />
    </div>
  );
}

function UserModal({
  user,
  onClose,
  onComplete,
}: {
  user: UserItem | null;
  onClose: () => void;
  onComplete: () => void;
}) {
  const [email, setEmail] = useState(user?.email || "");
  const [fullName, setFullName] = useState(user?.fullName || "");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [storageLimit, setStorageLimit] = useState(
    user ? (Number(user.storageLimit) / (1024 * 1024 * 1024)).toString() : "5"
  );
  const [role, setRole] = useState(user?.role || "user");
  const [enabledPlugins, setEnabledPlugins] = useState<string[]>(() => {
    const plugins = user?.enabledPlugins as { pluginId?: string }[] | undefined;
    if (plugins && Array.isArray(plugins)) return plugins.map((p) => p.pluginId || (p as unknown as string));
    return [];
  });
  const [isLoading, setIsLoading] = useState(false);
  const { toast } = useToast();
  const { theme } = useTheme();
  const isDark = theme === "dark";

  const inputCls = cn(
    "w-full px-3 py-2 border rounded-lg text-sm focus:outline-none focus:ring-1 focus:ring-blue-500",
    isDark
      ? "bg-[#141414] border-white/[0.04] text-white placeholder-zinc-500"
      : "bg-white border-slate-300 text-slate-900 placeholder-zinc-400"
  );
  const labelCls = cn("block text-xs font-medium mb-1", isDark ? "text-zinc-300" : "text-zinc-700");

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setIsLoading(true);

    try {
      const url = user ? `/api/admin/users/${user.id}` : "/api/admin/users";
      const method = user ? "PATCH" : "POST";

      const body: Record<string, unknown> = {
        email,
        fullName: fullName || null,
        role,
        storageLimit: parseFloat(storageLimit) * 1024 * 1024 * 1024,
        enabledPlugins,
      };

      if (password) {
        body.password = password;
      }

      const response = await fetch(url, {
        method,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });

      const data = await response.json();

      if (!data.success) {
        toast.error("Failed to save user", data.error);
        return;
      }

      toast.success(
        user ? "User updated" : "User created",
        `"${email}" has been saved.`
      );
      onComplete();
    } catch {
      toast.error("Failed to save user", "Please check your connection and try again.");
    } finally {
      setIsLoading(false);
    }
  };

  return (
    <Modal onClose={onClose} size="md">
      <ModalHeader title={user ? "Edit User" : "Create User"} onClose={onClose} />

      <form onSubmit={handleSubmit}>
        <ModalBody className="px-4 py-3 space-y-3">
          <div>
            <label className={labelCls}>Email</label>
            <input
              type="email"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              required
              className={inputCls}
              placeholder="user@example.com"
            />
          </div>

          <div>
            <label className={labelCls}>Full Name</label>
            <input
              type="text"
              value={fullName}
              onChange={(e) => setFullName(e.target.value)}
              className={inputCls}
              placeholder="John Doe"
            />
          </div>

          <div>
            <label className={labelCls}>
              Password {user && "(leave blank to keep)"}
            </label>
            <div className="relative">
              <input
                type={showPassword ? "text" : "password"}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                required={!user}
                className={cn(inputCls, "pr-10")}
                placeholder="••••••••"
              />
              <button
                type="button"
                onPointerDown={(e) => {
                  // preventDefault keeps focus in the input and avoids iOS
                  // double-tap zoom / click synthesis quirks
                  e.preventDefault();
                  setShowPassword((v) => !v);
                }}
                aria-label={showPassword ? "Hide password" : "Show password"}
                className={cn(
                  "absolute right-1.5 top-1/2 -translate-y-1/2 p-1.5 rounded-lg transition-colors",
                  isDark
                    ? "text-zinc-400 hover:text-slate-900 hover:bg-[#232323]"
                    : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
                )}
              >
                {showPassword ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
              </button>
            </div>
          </div>

          <div className="grid grid-cols-2 gap-3">
            <div>
              <label className={labelCls}>Storage (GB)</label>
              <input
                type="number"
                value={storageLimit}
                onChange={(e) => setStorageLimit(e.target.value)}
                min="0.1"
                step="0.1"
                className={inputCls}
              />
            </div>
            <div>
              <label className={labelCls}>Role</label>
              <select
                value={role}
                onChange={(e) => setRole(e.target.value)}
                className={inputCls}
              >
                <option value="user">User</option>
                <option value="admin">Admin</option>
              </select>
            </div>
          </div>

          <div>
            <label className={labelCls}>Plugins (Drive selalu aktif)</label>
            <p className={cn("text-[11px] mb-2", isDark ? "text-zinc-500" : "text-zinc-500")}>
              User baru default hanya Drive. Centang untuk aktifkan.
            </p>
            <div className="grid grid-cols-2 gap-2">
              {[
                { id: "notes", label: "Notes", desc: "Notebook & markdown" },
                { id: "tasks", label: "Tasks", desc: "Todo priority/due" },
                { id: "office", label: "Office", desc: "Collabora editor" },
                { id: "photos", label: "Photos", desc: "Timeline" },
              ].map(p => (
                <label
                  key={p.id}
                  className={cn(
                    "flex items-start gap-2 p-2.5 rounded-lg border cursor-pointer transition-colors",
                    enabledPlugins.includes(p.id)
                      ? "bg-blue-500/10 border-blue-500/30"
                      : isDark
                        ? "bg-[#141414] border-white/[0.04] hover:border-white/[0.08]"
                        : "bg-white border-slate-200 hover:border-slate-300"
                  )}
                >
                  <input
                    type="checkbox"
                    checked={enabledPlugins.includes(p.id)}
                    onChange={(e) => setEnabledPlugins(e.target.checked ? [...enabledPlugins, p.id] : enabledPlugins.filter(x => x !== p.id))}
                    className={cn(
                      "mt-0.5 rounded text-blue-600 focus:ring-blue-500",
                      isDark ? "border-white/20 bg-[#1A1A1A]" : "border-slate-300 bg-white"
                    )}
                  />
                  <div>
                    <p className={cn("text-xs font-medium", isDark ? "text-white" : "text-slate-900")}>{p.label}</p>
                    <p className="text-[11px] text-zinc-500">{p.desc}</p>
                  </div>
                </label>
              ))}
            </div>
          </div>
        </ModalBody>

        <ModalFooter>
          <button
            type="button"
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
            type="submit"
            disabled={isLoading}
            className={cn(
              "px-3 py-1.5 text-xs bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors flex items-center gap-1.5",
              isLoading && "opacity-50 cursor-not-allowed"
            )}
          >
            {isLoading ? (
              <>
                <Loader2 className="w-3 h-3 animate-spin" />
                Saving...
              </>
            ) : (
              "Save"
            )}
          </button>
        </ModalFooter>
      </form>
    </Modal>
  );
}
