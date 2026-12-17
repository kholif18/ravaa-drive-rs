import { useState, useEffect } from "react";
import { Mail, Link, Copy, Check, Trash2, Globe, Lock, Clock, Eye, Download, Users, Shield, Calendar } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { Modal, ModalHeader, ModalBody } from "@/components/ui/modal";

interface ShareUser {
  id: string;
  fullName: string | null;
  email: string;
}

interface Share {
  id: string;
  permission: string;
  shareToken: string | null;
  visibility: string;
  passwordHash: string | null;
  expiresAt: string | null;
  maxViews: number | null;
  viewCount: number;
  allowDownload: boolean;
  revokedAt: string | null;
  createdAt: string;
  recipientRemovedAt: string | null;
  sharedBy: ShareUser;
  sharedWith: ShareUser | null;
}

interface ShareDialogProps {
  items: { id: string; type: "file" | "folder" | "note" }[];
  fileName?: string;
  onClose: () => void;
}

export function ShareDialog({ items, fileName, onClose }: ShareDialogProps) {
  const isBulk = items.length > 1;
  const singleType = !isBulk ? items[0]?.type : undefined;
  const singleId = !isBulk ? items[0]?.id : undefined;

  const [activeTab, setActiveTab] = useState<"family" | "link">("link");
  const [shares, setShares] = useState<Share[]>([]);
  const [email, setEmail] = useState("");
  const [permission, setPermission] = useState<"view" | "comment" | "edit">("view");
  const [groups, setGroups] = useState<any[]>([]);
  const [selectedGroup, setSelectedGroup] = useState<string>("");
  const [password, setPassword] = useState("");
  const [expiresIn, setExpiresIn] = useState<string>("7"); // days
  const [customExpiry, setCustomExpiry] = useState("");
  const [maxViews, setMaxViews] = useState<string>("");
  const [allowDownload, setAllowDownload] = useState(true);
  const [isLoading, setIsLoading] = useState(false);
  const [copied, setCopied] = useState(false);
  const [copiedShareId, setCopiedShareId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [justCreatedLink, setJustCreatedLink] = useState<string | null>(null);
  const { theme } = useTheme();
  const isDark = theme === "dark";

  // Kelas dasar input/select — ukuran & focus di-override pemakai lewat `extra`
  // (twMerge menjaga urutan).
  const field = (extra: string) =>
    cn(
      "text-xs border rounded-lg",
      isDark
        ? "bg-[#141414] border-white/[0.04] text-white placeholder-zinc-500"
        : "bg-white border-slate-300 text-slate-900 placeholder-zinc-400",
      extra
    );

  const fetchShares = async () => {
    if (isBulk) return;
    const params = new URLSearchParams();
    if (singleType === "file") params.set("fileId", singleId!);
    else if (singleType === "folder") params.set("folderId", singleId!);
    else if (singleType === "note") params.set("noteId", singleId!);
    // also support new polymorphic
    if (singleType && singleId) {
      params.set("shareableType", singleType);
      params.set("shareableId", singleId);
    }

    const res = await fetch(`/api/share?${params}`);
    const data = await res.json();
    if (data.success) {
      setShares(data.data.shares);
    }
  };

  useEffect(() => {
    fetchShares();
    fetch("/api/groups", { credentials: "include" }).then(r=>r.json()).then(d=>{ if(d.success) setGroups(d.data.groups); }).catch(()=>{});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [singleId, singleType, isBulk]);

  const handleShareWithGroup = async () => {
    if (!selectedGroup) return;
    setIsLoading(true);
    setError(null);
    try {
      const payload: any = { permission, visibility: "FAMILY", groupId: selectedGroup };
      if (singleType === "file") payload.fileId = singleId;
      else if (singleType === "folder") payload.folderId = singleId;
      else if (singleType === "note") payload.noteId = singleId;
      if (singleType && singleId) { payload.shareableType = singleType; payload.shareableId = singleId; }
      const res = await fetch("/api/share", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(payload) });
      const data = await res.json();
      if (data.success) { setSelectedGroup(""); fetchShares(); } else setError(data.error);
    } catch { setError("Failed to share"); } finally { setIsLoading(false); }
  };

  const handleShareWithEmail = async () => {
    if (!email.trim()) return;
    setIsLoading(true);
    setError(null);

    try {
      const payload: any = {
        permission,
        visibility: "FAMILY",
        email: email.trim(),
      };
      if (singleType === "file") payload.fileId = singleId;
      else if (singleType === "folder") payload.folderId = singleId;
      else if (singleType === "note") payload.noteId = singleId;
      // new polymorphic also
      if (singleType && singleId) {
        payload.shareableType = singleType;
        payload.shareableId = singleId;
      }
      if (expiresIn !== "never") {
        const days = expiresIn === "custom" ? parseInt(customExpiry) : parseInt(expiresIn);
        if (!isNaN(days) && days > 0) {
          payload.expiresAt = new Date(Date.now() + days * 24 * 60 * 60 * 1000).toISOString();
        }
      }

      if (isBulk) {
        const res = await fetch("/api/files/bulk-share", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            ids: items.map((item) => item.id),
            email: email.trim(),
            permission,
          }),
        });
        const data = await res.json();
        if (data.success) {
          onClose();
        } else {
          setError(data.error);
        }
      } else {
        const res = await fetch("/api/share", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(payload),
        });
        const data = await res.json();

        if (data.success) {
          setEmail("");
          fetchShares();
        } else {
          setError(data.error);
        }
      }
    } catch {
      setError("Failed to share");
    } finally {
      setIsLoading(false);
    }
  };

  const handleCreateLink = async () => {
    setError(null);
    setJustCreatedLink(null);
    setIsLoading(true);
    try {
      const payload: any = {
        permission,
        visibility: "LINK",
        allowDownload,
      };
      if (singleType === "file") payload.fileId = singleId;
      else if (singleType === "folder") payload.folderId = singleId;
      else if (singleType === "note") payload.noteId = singleId;
      if (singleType && singleId) {
        payload.shareableType = singleType;
        payload.shareableId = singleId;
      }
      if (password.trim()) {
        payload.password = password.trim();
      }
      if (expiresIn !== "never") {
        const days = expiresIn === "custom" ? parseInt(customExpiry) : parseInt(expiresIn);
        if (!isNaN(days) && days > 0) {
          payload.expiresAt = new Date(Date.now() + days * 24 * 60 * 60 * 1000).toISOString();
        }
      }
      if (maxViews.trim()) {
        const v = parseInt(maxViews);
        if (!isNaN(v) && v > 0) payload.maxViews = v;
      }

      if (isBulk) {
        const links = await Promise.all(
          items.map(async (item) => {
            const res = await fetch("/api/share", {
              method: "POST",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({
                shareableType: item.type,
                shareableId: item.id,
                fileId: item.type === "file" ? item.id : undefined,
                folderId: item.type === "folder" ? item.id : undefined,
                visibility: "LINK",
                permission,
                password: password.trim() || undefined,
                expiresAt: payload.expiresAt,
                maxViews: payload.maxViews,
                allowDownload,
              }),
            });
            const data = await res.json();
            if (!data.success) throw new Error(data.error || "Failed to create link");
            return `${window.location.origin}/s/${data.data.share.shareToken}`;
          })
        );
        await navigator.clipboard.writeText(links.join("\n"));
        setCopied(true);
        setTimeout(() => setCopied(false), 2000);
      } else {
        const res = await fetch("/api/share", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(payload),
        });
        const data = await res.json();

        if (data.success) {
          const link = `${window.location.origin}/s/${data.data.share.shareToken}`;
          await navigator.clipboard.writeText(link);
          setJustCreatedLink(link);
          setCopied(true);
          fetchShares();
          setTimeout(() => setCopied(false), 2000);
        } else {
          setError(data.error);
        }
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : "Failed to create link");
    } finally {
      setIsLoading(false);
    }
  };

  const copyExistingLink = async (share: Share) => {
    if (!share.shareToken) return;
    setError(null);
    try {
      const link = `${window.location.origin}/s/${share.shareToken}`;
      await navigator.clipboard.writeText(link);
      setCopiedShareId(share.id);
      setTimeout(() => setCopiedShareId(null), 2000);
    } catch {
      setError("Failed to copy link");
    }
  };

  const handleRevoke = async (shareId: string) => {
    await fetch(`/api/share/${shareId}`, { method: "DELETE" });
    fetchShares();
  };

  const familyShares = shares.filter((s) => s.visibility === "FAMILY" || (s.sharedWith && !s.shareToken));
  const linkShares = shares.filter((s) => s.visibility === "LINK" || (!s.sharedWith && s.shareToken));

  return (
    <Modal onClose={onClose} size="lg">
      <ModalHeader
        title={isBulk ? `Share ${items.length} items` : "Share"}
        subtitle={isBulk ? "Share dengan keluarga atau link untuk pelanggan" : fileName}
        onClose={onClose}
      />

      {/* Tabs */}
      <div
        className={cn(
          "flex gap-1 px-4 py-2 border-b",
          isDark ? "bg-[#141414]/50 border-white/[0.04]" : "bg-slate-50 border-slate-200"
        )}
      >
        <button
          onClick={() => setActiveTab("link")}
          className={cn(
            "flex-1 flex items-center justify-center gap-1.5 py-2 text-xs font-medium rounded-lg transition-colors",
            activeTab === "link"
              ? "bg-blue-600 text-white"
              : isDark
                ? "bg-[#1A1A1A] text-zinc-400 hover:text-slate-900 hover:bg-[#232323]"
                : "bg-white text-zinc-600 hover:text-slate-900 hover:bg-slate-100"
          )}
        >
          <Link className="w-3.5 h-3.5" />
          Link Publik
          <span className="hidden sm:inline text-[10px] opacity-70">(pelanggan tanpa akun)</span>
        </button>
        <button
          onClick={() => setActiveTab("family")}
          className={cn(
            "flex-1 flex items-center justify-center gap-1.5 py-2 text-xs font-medium rounded-lg transition-colors",
            activeTab === "family"
              ? "bg-blue-600 text-white"
              : isDark
                ? "bg-[#1A1A1A] text-zinc-400 hover:text-slate-900 hover:bg-[#232323]"
                : "bg-white text-zinc-600 hover:text-slate-900 hover:bg-slate-100"
          )}
        >
          <Users className="w-3.5 h-3.5" />
          Keluarga
          <span className="hidden sm:inline text-[10px] opacity-70">(butuh login)</span>
        </button>
      </div>

      {activeTab === "family" ? (
        <ModalBody className="px-4 py-3 space-y-3">
          <div className="flex gap-1.5">
            <div className="relative flex-1">
              <Mail
                className={cn(
                  "absolute left-2 top-1/2 -translate-y-1/2 w-3 h-3",
                  isDark ? "text-zinc-400" : "text-zinc-500"
                )}
              />
              <input
                type="email"
                placeholder="Email keluarga"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && handleShareWithEmail()}
                className={field("w-full pl-7 pr-2 py-2 focus:outline-none focus:ring-1 focus:ring-blue-500")}
              />
            </div>
            <select
              value={permission}
              onChange={(e) => setPermission(e.target.value as "view" | "comment" | "edit")}
              className={field("px-2 py-2 focus:outline-none focus:ring-1 focus:ring-blue-500")}
            >
              <option value="view">View</option>
              <option value="comment">Comment</option>
              <option value="edit">Edit</option>
            </select>
            <button
              onClick={handleShareWithEmail}
              disabled={isLoading || !email.trim()}
              className="px-3 py-2 text-xs font-medium bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors disabled:opacity-50"
            >
              Share
            </button>
          </div>
          {groups.length > 0 && (
            <div className="flex gap-1.5">
              <select value={selectedGroup} onChange={(e)=>setSelectedGroup(e.target.value)} className={field("flex-1 px-2 py-2")}>
                <option value="">Pilih grup…</option>
                {groups.map((g:any)=><option key={g.id} value={g.id}>{g.name} ({g._count?.members || 0})</option>)}
              </select>
              <button onClick={handleShareWithGroup} disabled={isLoading || !selectedGroup} className="px-3 py-2 text-xs font-medium bg-purple-600 hover:bg-purple-700 text-white rounded-lg disabled:opacity-50">Share ke Grup</button>
            </div>
          )}
          <div className="flex gap-1.5">
            <div className="flex items-center gap-1 text-[10px] text-zinc-500">
              <Calendar className="w-3 h-3" />
              Exp:
            </div>
            <select
              value={expiresIn}
              onChange={(e) => setExpiresIn(e.target.value)}
              className={field("flex-1 px-2 py-1")}
            >
              <option value="7">7 hari (default)</option>
              <option value="1">1 hari</option>
              <option value="30">30 hari</option>
              <option value="never">Tidak pernah</option>
              <option value="custom">Custom</option>
            </select>
            {expiresIn === "custom" && (
              <input
                type="number"
                placeholder="hari"
                value={customExpiry}
                onChange={(e) => setCustomExpiry(e.target.value)}
                className={field("w-16 px-2 py-1")}
              />
            )}
          </div>
          {error && (
            <p className={cn("text-xs", isDark ? "text-red-400" : "text-red-500")}>{error}</p>
          )}

          {/* Family list */}
          <div
            className={cn(
              "pt-2 border-t",
              isDark ? "border-white/[0.04]/50" : "border-slate-200"
            )}
          >
            <p
              className={cn(
                "text-[11px] font-medium mb-2 flex items-center gap-1",
                isDark ? "text-zinc-400" : "text-zinc-500"
              )}
            >
              <Users className="w-3 h-3" /> Shared dengan keluarga ({familyShares.length})
            </p>
            {familyShares.length === 0 ? (
              <p className="text-xs text-zinc-500 text-center py-3">Belum ada share keluarga</p>
            ) : (
              <div className="space-y-2 max-h-40 overflow-y-auto">
                {familyShares.map((share) => (
                  <div
                    key={share.id}
                    className={cn(
                      "flex items-center justify-between p-2 rounded-lg border",
                      isDark
                        ? "bg-[#1A1A1A]/50 border-white/[0.04]/50"
                        : "bg-slate-50 border-slate-200"
                    )}
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      <div className="w-7 h-7 bg-blue-600 rounded-full flex items-center justify-center text-[11px] text-white shrink-0">
                        {(share.sharedWith?.fullName || share.sharedWith?.email || "?").charAt(0).toUpperCase()}
                      </div>
                      <div className="min-w-0">
                        <p className={cn("text-xs truncate", isDark ? "text-white" : "text-slate-900")}>
                          {share.sharedWith?.fullName || share.sharedWith?.email}
                        </p>
                        <p className="text-[10px] text-zinc-400">
                          {share.permission === "edit" ? "Bisa edit" : share.permission === "comment" ? "Bisa komen" : "Hanya lihat"}
                          {share.expiresAt && ` · exp ${new Date(share.expiresAt).toLocaleDateString("id-ID")}`}
                        </p>
                      </div>
                    </div>
                    <button
                      onClick={() => handleRevoke(share.id)}
                      className={cn(
                        "p-1.5 rounded-lg transition-colors",
                        isDark
                          ? "text-zinc-400 hover:text-red-400 hover:bg-[#232323]"
                          : "text-zinc-500 hover:text-red-500 hover:bg-slate-100"
                      )}
                      title="Cabut akses"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        </ModalBody>
      ) : (
        <ModalBody className="px-4 py-3 space-y-3">
          {/* Link options */}
          <div className="grid grid-cols-2 gap-2">
            <div>
              <label
                className={cn(
                  "text-[11px] flex items-center gap-1 mb-1",
                  isDark ? "text-zinc-400" : "text-zinc-500"
                )}
              >
                <Eye className="w-3 h-3" /> Permission
              </label>
              <select
                value={permission}
                onChange={(e) => setPermission(e.target.value as "view" | "comment" | "edit")}
                className={field("w-full px-2 py-2 focus:outline-none focus:ring-1 focus:ring-blue-500")}
              >
                <option value="view">View (hanya lihat)</option>
                <option value="comment">Comment (bisa komen)</option>
                <option value="edit">Edit (bisa upload)</option>
              </select>
            </div>
            <div>
              <label
                className={cn(
                  "text-[11px] flex items-center gap-1 mb-1",
                  isDark ? "text-zinc-400" : "text-zinc-500"
                )}
              >
                <Download className="w-3 h-3" /> Download
              </label>
              <label
                className={cn(
                  "flex items-center gap-2 px-2 py-2 text-xs border rounded-lg cursor-pointer",
                  isDark
                    ? "bg-[#141414] border-white/[0.04] text-white"
                    : "bg-white border-slate-300 text-slate-900"
                )}
              >
                <input
                  type="checkbox"
                  checked={allowDownload}
                  onChange={(e) => setAllowDownload(e.target.checked)}
                  className="rounded"
                />
                {allowDownload ? "Diizinkan" : "Tidak"}
              </label>
            </div>
          </div>

          <div>
            <label
              className={cn(
                "text-[11px] flex items-center gap-1 mb-1",
                isDark ? "text-zinc-400" : "text-zinc-500"
              )}
            >
              <Lock className="w-3 h-3" /> Password (opsional — untuk pelanggan toko)
            </label>
            <input
              type="text"
              placeholder="Kosongkan jika tidak pakai password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              className={field("w-full px-2 py-2 focus:outline-none focus:ring-1 focus:ring-blue-500")}
            />
            <p className="text-[10px] text-zinc-500 mt-1">Kirim password via WA terpisah — pelanggan akan diminta input sebelum lihat file</p>
          </div>

          <div className="grid grid-cols-2 gap-2">
            <div>
              <label
                className={cn(
                  "text-[11px] flex items-center gap-1 mb-1",
                  isDark ? "text-zinc-400" : "text-zinc-500"
                )}
              >
                <Clock className="w-3 h-3" /> Expiry
              </label>
              <select
                value={expiresIn}
                onChange={(e) => setExpiresIn(e.target.value)}
                className={field("w-full px-2 py-2 focus:outline-none focus:ring-1 focus:ring-blue-500")}
              >
                <option value="7">7 hari (recommended)</option>
                <option value="1">1 hari</option>
                <option value="3">3 hari</option>
                <option value="30">30 hari</option>
                <option value="never">Tidak pernah</option>
                <option value="custom">Custom</option>
              </select>
              {expiresIn === "custom" && (
                <input
                  type="number"
                  placeholder="jumlah hari"
                  value={customExpiry}
                  onChange={(e) => setCustomExpiry(e.target.value)}
                  className={field("w-full mt-1 px-2 py-1.5")}
                />
              )}
            </div>
            <div>
              <label
                className={cn(
                  "text-[11px] flex items-center gap-1 mb-1",
                  isDark ? "text-zinc-400" : "text-zinc-500"
                )}
              >
                Max views (opsional)
              </label>
              <input
                type="number"
                placeholder="misal 10"
                value={maxViews}
                onChange={(e) => setMaxViews(e.target.value)}
                className={field("w-full px-2 py-2 placeholder-zinc-500")}
              />
            </div>
          </div>

          <button
            onClick={handleCreateLink}
            disabled={isLoading}
            className="w-full flex items-center justify-center gap-2 px-3 py-2.5 text-sm font-medium bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors disabled:opacity-50"
          >
            {copied && justCreatedLink ? (
              <>
                <Check className="w-4 h-4 text-green-300" /> Link disalin!
              </>
            ) : (
              <>
                <Shield className="w-4 h-4" />
                {isLoading ? "Membuat..." : "Buat Link & Salin"}
              </>
            )}
          </button>
          {justCreatedLink && (
            <div
              className={cn(
                "p-2 border rounded-lg",
                isDark
                  ? "bg-green-900/30 border-green-700/50"
                  : "bg-green-50 border-green-200"
              )}
            >
              <p
                className={cn(
                  "text-[11px] break-all",
                  isDark ? "text-green-400" : "text-green-700"
                )}
              >
                {justCreatedLink}
              </p>
              {password && (
                <p
                  className={cn(
                    "text-[11px] mt-1",
                    isDark ? "text-amber-300" : "text-amber-700"
                  )}
                >
                  Password: {password} (kirim via WA)
                </p>
              )}
            </div>
          )}
          {error && (
            <p className={cn("text-xs", isDark ? "text-red-400" : "text-red-500")}>{error}</p>
          )}

          {/* Link list */}
          <div
            className={cn(
              "pt-3 border-t",
              isDark ? "border-white/[0.04]/50" : "border-slate-200"
            )}
          >
            <p
              className={cn(
                "text-[11px] font-medium mb-2 flex items-center gap-1",
                isDark ? "text-zinc-400" : "text-zinc-500"
              )}
            >
              <Globe className="w-3 h-3" /> Link aktif ({linkShares.length})
            </p>
            {linkShares.length === 0 ? (
              <p className="text-xs text-zinc-500 text-center py-3">Belum ada link — buat link di atas untuk pelanggan</p>
            ) : (
              <div className="space-y-2 max-h-48 overflow-y-auto">
                {linkShares.map((share) => {
                  const isExpired = share.expiresAt && new Date(share.expiresAt) < new Date();
                  const isRevoked = !!share.revokedAt;
                  const isLimitReached = share.maxViews !== null && share.viewCount >= share.maxViews;
                  const isInactive = isExpired || isRevoked || isLimitReached;
                  return (
                    <div
                      key={share.id}
                      className={cn(
                        "p-2.5 rounded-lg border",
                        isInactive
                          ? isDark
                            ? "bg-red-900/20 border-red-800/50 opacity-60"
                            : "bg-red-50 border-red-200 opacity-60"
                          : isDark
                            ? "bg-[#1A1A1A]/50 border-white/[0.04]/50"
                            : "bg-slate-50 border-slate-200"
                      )}
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-1.5 flex-wrap">
                            <span className="text-[10px] px-1.5 py-0.5 rounded bg-blue-600 text-white">{share.permission}</span>
                            {share.passwordHash && (
                              <span className="text-[10px] px-1.5 py-0.5 rounded bg-amber-600 text-white flex items-center gap-0.5">
                                <Lock className="w-2.5 h-2.5" /> password
                              </span>
                            )}
                            {!share.allowDownload && (
                              <span
                                className={cn(
                                  "text-[10px] px-1.5 py-0.5 rounded",
                                  isDark
                                    ? "bg-zinc-700 text-zinc-300"
                                    : "bg-slate-200 text-slate-600"
                                )}
                              >
                                no download
                              </span>
                            )}
                            {isExpired && <span className="text-[10px] px-1.5 py-0.5 rounded bg-red-600 text-white">expired</span>}
                            {isRevoked && <span className="text-[10px] px-1.5 py-0.5 rounded bg-red-600 text-white">revoked</span>}
                            {isLimitReached && <span className="text-[10px] px-1.5 py-0.5 rounded bg-red-600 text-white">limit reached</span>}
                          </div>
                          <p className="text-[11px] text-zinc-400 mt-1 truncate">
                            {share.expiresAt ? `Exp: ${new Date(share.expiresAt).toLocaleDateString("id-ID")}` : "No expiry"}
                            {share.maxViews ? ` · ${share.viewCount}/${share.maxViews} views` : ` · ${share.viewCount} views`}
                          </p>
                          <p className="text-[10px] text-zinc-500 truncate mt-0.5">
                            {window.location.origin}/shared/{share.shareToken?.slice(0, 12)}...
                          </p>
                        </div>
                        <div className="flex items-center gap-1 shrink-0">
                          <button
                            onClick={() => copyExistingLink(share)}
                            disabled={isInactive}
                            className={cn(
                              "p-1.5 rounded-lg transition-colors disabled:opacity-30",
                              isDark
                                ? "text-zinc-400 hover:text-slate-900 hover:bg-[#232323]"
                                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
                            )}
                            title="Salin link"
                          >
                            {copiedShareId === share.id ? <Check className="w-3.5 h-3.5 text-green-400" /> : <Copy className="w-3.5 h-3.5" />}
                          </button>
                          <button
                            onClick={() => handleRevoke(share.id)}
                            disabled={isInactive}
                            className={cn(
                              "p-1.5 rounded-lg transition-colors disabled:opacity-30",
                              isDark
                                ? "text-zinc-400 hover:text-red-400 hover:bg-red-900/30"
                                : "text-zinc-500 hover:text-red-500 hover:bg-red-50"
                            )}
                            title="Revoke link"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </ModalBody>
      )}
    </Modal>
  );
}
