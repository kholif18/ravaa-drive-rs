import { useCallback, useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { Header } from "@/components/layout/header";
import { EmptyState } from "@/components/ui/empty-state";
import { Modal, ModalBody, ModalFooter, ModalHeader } from "@/components/ui/modal";
import { ShareDialog } from "@/components/drive/share-dialog";
import { KoraFileIcon, KoraFolderIcon } from "@/components/drive/kora-icon";
import { useTheme } from "@/components/providers/theme-provider";
import { deleteJson, getJson, patchJson, ApiError } from "@/lib/api";
import { cn, formatDate } from "@/lib/utils";
import {
  CalendarClock,
  Check,
  Copy,
  Globe,
  Send,
  Share2,
  Trash2,
  Users,
} from "lucide-react";

interface UserInfo {
  fullName: string | null;
  email: string;
  role: string;
  storageLimit: string;
  storageUsed: string;
}

interface ShareUserRef {
  id: string;
  fullName: string | null;
  email: string | null;
}

interface ShareItemRef {
  id: string;
  name: string;
  type: "file" | "folder";
  mimeType?: string;
}

interface Share {
  id: string;
  shareableType: string;
  shareableId: string;
  sharedWithId: string | null;
  sharedWithGroupId: string | null;
  shareToken: string | null;
  permission: string;
  expiresAt: string | null;
  revokedAt: string | null;
  createdAt: string;
  sharedWith: ShareUserRef | null;
  group: { id: string; name: string } | null;
  item: ShareItemRef | null;
}

const PERMISSIONS = [
  { value: "view", label: "Can view" },
  { value: "comment", label: "Can comment" },
  { value: "edit", label: "Can edit" },
] as const;

export default function MySharesPage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const navigate = useNavigate();
  const [shares, setShares] = useState<Share[]>([]);
  const [user, setUser] = useState<UserInfo | null>(null);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [dialogItem, setDialogItem] = useState<{ id: string; type: "file" | "folder"; name: string } | null>(null);
  const [expiryShare, setExpiryShare] = useState<Share | null>(null);
  const [expiryDate, setExpiryDate] = useState("");
  const [revokeShare, setRevokeShare] = useState<Share | null>(null);
  const [tab, setTab] = useState<"active" | "revoked">("active");

  const fetchUser = useCallback(async () => {
    try {
      const res = await getJson<{ data: { user: UserInfo } }>("/api/auth/me");
      if (res) setUser(res.data.user);
    } catch {}
  }, []);

  const fetchShares = useCallback(async () => {
    try {
      const scope = tab === "active" ? "mine" : "mine-revoked";
      const res = await getJson<{ data: { shares: Share[] } }>(`/api/share?scope=${scope}`);
      setShares(res?.data.shares ?? []);
      setError(null);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Gagal memuat daftar share");
    } finally {
      setIsLoading(false);
    }
  }, [tab]);

  useEffect(() => {
    void fetchUser();
    void fetchShares();
  }, [fetchUser, fetchShares]);

  const handlePermission = async (share: Share, permission: string) => {
    if (permission === share.permission) return;
    setBusyId(share.id);
    setError(null);
    try {
      await patchJson(`/api/share/${share.id}`, { permission });
      setShares((prev) => prev.map((s) => (s.id === share.id ? { ...s, permission } : s)));
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Gagal mengubah izin");
    } finally {
      setBusyId(null);
    }
  };

  const handleExpiry = async (share: Share, value: string | null) => {
    setBusyId(share.id);
    setError(null);
    try {
      await patchJson(`/api/share/${share.id}`, { expiresAt: value });
      setShares((prev) =>
        prev.map((s) =>
          s.id === share.id
            ? { ...s, expiresAt: value ? (value.length === 10 ? `${value}T23:59:59.000+00:00` : value) : null }
            : s
        )
      );
      setExpiryShare(null);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Gagal menyimpan masa berlaku");
    } finally {
      setBusyId(null);
    }
  };

  const handleRevoke = async (share: Share) => {
    setBusyId(share.id);
    setError(null);
    try {
      await deleteJson(`/api/share/${share.id}`);
      setRevokeShare(null);
      await fetchShares();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Gagal mencabut share");
    } finally {
      setBusyId(null);
    }
  };

  const handleCopyLink = async (share: Share) => {
    if (!share.shareToken) return;
    const link = `${window.location.origin}/s/${share.shareToken}`;
    try {
      await navigator.clipboard.writeText(link);
    } catch {
      window.prompt("Salin link share:", link);
      return;
    }
    setCopiedId(share.id);
    window.setTimeout(() => setCopiedId((cur) => (cur === share.id ? null : cur)), 2000);
  };

  const openItem = (share: Share) => {
    if (!share.item) return;
    if (share.item.type === "folder") navigate(`/drive/folder/${share.item.id}`);
    else navigate(`/preview/${share.item.id}`);
  };

  const openExpiry = (share: Share) => {
    setExpiryShare(share);
    setExpiryDate(share.expiresAt ? share.expiresAt.slice(0, 10) : "");
  };

  const recipientLabel = (share: Share) => {
    if (share.group) return { icon: Users, text: `${share.group.name} (group)` };
    if (share.sharedWith)
      return { icon: null, text: share.sharedWith.fullName || share.sharedWith.email || "User" };
    return { icon: Globe, text: "Public link" };
  };

  const isExpired = (share: Share) =>
    !!share.expiresAt && new Date(share.expiresAt).getTime() < Date.now();

  return (
    <div className="flex flex-col h-full">
      <Header title="My Shares" showActions={false} user={user} />

      <div className={cn("flex-1 overflow-auto p-6", isDark ? "bg-[#0A0A0A]" : "bg-white")}>
        <div className="max-w-4xl mx-auto">
          <p className={cn("text-sm mb-4", isDark ? "text-zinc-400" : "text-slate-500")}>
            Everything you have shared with other people, groups, or public links.
          </p>

          <div
            className={cn(
              "inline-flex rounded-lg border p-0.5 mb-4",
              isDark ? "border-white/10 bg-[#141414]" : "border-slate-300 bg-white"
            )}
          >
            {(
              [
                ["active", "Active"],
                ["revoked", "Revoked"],
              ] as const
            ).map(([value, label]) => (
              <button
                key={value}
                onClick={() => setTab(value)}
                className={cn(
                  "px-3 py-1.5 rounded-md text-sm",
                  tab === value
                    ? "bg-blue-500 text-white"
                    : isDark
                      ? "text-zinc-400 hover:text-zinc-100"
                      : "text-slate-500 hover:text-slate-800"
                )}
              >
                {label}
              </button>
            ))}
          </div>

          {error && (
            <div className="mb-4 rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-sm text-red-500">
              {error}
            </div>
          )}

          {isLoading ? (
            <div className="space-y-2">
              {Array.from({ length: 5 }).map((_, i) => (
                <div
                  key={i}
                  className={cn(
                    "h-16 rounded-xl animate-pulse",
                    isDark ? "bg-[#1A1A1A]" : "bg-slate-100"
                  )}
                />
              ))}
            </div>
          ) : shares.length === 0 ? (
            <EmptyState
              icon={<Share2 className="w-12 h-12" />}
              title={tab === "active" ? "No active shares" : "No revoked shares"}
              description={
                tab === "active"
                  ? "Files and folders you share will appear here"
                  : "Shares you have revoked will appear here as history"
              }
            />
          ) : (
            <div className="space-y-2">
              {shares.map((share) => {
                const revoked = !!share.revokedAt;
                const rec = recipientLabel(share);
                const RecIcon = rec.icon;
                return (
                  <div
                    key={share.id}
                    className={cn(
                      "flex flex-wrap items-center gap-3 p-3 rounded-xl border transition-colors",
                      isDark
                        ? "bg-[#141414] border-white/[0.06] hover:bg-[#1A1A1A]"
                        : "bg-white border-slate-200 hover:bg-slate-50"
                      // Tanpa opacity pada baris revoked — badge "Revoked"
                      // cukup jadi penanda; tombol aksi tetap harus
                      // terlihat aktif (share ulang / hapus permanen).
                    )}
                  >
                    <div className="flex items-center gap-3 min-w-0 flex-1 basis-56">
                      {share.item?.type === "folder" ? (
                        <KoraFolderIcon className="w-9 h-9 shrink-0" />
                      ) : share.item ? (
                        <KoraFileIcon
                          name={share.item.name}
                          mimeType={share.item.mimeType ?? ""}
                          className="w-9 h-9 shrink-0"
                        />
                      ) : (
                        <div
                          className={cn(
                            "w-9 h-9 rounded-lg flex items-center justify-center shrink-0",
                            isDark ? "bg-[#232323] text-zinc-500" : "bg-slate-100 text-slate-400"
                          )}
                        >
                          <Share2 className="w-4 h-4" />
                        </div>
                      )}
                      <div className="min-w-0">
                        {share.item ? (
                          <button
                            onClick={() => openItem(share)}
                            className={cn(
                              "text-sm font-medium truncate hover:underline text-left",
                              isDark ? "text-zinc-100" : "text-slate-900"
                            )}
                            title={share.item.name}
                          >
                            {share.item.name}
                          </button>
                        ) : (
                          <span className={cn("text-sm", isDark ? "text-zinc-500" : "text-slate-400")}>
                            Item tidak tersedia
                          </span>
                        )}
                        <p className={cn("text-xs flex items-center gap-1", isDark ? "text-zinc-500" : "text-slate-500")}>
                          {RecIcon && <RecIcon className="w-3.5 h-3.5" />}
                          <span className="truncate">{rec.text}</span>
                          <span>· {formatDate(share.createdAt)}</span>
                        </p>
                      </div>
                    </div>

                    {revoked && (
                      <span className="text-[11px] font-medium px-2 py-0.5 rounded-full bg-red-500/15 text-red-500">
                        Revoked
                      </span>
                    )}
                    {!revoked && isExpired(share) && (
                      <span className="text-[11px] font-medium px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-600">
                        Expired
                      </span>
                    )}

                    <select
                      value={share.permission}
                      disabled={revoked || busyId === share.id}
                      onChange={(e) => void handlePermission(share, e.target.value)}
                      className={cn(
                        "text-xs rounded-lg border px-2 py-1.5 disabled:opacity-50",
                        isDark
                          ? "bg-[#232323] border-white/10 text-zinc-200"
                          : "bg-white border-slate-300 text-slate-700"
                      )}
                      aria-label="Permission"
                    >
                      {PERMISSIONS.map((p) => (
                        <option key={p.value} value={p.value}>
                          {p.label}
                        </option>
                      ))}
                    </select>

                    <button
                      onClick={() => openExpiry(share)}
                      disabled={revoked}
                      className={cn(
                        "flex items-center gap-1.5 text-xs px-2 py-1.5 rounded-lg border disabled:opacity-50",
                        isDark
                          ? "border-white/10 text-zinc-300 hover:bg-[#232323]"
                          : "border-slate-300 text-slate-600 hover:bg-slate-100"
                      )}
                    >
                      <CalendarClock className="w-3.5 h-3.5" />
                      {share.expiresAt ? formatDate(share.expiresAt) : "No expiry"}
                    </button>

                    <div className="flex items-center gap-1">
                      {share.shareToken && !revoked && (
                        <button
                          onClick={() => void handleCopyLink(share)}
                          className={cn(
                            "p-2 rounded-lg",
                            isDark ? "text-zinc-400 hover:bg-[#232323]" : "text-slate-500 hover:bg-slate-100"
                          )}
                          title="Copy public link"
                        >
                          {copiedId === share.id ? (
                            <Check className="w-4 h-4 text-emerald-500" />
                          ) : (
                            <Copy className="w-4 h-4" />
                          )}
                        </button>
                      )}
                      {share.item && (
                        <button
                          onClick={() =>
                            setDialogItem({ id: share.item!.id, type: share.item!.type, name: share.item!.name })
                          }
                          className={cn(
                            "p-2 rounded-lg border transition-colors",
                            isDark
                              ? "text-zinc-100 border-white/15 bg-[#232323] hover:bg-[#2c2c2c]"
                              : "text-slate-700 border-slate-300 bg-slate-50 hover:bg-slate-100"
                          )}
                          title={
                            revoked
                              ? "Share again (creates a new share — revoked ones cannot be revived)"
                              : "Manage who this is shared with"
                          }
                        >
                          <Share2 className="w-4 h-4" />
                        </button>
                      )}
                      <button
                        onClick={() => setRevokeShare(share)}
                        className={cn(
                          "p-2 rounded-lg border transition-colors",
                          isDark
                            ? "text-zinc-100 border-white/15 bg-[#232323] hover:bg-red-500/15 hover:text-red-400"
                            : "text-slate-700 border-slate-300 bg-slate-50 hover:bg-red-50 hover:text-red-500"
                        )}
                        title={revoked ? "Hapus permanen dari riwayat" : "Revoke share"}
                      >
                        <Trash2 className="w-4 h-4" />
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>

      {dialogItem && (
        <ShareDialog
          items={[{ id: dialogItem.id, type: dialogItem.type }]}
          fileName={dialogItem.name}
          onClose={() => {
            setDialogItem(null);
            void fetchShares();
          }}
        />
      )}

      {expiryShare && (
        <Modal onClose={() => setExpiryShare(null)} size="sm">
          <ModalHeader
            title="Share expiration"
            subtitle={expiryShare.item?.name}
            onClose={() => setExpiryShare(null)}
            icon={<CalendarClock className="w-4 h-4" />}
          />
          <ModalBody>
            <div className="px-4 py-4">
              <label
                className={cn("block text-xs font-medium mb-1.5", isDark ? "text-zinc-400" : "text-slate-600")}
                htmlFor="my-share-expiry"
              >
                Expires on
              </label>
              <input
                id="my-share-expiry"
                type="date"
                value={expiryDate}
                onChange={(e) => setExpiryDate(e.target.value)}
                className={cn(
                  "w-full rounded-lg border px-3 py-2 text-sm",
                  isDark
                    ? "bg-[#232323] border-white/10 text-zinc-100 [color-scheme:dark]"
                    : "bg-white border-slate-300 text-slate-800"
                )}
              />
              <p className={cn("text-xs mt-2", isDark ? "text-zinc-500" : "text-slate-500")}>
                Public links stop working after this date. Leave empty and save to remove the expiration.
              </p>
            </div>
          </ModalBody>
          <ModalFooter>
            <button
              onClick={() => setExpiryShare(null)}
              className={cn(
                "px-3 py-1.5 rounded-lg text-sm border",
                isDark
                  ? "border-white/10 text-zinc-300 hover:bg-[#232323]"
                  : "border-slate-300 text-slate-600 hover:bg-slate-100"
              )}
            >
              Cancel
            </button>
            <button
              disabled={busyId === expiryShare.id}
              onClick={() => void handleExpiry(expiryShare, expiryDate || null)}
              className="px-3 py-1.5 rounded-lg text-sm bg-blue-500 hover:bg-blue-600 text-white disabled:opacity-50"
            >
              Save
            </button>
          </ModalFooter>
        </Modal>
      )}

      {revokeShare && (
        <Modal onClose={() => setRevokeShare(null)} size="sm">
          <ModalHeader
            title={revokeShare.revokedAt ? "Hapus permanen?" : "Revoke this share?"}
            subtitle={revokeShare.item?.name}
            onClose={() => setRevokeShare(null)}
            icon={<Send className="w-4 h-4" />}
          />
          <ModalBody>
            <p className={cn("px-4 py-4 text-sm", isDark ? "text-zinc-400" : "text-slate-600")}>
              {revokeShare.revokedAt
                ? "Share ini sudah dicabut dan hanya tersisa sebagai riwayat. Hapus permanen dari daftar?"
                : "Access will be removed immediately. This cannot be undone — share the item again (a new share) to restore access."}
            </p>
          </ModalBody>
          <ModalFooter>
            <button
              onClick={() => setRevokeShare(null)}
              className={cn(
                "px-3 py-1.5 rounded-lg text-sm border",
                isDark
                  ? "border-white/10 text-zinc-300 hover:bg-[#232323]"
                  : "border-slate-300 text-slate-600 hover:bg-slate-100"
              )}
            >
              Cancel
            </button>
            <button
              disabled={busyId === revokeShare.id}
              onClick={() => void handleRevoke(revokeShare)}
              className="px-3 py-1.5 rounded-lg text-sm bg-red-500 hover:bg-red-600 text-white disabled:opacity-50"
            >
              {revokeShare.revokedAt ? "Hapus Permanen" : "Revoke"}
            </button>
          </ModalFooter>
        </Modal>
      )}
    </div>
  );
}
