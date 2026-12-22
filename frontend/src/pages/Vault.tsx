import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Header } from "@/components/layout/header";
import { EmptyState } from "@/components/ui/empty-state";
import { Modal, ModalBody, ModalFooter, ModalHeader } from "@/components/ui/modal";
import { KoraFileIcon } from "@/components/drive/kora-icon";
import { useTheme } from "@/components/providers/theme-provider";
import { deleteJson, getJson, patchJson, postJson, ApiError } from "@/lib/api";
import {
  createVaultPackage,
  decryptSharedMetadata,
  decryptSharedVaultFile,
  decryptVaultFile,
  decryptVaultMetadata,
  encryptVaultFile,
  encryptVaultMetadata,
  generateShareKeyPair,
  importFileKey,
  rewrapVaultKey,
  unlockVault,
  unwrapFileKeyRaw,
  wrapFileKeyForRecipient,
  VAULT_MAX_FILE_BYTES,
  type VaultFileMeta,
  type VaultKeyPackage,
} from "@/lib/vault-crypto";
import { cn, formatDate, formatFileSize } from "@/lib/utils";
import {
  filterVaultEntries,
  sortVaultEntries,
  type VaultSortKey,
} from "@/lib/vault-search";
import {
  AlertTriangle,
  Download,
  Eye,
  KeyRound,
  Lock,
  LockOpen,
  Search,
  Share2,
  ShieldCheck,
  Trash2,
  Upload,
  X,
} from "lucide-react";

interface UserInfo {
  fullName: string | null;
  email: string;
  role: string;
  storageLimit: string;
  storageUsed: string;
}

interface VaultEntry {
  id: string;
  metaCipher: string;
  metaIv: string;
  size: number;
  createdAt: string;
}

interface DecryptedEntry {
  id: string;
  createdAt: string;
  meta: VaultFileMeta | null;
}

interface SharedEntry {
  shareId: string;
  fileId: string;
  wrappedFileKey: string;
  metaCipher: string;
  metaIv: string;
  size: number;
  createdAt: string;
  ownerEmail: string | null;
  meta: VaultFileMeta | null;
}

interface ShareRecipient {
  id: string;
  recipientEmail: string | null;
  createdAt: string;
}

type Phase = "loading" | "setup" | "locked" | "unlocked";

export default function VaultPage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const [user, setUser] = useState<UserInfo | null>(null);
  const [phase, setPhase] = useState<Phase>("loading");
  const [pkg, setPkg] = useState<VaultKeyPackage | null>(null);
  const [entries, setEntries] = useState<DecryptedEntry[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const [setupPassword, setSetupPassword] = useState("");
  const [setupConfirm, setSetupConfirm] = useState("");
  const [ackNoRecovery, setAckNoRecovery] = useState(false);
  const [unlockPassword, setUnlockPassword] = useState("");
  const [showChangePassword, setShowChangePassword] = useState(false);
  const [newPassword, setNewPassword] = useState("");
  const [newPasswordConfirm, setNewPasswordConfirm] = useState("");
  const [deleteEntry, setDeleteEntry] = useState<DecryptedEntry | null>(null);
  const [preview, setPreview] = useState<{ entry: DecryptedEntry; url: string; text: string | null } | null>(null);
  const [sharedEntries, setSharedEntries] = useState<SharedEntry[]>([]);
  const [shareEntry, setShareEntry] = useState<DecryptedEntry | null>(null);
  const [shareEmail, setShareEmail] = useState("");
  const [shareList, setShareList] = useState<ShareRecipient[]>([]);
  const [shareError, setShareError] = useState<string | null>(null);
  // Pencarian client-side atas metadata yang sudah terdekripsi di
  // memori tab (server hanya melihat ciphertext — kueri tidak pernah
  // dikirim ke server). Lihat lib/vault-search.ts.
  const [searchQuery, setSearchQuery] = useState("");
  const [sortKey, setSortKey] = useState<VaultSortKey>("date");

  // Kunci vault hanya hidup di memori halaman ini — tidak pernah ke
  // localStorage/sessionStorage, hilang saat halaman ditutup/dikunci.
  const vaultKeyRef = useRef<CryptoKey | null>(null);
  const privateKeyRef = useRef<CryptoKey | null>(null);

  const inputCls = cn(
    "w-full rounded-lg border px-3 py-2 text-sm outline-none focus:ring-2 focus:ring-blue-500/40",
    isDark
      ? "bg-[#232323] border-white/10 text-zinc-100 placeholder:text-zinc-500"
      : "bg-white border-slate-300 text-slate-800 placeholder:text-slate-400"
  );
  const primaryBtn =
    "px-3 py-1.5 rounded-lg text-sm bg-blue-500 hover:bg-blue-600 text-white disabled:opacity-50 inline-flex items-center gap-1.5";
  const ghostBtn = cn(
    "px-3 py-1.5 rounded-lg text-sm border inline-flex items-center gap-1.5 disabled:opacity-50",
    isDark
      ? "border-white/10 text-zinc-300 hover:bg-[#232323]"
      : "border-slate-300 text-slate-600 hover:bg-slate-100"
  );

  const refreshEntries = useCallback(async (key: CryptoKey) => {
    const res = await getJson<{ data: { files: VaultEntry[] } }>("/api/vault/files");
    const raw = res?.data.files ?? [];
    const decrypted = await Promise.all(
      raw.map(async (e): Promise<DecryptedEntry> => {
        try {
          const meta = await decryptVaultMetadata(e.metaCipher, e.metaIv, key);
          return { id: e.id, createdAt: e.createdAt, meta };
        } catch {
          return { id: e.id, createdAt: e.createdAt, meta: null };
        }
      })
    );
    setEntries(decrypted);
  }, []);

  const refreshShared = useCallback(async (privateKey: CryptoKey | null) => {
    const res = await getJson<{
      data: {
        files: {
          shareId: string;
          fileId: string;
          wrappedFileKey: string;
          metaCipher: string;
          metaIv: string;
          size: number;
          createdAt: string;
          ownerEmail: string | null;
        }[];
      };
    }>("/api/vault/shared-with-me");
    const raw = res?.data.files ?? [];
    const decrypted = await Promise.all(
      raw.map(async (e): Promise<SharedEntry> => {
        let meta: VaultFileMeta | null = null;
        if (privateKey) {
          try {
            meta = (await decryptSharedMetadata(e.metaCipher, e.metaIv, e.wrappedFileKey, privateKey)).meta;
          } catch {
            meta = null;
          }
        }
        return { ...e, meta };
      })
    );
    setSharedEntries(decrypted);
  }, []);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const me = await getJson<{ data: { user: UserInfo } }>("/api/auth/me");
        if (!cancelled && me) setUser(me.data.user);
        const res = await getJson<{
          data: { exists: boolean; keyPackage: VaultKeyPackage | null };
        }>("/api/vault/key-package");
        if (cancelled) return;
        if (res?.data.exists && res.data.keyPackage) {
          setPkg(res.data.keyPackage);
          setPhase("locked");
        } else {
          setPhase("setup");
        }
      } catch {
        if (!cancelled) setPhase("setup");
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const handleSetup = async () => {
    setError(null);
    if (setupPassword.length < 8) {
      setError("Password vault minimal 8 karakter");
      return;
    }
    if (setupPassword !== setupConfirm) {
      setError("Konfirmasi password tidak cocok");
      return;
    }
    if (!ackNoRecovery) {
      setError("Centang dulu pernyataan tidak ada recovery");
      return;
    }
    setBusy("setup");
    try {
      const { pkg: newPkg, vaultKey, privateKey } = await createVaultPackage(setupPassword);
      await postJson("/api/vault/key-package", newPkg);
      vaultKeyRef.current = vaultKey;
      privateKeyRef.current = privateKey;
      setPkg(newPkg);
      setSetupPassword("");
      setSetupConfirm("");
      setAckNoRecovery(false);
      setPhase("unlocked");
      setNotice("Vault dibuat dan terbuka. Selamat datang!");
      await refreshEntries(vaultKey);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Gagal membuat vault");
    } finally {
      setBusy(null);
    }
  };

  const handleUnlock = async () => {
    if (!pkg) return;
    setError(null);
    setBusy("unlock");
    try {
      const { vaultKey: key, privateKey } = await unlockVault(unlockPassword, pkg);
      vaultKeyRef.current = key;
      privateKeyRef.current = privateKey;
      setUnlockPassword("");
      setPhase("unlocked");
      setNotice(null);
      // Vault lama (belum punya pasangan RSA): buat & simpan sekarang
      // supaya bisa menerima/membagikan file dari sesi ini.
      if (!privateKey && !pkg.wrappedPrivateKey) {
        try {
          const gen = await generateShareKeyPair(key);
          const upgraded: VaultKeyPackage = {
            ...pkg,
            publicKey: gen.publicKey,
            wrappedPrivateKey: gen.wrappedPrivateKey,
            privateWrapIv: gen.privateWrapIv,
          };
          await patchJson("/api/vault/key-package", upgraded);
          setPkg(upgraded);
          privateKeyRef.current = gen.privateKey;
          setNotice("Kunci berbagi vault dibuat — sekarang Anda bisa berbagi file antar-user.");
        } catch {}
      }
      await refreshEntries(key);
      await refreshShared(privateKeyRef.current);
    } catch {
      setError("Password salah — vault tidak bisa dibuka");
    } finally {
      setBusy(null);
    }
  };

  const handleLock = () => {
    vaultKeyRef.current = null;
    privateKeyRef.current = null;
    setEntries([]);
    setSharedEntries([]);
    setSearchQuery("");
    setError(null);
    setNotice(null);
    setShowChangePassword(false);
    setPhase(pkg ? "locked" : "setup");
  };

  const handleUpload = async (fileList: FileList | null) => {
    const key = vaultKeyRef.current;
    if (!key || !fileList || fileList.length === 0) return;
    setError(null);
    setNotice(null);
    const files = Array.from(fileList);
    const failures: string[] = [];
    let uploaded = 0;
    for (let i = 0; i < files.length; i++) {
      const file = files[i];
      setBusy(`upload ${i + 1}/${files.length}`);
      if (file.size > VAULT_MAX_FILE_BYTES) {
        failures.push(`${file.name}: terlalu besar (maks ${formatFileSize(VAULT_MAX_FILE_BYTES)})`);
        continue;
      }
      try {
        const { ciphertext, meta } = await encryptVaultFile(file, key);
        const { metaCipher, metaIv } = await encryptVaultMetadata(meta, key);
        const created = await postJson<{ data: { file: { id: string } } }>("/api/vault/files", {
          metaCipher,
          metaIv,
          size: ciphertext.byteLength,
        });
        const entryId = created.data.file.id;
        // Blob biner memakai fetch mentah (helper JSON tidak untuk bytes);
        // sesi tetap terverifikasi via cookie same-origin.
        const res = await fetch(`/api/vault/files/${entryId}/blob`, {
          method: "PUT",
          body: ciphertext,
        });
        if (!res.ok) {
          await deleteJson(`/api/vault/files/${entryId}`).catch(() => undefined);
          throw new Error(`upload blob gagal (HTTP ${res.status})`);
        }
        uploaded += 1;
      } catch (e) {
        failures.push(`${file.name}: ${e instanceof Error ? e.message : "gagal"}`);
      }
    }
    setBusy(null);
    await refreshEntries(key);
    if (failures.length > 0) setError(failures.join(" · "));
    if (uploaded > 0) setNotice(`${uploaded} file terenkripsi dan tersimpan di vault.`);
  };

  const handleDownload = async (entry: DecryptedEntry) => {
    const key = vaultKeyRef.current;
    if (!key || !entry.meta) return;
    setBusy(`download:${entry.id}`);
    setError(null);
    try {
      const res = await fetch(`/api/vault/files/${entry.id}/blob`);
      if (!res.ok) throw new Error("Blob tidak ditemukan di server");
      const ciphertext = await res.arrayBuffer();
      const blob = await decryptVaultFile(entry.meta, key, ciphertext);
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = entry.meta.name;
      a.click();
      URL.revokeObjectURL(url);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Gagal mendekripsi file");
    } finally {
      setBusy(null);
    }
  };

  const closePreview = () => {
    if (preview) URL.revokeObjectURL(preview.url);
    setPreview(null);
  };

  /** Dekripsi ke blob lalu tampilkan preview (gambar/teks/PDF) tanpa mengunduh. */
  const handlePreview = async (entry: DecryptedEntry) => {
    const key = vaultKeyRef.current;
    if (!key || !entry.meta) return;
    setBusy(`preview:${entry.id}`);
    setError(null);
    try {
      const res = await fetch(`/api/vault/files/${entry.id}/blob`);
      if (!res.ok) throw new Error("Blob tidak ditemukan di server");
      const ciphertext = await res.arrayBuffer();
      const blob = await decryptVaultFile(entry.meta, key, ciphertext);
      const url = URL.createObjectURL(blob);
      const mime = entry.meta.mimeType || blob.type;
      let text: string | null = null;
      if (mime.startsWith("text/") || mime === "application/json") {
        const raw = await blob.text();
        text = raw.length > 200_000 ? `${raw.slice(0, 200_000)}\n…(dipotong untuk preview)` : raw;
      }
      setPreview({ entry, url, text });
    } catch (e) {
      setError(e instanceof Error ? e.message : "Gagal mendekripsi file");
    } finally {
      setBusy(null);
    }
  };

  const handleDelete = async (entry: DecryptedEntry) => {
    const key = vaultKeyRef.current;
    if (!key) return;
    setBusy(`delete:${entry.id}`);
    setError(null);
    try {
      await deleteJson(`/api/vault/files/${entry.id}`);
      setDeleteEntry(null);
      await refreshEntries(key);
      setNotice("File vault dihapus.");
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Gagal menghapus file vault");
    } finally {
      setBusy(null);
    }
  };

  const loadShares = useCallback(async (entryId: string) => {
    const res = await getJson<{ data: { shares: ShareRecipient[] } }>(
      `/api/vault/files/${entryId}/shares`
    );
    setShareList(res?.data.shares ?? []);
  }, []);

  const handleSendShare = async () => {
    const key = vaultKeyRef.current;
    if (!key || !shareEntry?.meta) return;
    setShareError(null);
    const email = shareEmail.trim().toLowerCase();
    if (!email) {
      setShareError("Isi email penerima dulu");
      return;
    }
    setBusy("share-send");
    try {
      const rawFileKey = await unwrapFileKeyRaw(shareEntry.meta, key);
      const fileKey = await importFileKey(rawFileKey);
      const { metaCipher, metaIv } = await encryptVaultMetadata(shareEntry.meta, fileKey);
      const pub = await getJson<{ data: { email: string; publicKey: string } }>(
        `/api/vault/public-key?email=${encodeURIComponent(email)}`
      );
      const publicKey = pub?.data.publicKey;
      if (!publicKey) throw new Error("Penerima belum membuat vault");
      const wrapped = await wrapFileKeyForRecipient(rawFileKey, publicKey);
      await postJson(`/api/vault/files/${shareEntry.id}/share`, {
        email,
        wrappedFileKey: wrapped,
        metaCipher,
        metaIv,
      });
      setShareEmail("");
      await loadShares(shareEntry.id);
    } catch (e) {
      setShareError(e instanceof ApiError ? e.message : "Gagal membagikan file");
    } finally {
      setBusy(null);
    }
  };

  const handleRevokeShare = async (shareId: string) => {
    if (!shareEntry) return;
    setShareError(null);
    try {
      await deleteJson(`/api/vault/files/${shareEntry.id}/shares/${shareId}`);
      await loadShares(shareEntry.id);
    } catch (e) {
      setShareError(e instanceof ApiError ? e.message : "Gagal mencabut share");
    }
  };

  const handleDownloadShared = async (entry: SharedEntry) => {
    const privateKey = privateKeyRef.current;
    if (!privateKey) return;
    setBusy(`download-shared:${entry.shareId}`);
    setError(null);
    try {
      const res = await fetch(`/api/vault/files/${entry.fileId}/blob`);
      if (!res.ok) throw new Error("Blob tidak ditemukan di server");
      const ciphertext = await res.arrayBuffer();
      const { blob, meta } = await decryptSharedVaultFile({
        metaCipher: entry.metaCipher,
        metaIv: entry.metaIv,
        wrappedFileKey: entry.wrappedFileKey,
        privateKey,
        ciphertext,
      });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = meta.name;
      a.click();
      URL.revokeObjectURL(url);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Gagal mendekripsi file yang dibagikan");
    } finally {
      setBusy(null);
    }
  };

  const handleChangePassword = async () => {
    const key = vaultKeyRef.current;
    if (!key) return;
    setError(null);
    if (newPassword.length < 8) {
      setError("Password baru minimal 8 karakter");
      return;
    }
    if (newPassword !== newPasswordConfirm) {
      setError("Konfirmasi password baru tidak cocok");
      return;
    }
    setBusy("change-password");
    try {
      const newPkg = await rewrapVaultKey(key, newPassword);
      await patchJson("/api/vault/key-package", newPkg);
      setPkg(newPkg);
      setNewPassword("");
      setNewPasswordConfirm("");
      setShowChangePassword(false);
      setNotice("Password vault diganti. File lama tetap bisa dibuka dengan password baru.");
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Gagal mengganti password");
    } finally {
      setBusy(null);
    }
  };

  const visibleEntries = useMemo(
    () => sortVaultEntries(filterVaultEntries(entries, searchQuery), sortKey),
    [entries, searchQuery, sortKey]
  );
  const visibleSharedEntries = useMemo(
    () => sortVaultEntries(filterVaultEntries(sharedEntries, searchQuery), sortKey),
    [sharedEntries, searchQuery, sortKey]
  );

  const cardCls = cn(
    "rounded-2xl border p-6",
    isDark ? "bg-[#141414] border-white/[0.06]" : "bg-white border-slate-200"
  );

  return (
    <div className="flex flex-col h-full">
      <Header title="Vault" showActions={false} user={user} />
      <div className={cn("flex-1 overflow-auto p-6", isDark ? "bg-[#0A0A0A]" : "bg-white")}>
        <div className="max-w-3xl mx-auto">
          {error && (
            <div className="mb-4 rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-sm text-red-500">
              {error}
            </div>
          )}
          {notice && (
            <div className="mb-4 rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-sm text-emerald-600">
              {notice}
            </div>
          )}

          {phase === "loading" && (
            <div className="space-y-2">
              {Array.from({ length: 3 }).map((_, i) => (
                <div
                  key={i}
                  className={cn("h-24 rounded-2xl animate-pulse", isDark ? "bg-[#1A1A1A]" : "bg-slate-100")}
                />
              ))}
            </div>
          )}

          {phase === "setup" && (
            <div className={cn(cardCls, "max-w-md mx-auto mt-6")}>
              <div className="flex items-center gap-3 mb-2">
                <ShieldCheck className="w-6 h-6 text-blue-500" />
                <h2 className={cn("text-lg font-semibold", isDark ? "text-zinc-50" : "text-slate-900")}>
                  Buat Vault Terenkripsi
                </h2>
              </div>
              <p className={cn("text-sm mb-4", isDark ? "text-zinc-400" : "text-slate-500")}>
                File di vault dienkripsi di browser Anda sebelum di-upload. Server hanya menyimpan
                ciphertext — tidak bisa membaca nama maupun isi file Anda.
              </p>
              <div className="space-y-3">
                <input
                  type="password"
                  autoComplete="new-password"
                  placeholder="Password vault (min. 8 karakter)"
                  value={setupPassword}
                  onChange={(e) => setSetupPassword(e.target.value)}
                  className={inputCls}
                />
                <input
                  type="password"
                  autoComplete="new-password"
                  placeholder="Ulangi password"
                  value={setupConfirm}
                  onChange={(e) => setSetupConfirm(e.target.value)}
                  className={inputCls}
                />
                <label
                  className={cn("flex items-start gap-2 text-xs", isDark ? "text-zinc-400" : "text-slate-500")}
                >
                  <input
                    type="checkbox"
                    checked={ackNoRecovery}
                    onChange={(e) => setAckNoRecovery(e.target.checked)}
                    className="mt-0.5"
                  />
                  Saya paham: lupa password vault berarti isi vault hilang permanen (tidak ada recovery).
                </label>
                <button
                  disabled={busy === "setup"}
                  onClick={() => void handleSetup()}
                  className={cn(primaryBtn, "w-full justify-center")}
                >
                  <Lock className="w-4 h-4" /> Buat Vault
                </button>
              </div>
            </div>
          )}

          {phase === "locked" && (
            <div className={cn(cardCls, "max-w-md mx-auto mt-6")}>
              <div className="flex items-center gap-3 mb-2">
                <Lock className="w-6 h-6 text-blue-500" />
                <h2 className={cn("text-lg font-semibold", isDark ? "text-zinc-50" : "text-slate-900")}>
                  Vault Terkunci
                </h2>
              </div>
              <p className={cn("text-sm mb-4", isDark ? "text-zinc-400" : "text-slate-500")}>
                Masukkan password vault untuk mendekripsinya di browser. Password tidak pernah
                dikirim ke server.
              </p>
              <div className="space-y-3">
                <input
                  type="password"
                  autoComplete="current-password"
                  placeholder="Password vault"
                  value={unlockPassword}
                  onChange={(e) => setUnlockPassword(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void handleUnlock();
                  }}
                  className={inputCls}
                />
                <button
                  disabled={busy === "unlock"}
                  onClick={() => void handleUnlock()}
                  className={cn(primaryBtn, "w-full justify-center")}
                >
                  <LockOpen className="w-4 h-4" /> Buka Vault
                </button>
              </div>
            </div>
          )}

          {phase === "unlocked" && (
            <>
              <div
                className={cn(
                  "mb-4 flex items-start gap-2.5 rounded-xl border px-3 py-2.5 text-xs",
                  isDark
                    ? "border-amber-500/25 bg-amber-500/[0.07] text-amber-200/90"
                    : "border-amber-300 bg-amber-50 text-amber-800"
                )}
              >
                <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
                <span>
                  Vault terbuka — kunci hanya ada di memori tab ini. Server tidak bisa membaca file
                  Anda, dan lupa password berarti hilang permanen. Kunci vault sebelum meninggalkan
                  komputer.
                </span>
              </div>

              <div className="flex flex-wrap items-center gap-2 mb-4">
                <label className={cn(primaryBtn, "cursor-pointer")}>
                  <Upload className="w-4 h-4" />
                  {busy?.startsWith("upload") ? `Mengenkripsi ${busy.slice("upload ".length)}…` : "Enkripsi & Upload"}
                  <input
                    type="file"
                    multiple
                    data-testid="vault-file-input"
                    className="hidden"
                    disabled={busy !== null && !busy.startsWith("upload")}
                    onChange={(e) => {
                      void handleUpload(e.target.files);
                      e.target.value = "";
                    }}
                  />
                </label>
                <button className={ghostBtn} onClick={() => setShowChangePassword((v) => !v)}>
                  <KeyRound className="w-4 h-4" /> Ganti Password
                </button>
                <span className="flex-1" />
                <button className={ghostBtn} onClick={handleLock}>
                  <Lock className="w-4 h-4" /> Kunci Vault
                </button>
              </div>

              <div className="flex flex-wrap items-center gap-2 mb-4">
                <div className="relative flex-1 min-w-[200px]">
                  <Search
                    className={cn(
                      "w-4 h-4 absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none",
                      isDark ? "text-zinc-500" : "text-slate-400"
                    )}
                  />
                  <input
                    type="search"
                    data-testid="vault-search-input"
                    placeholder='Cari di vault… (nama atau tipe, mis. "pdf")'
                    aria-label="Cari file vault"
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    className={cn(inputCls, "pl-9 pr-9")}
                  />
                  {searchQuery && (
                    <button
                      onClick={() => setSearchQuery("")}
                      className={cn(
                        "absolute right-2 top-1/2 -translate-y-1/2 p-1 rounded",
                        isDark ? "text-zinc-400 hover:text-zinc-100" : "text-slate-400 hover:text-slate-700"
                      )}
                      title="Bersihkan pencarian"
                      aria-label="Bersihkan pencarian"
                    >
                      <X className="w-4 h-4" />
                    </button>
                  )}
                </div>
                <select
                  value={sortKey}
                  onChange={(e) => setSortKey(e.target.value as VaultSortKey)}
                  className={cn(inputCls, "w-auto")}
                  aria-label="Urutkan vault"
                >
                  <option value="date">Tanggal terbaru</option>
                  <option value="name">Nama A–Z</option>
                  <option value="size">Ukuran terbesar</option>
                </select>
              </div>

              {searchQuery && (
                <p className={cn("text-xs mb-3", isDark ? "text-zinc-500" : "text-slate-500")}>
                  Menampilkan {visibleEntries.length} dari {entries.length} file vault
                  {sharedEntries.length > 0
                    ? ` · ${visibleSharedEntries.length} dari ${sharedEntries.length} dibagikan ke saya`
                    : ""}{" "}
                  untuk “{searchQuery}” — pencarian hanya di browser atas metadata terdekripsi.
                </p>
              )}

              {showChangePassword && (
                <div className={cn(cardCls, "mb-4 space-y-3")}>
                  <input
                    type="password"
                    autoComplete="new-password"
                    placeholder="Password baru (min. 8 karakter)"
                    value={newPassword}
                    onChange={(e) => setNewPassword(e.target.value)}
                    className={inputCls}
                  />
                  <input
                    type="password"
                    autoComplete="new-password"
                    placeholder="Ulangi password baru"
                    value={newPasswordConfirm}
                    onChange={(e) => setNewPasswordConfirm(e.target.value)}
                    className={inputCls}
                  />
                  <div className="flex gap-2 justify-end">
                    <button className={ghostBtn} onClick={() => setShowChangePassword(false)}>
                      Batal
                    </button>
                    <button
                      className={primaryBtn}
                      disabled={busy === "change-password"}
                      onClick={() => void handleChangePassword()}
                    >
                      Simpan Password Baru
                    </button>
                  </div>
                </div>
              )}

              {sharedEntries.length > 0 && (
                <div className="mb-6">
                  <h3 className={cn("text-sm font-semibold mb-2", isDark ? "text-zinc-100" : "text-slate-900")}>
                    Dibagikan ke saya
                  </h3>
                  <div className="space-y-2">
                    {visibleSharedEntries.length === 0 && searchQuery && (
                      <p className={cn("text-xs", isDark ? "text-zinc-500" : "text-slate-500")}>
                        Tidak ada file bersama yang cocok dengan “{searchQuery}”.
                      </p>
                    )}
                    {visibleSharedEntries.map((entry) => (
                      <div
                        key={entry.shareId}
                        className={cn(
                          "flex items-center gap-3 p-3 rounded-xl border transition-colors",
                          isDark
                            ? "bg-[#141414] border-white/[0.06] hover:bg-[#1A1A1A]"
                            : "bg-white border-slate-200 hover:bg-slate-50"
                        )}
                      >
                        {entry.meta ? (
                          <KoraFileIcon name={entry.meta.name} mimeType={entry.meta.mimeType} className="w-9 h-9 shrink-0" />
                        ) : (
                          <div
                            className={cn(
                              "w-9 h-9 rounded-lg flex items-center justify-center shrink-0",
                              isDark ? "bg-[#232323] text-zinc-500" : "bg-slate-100 text-slate-400"
                            )}
                          >
                            <Lock className="w-4 h-4" />
                          </div>
                        )}
                        <div className="min-w-0 flex-1">
                          <p className={cn("text-sm font-medium truncate", isDark ? "text-zinc-100" : "text-slate-900")}>
                            {entry.meta?.name ?? "(metadata tidak bisa didekripsi)"}
                          </p>
                          <p className={cn("text-xs truncate", isDark ? "text-zinc-500" : "text-slate-500")}>
                            dari {entry.ownerEmail ?? "pemilik"} · {formatDate(entry.createdAt)}
                          </p>
                        </div>
                        <button
                          disabled={!entry.meta || busy !== null}
                          onClick={() => void handleDownloadShared(entry)}
                          className={cn(
                            "p-2 rounded-lg disabled:opacity-40",
                            isDark ? "text-zinc-400 hover:bg-[#232323]" : "text-slate-500 hover:bg-slate-100"
                          )}
                          title="Download (dekripsi di browser)"
                        >
                          <Download className="w-4 h-4" />
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              )}

              {entries.length === 0 ? (
                <EmptyState
                  icon={<Lock className="w-12 h-12" />}
                  title="Vault kosong"
                  description="Klik Enkripsi & Upload untuk menyimpan file yang hanya bisa dibaca dengan password vault Anda"
                />
              ) : visibleEntries.length === 0 ? (
                <div
                  className={cn(
                    "rounded-2xl border p-8 text-center",
                    isDark ? "border-white/[0.06] bg-[#141414]" : "border-slate-200 bg-white"
                  )}
                >
                  <Search className={cn("w-8 h-8 mx-auto mb-3", isDark ? "text-zinc-500" : "text-slate-400")} />
                  <p className={cn("text-sm font-medium", isDark ? "text-zinc-100" : "text-slate-900")}>
                    Tidak ada vault yang cocok dengan “{searchQuery}”
                  </p>
                  <p className={cn("text-xs mt-1 mb-4", isDark ? "text-zinc-500" : "text-slate-500")}>
                    Pencarian berjalan hanya di browser atas nama/tipe yang terdekripsi.
                  </p>
                  <button className={ghostBtn} onClick={() => setSearchQuery("")}>
                    Bersihkan pencarian
                  </button>
                </div>
              ) : (
                <div className="space-y-2">
                  {visibleEntries.map((entry) => (
                    <div
                      key={entry.id}
                      className={cn(
                        "flex items-center gap-3 p-3 rounded-xl border transition-colors",
                        isDark
                          ? "bg-[#141414] border-white/[0.06] hover:bg-[#1A1A1A]"
                          : "bg-white border-slate-200 hover:bg-slate-50"
                      )}
                    >
                      {entry.meta ? (
                        <KoraFileIcon name={entry.meta.name} mimeType={entry.meta.mimeType} className="w-9 h-9 shrink-0" />
                      ) : (
                        <div
                          className={cn(
                            "w-9 h-9 rounded-lg flex items-center justify-center shrink-0",
                            isDark ? "bg-[#232323] text-zinc-500" : "bg-slate-100 text-slate-400"
                          )}
                        >
                          <Lock className="w-4 h-4" />
                        </div>
                      )}
                      <div className="min-w-0 flex-1">
                        <p className={cn("text-sm font-medium truncate", isDark ? "text-zinc-100" : "text-slate-900")}>
                          {entry.meta?.name ?? "(metadata tidak bisa didekripsi)"}
                        </p>
                        <p className={cn("text-xs", isDark ? "text-zinc-500" : "text-slate-500")}>
                          {entry.meta ? `${formatFileSize(entry.meta.size)} · ` : ""}
                          {formatDate(entry.createdAt)}
                        </p>
                      </div>
                      <button
                        disabled={!entry.meta || busy !== null}
                        onClick={() => {
                          setShareEntry(entry);
                          setShareError(null);
                          setShareEmail("");
                          void loadShares(entry.id);
                        }}
                        className={cn(
                          "p-2 rounded-lg disabled:opacity-40",
                          isDark ? "text-zinc-400 hover:bg-[#232323]" : "text-slate-500 hover:bg-slate-100"
                        )}
                        title="Bagikan ke user lain"
                      >
                        <Share2 className="w-4 h-4" />
                      </button>
                      <button
                        disabled={!entry.meta || busy !== null}
                        onClick={() => void handlePreview(entry)}
                        className={cn(
                          "p-2 rounded-lg disabled:opacity-40",
                          isDark ? "text-zinc-400 hover:bg-[#232323]" : "text-slate-500 hover:bg-slate-100"
                        )}
                        title="Preview (dekripsi di browser)"
                      >
                        <Eye className="w-4 h-4" />
                      </button>
                      <button
                        disabled={!entry.meta || busy !== null}
                        onClick={() => void handleDownload(entry)}
                        className={cn(
                          "p-2 rounded-lg disabled:opacity-40",
                          isDark ? "text-zinc-400 hover:bg-[#232323]" : "text-slate-500 hover:bg-slate-100"
                        )}
                        title="Download (dekripsi di browser)"
                      >
                        <Download className="w-4 h-4" />
                      </button>
                      <button
                        disabled={busy !== null}
                        onClick={() => setDeleteEntry(entry)}
                        className={cn(
                          "p-2 rounded-lg disabled:opacity-40",
                          isDark
                            ? "text-zinc-400 hover:bg-red-500/10 hover:text-red-400"
                            : "text-slate-500 hover:bg-red-50 hover:text-red-500"
                        )}
                        title="Hapus dari vault"
                      >
                        <Trash2 className="w-4 h-4" />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </>
          )}
        </div>
      </div>

      {shareEntry && (
        <Modal onClose={() => setShareEntry(null)} size="md">
          <ModalHeader
            title="Bagikan file vault"
            subtitle={shareEntry.meta?.name}
            onClose={() => setShareEntry(null)}
            icon={<Share2 className="w-4 h-4" />}
          />
          <ModalBody>
            <div className="px-4 py-4 space-y-4">
              <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-slate-500")}>
                File-key dibungkus kunci publik penerima — server tetap tidak bisa membaca file
                maupun metadata-nya. Penerima harus sudah membuat vault.
              </p>
              <div className="flex gap-2">
                <input
                  type="email"
                  placeholder="Email penerima (user Ravaa)"
                  value={shareEmail}
                  onChange={(e) => setShareEmail(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void handleSendShare();
                  }}
                  className={inputCls}
                />
                <button
                  className={primaryBtn}
                  disabled={busy === "share-send"}
                  onClick={() => void handleSendShare()}
                >
                  Bagikan
                </button>
              </div>
              {shareError && (
                <div className="rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-sm text-red-500">
                  {shareError}
                </div>
              )}
              {shareList.length > 0 && (
                <div>
                  <p className={cn("text-xs font-medium mb-2", isDark ? "text-zinc-400" : "text-slate-600")}>
                    Sudah dibagikan ke
                  </p>
                  <div className="space-y-1.5">
                    {shareList.map((s) => (
                      <div
                        key={s.id}
                        className={cn(
                          "flex items-center gap-2 rounded-lg border px-3 py-2",
                          isDark ? "border-white/[0.06] bg-[#232323]/50" : "border-slate-200 bg-slate-50"
                        )}
                      >
                        <span className={cn("text-sm flex-1 truncate", isDark ? "text-zinc-200" : "text-slate-700")}>
                          {s.recipientEmail ?? "(user terhapus)"}
                        </span>
                        <span className="text-[11px] text-zinc-500">{formatDate(s.createdAt)}</span>
                        <button
                          onClick={() => void handleRevokeShare(s.id)}
                          className="p-1.5 rounded-lg text-zinc-400 hover:text-red-500 hover:bg-red-500/10"
                          title="Cabut share"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </div>
          </ModalBody>
          <ModalFooter>
            <button className={ghostBtn} onClick={() => setShareEntry(null)}>
              Tutup
            </button>
          </ModalFooter>
        </Modal>
      )}

      {preview && (
        <Modal onClose={closePreview} size="lg">
          <ModalHeader
            title={preview.entry.meta?.name || "Preview"}
            subtitle="Didekripsi di browser — server tetap tidak bisa membaca"
            onClose={closePreview}
            icon={<Eye className="w-4 h-4" />}
          />
          <ModalBody>
            <div className="px-4 py-4">
              {(preview.entry.meta?.mimeType || "").startsWith("image/") ? (
                <img
                  src={preview.url}
                  alt={preview.entry.meta?.name}
                  className="mx-auto max-h-[60vh] w-auto object-contain rounded-lg"
                />
              ) : (preview.entry.meta?.mimeType || "") === "application/pdf" ? (
                <iframe
                  src={preview.url}
                  title={preview.entry.meta?.name}
                  className="w-full h-[60vh] rounded-lg border border-white/10"
                />
              ) : preview.text !== null ? (
                <pre
                  className={cn(
                    "max-h-[60vh] overflow-auto whitespace-pre-wrap break-words rounded-lg border p-3 text-xs",
                    isDark ? "border-white/[0.06] bg-[#0A0A0A] text-zinc-200" : "border-slate-200 bg-slate-50 text-slate-800"
                  )}
                >
                  {preview.text}
                </pre>
              ) : (
                <p className={cn("text-sm", isDark ? "text-zinc-400" : "text-slate-500")}>
                  Preview tidak tersedia untuk tipe file ini — unduh untuk membuka.
                </p>
              )}
            </div>
          </ModalBody>
          <ModalFooter>
            <button className={ghostBtn} onClick={closePreview}>
              Tutup
            </button>
            <button
              className={primaryBtn}
              onClick={() => {
                const entry = preview.entry;
                closePreview();
                void handleDownload(entry);
              }}
            >
              <Download className="w-4 h-4" /> Download
            </button>
          </ModalFooter>
        </Modal>
      )}

      {deleteEntry && (
        <Modal onClose={() => setDeleteEntry(null)} size="sm">
          <ModalHeader
            title="Hapus dari vault?"
            subtitle={deleteEntry.meta?.name}
            onClose={() => setDeleteEntry(null)}
            icon={<Trash2 className="w-4 h-4" />}
          />
          <ModalBody>
            <p className={cn("px-4 py-4 text-sm", isDark ? "text-zinc-400" : "text-slate-600")}>
              File terenkripsi dan blob-nya di server akan dihapus permanen. Tindakan ini tidak bisa
              dibatalkan.
            </p>
          </ModalBody>
          <ModalFooter>
            <button className={ghostBtn} onClick={() => setDeleteEntry(null)}>
              Batal
            </button>
            <button
              className="px-3 py-1.5 rounded-lg text-sm bg-red-500 hover:bg-red-600 text-white disabled:opacity-50"
              disabled={busy !== null}
              onClick={() => void handleDelete(deleteEntry)}
            >
              Hapus Permanen
            </button>
          </ModalFooter>
        </Modal>
      )}
    </div>
  );
}
