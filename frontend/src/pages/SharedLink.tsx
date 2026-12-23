//! Mirror `app/shared/[token]/page.tsx` — halaman share-link publik.
//!
//! Adaptasi (bukan perubahan perilaku): `use(params)` → `useParams()`,
//! `useRouter().push` → `useNavigate()`, plus redirect `/maintenance`
//! saat backend menandai `maintenance_block_shares` (pindah dari
//! `app/shared/layout.tsx` yang di server).

import { useState, useEffect, useCallback, useRef } from "react";
import { useParams, useNavigate } from "react-router-dom";
import {
  Play,
  Download,
  ExternalLink,
  Sun,
  Moon,
  Eye,
  Lock,
  Upload,
  FolderPlus,
  FileText,
  FileSpreadsheet,
  Presentation,
  ChevronDown,
  ChevronRight,
  StickyNote,
} from "lucide-react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { cn, formatFileSize, isImageFile, isVideoFile } from "@/lib/utils";
import { ApiError, getJsonStrict } from "@/lib/api";
import { collectDroppedFiles, toUploadFiles } from "@/lib/drop";
import { KoraFileIcon, KoraFolderIcon } from "@/components/drive/kora-icon";
import { useTheme } from "@/components/providers/theme-provider";
import { useUpload } from "@/components/providers/upload-provider";
import { CreateFolderModal } from "@/components/drive/create-folder-modal";
import { CreateTextFileModal } from "@/components/drive/create-text-file-modal";
import { CreateOfficeFileModal } from "@/components/drive/create-office-file-modal";
import type { OfficeTemplateKind } from "@/lib/office-templates";

interface SharedFile {
  id: string;
  name: string;
  mimeType: string;
  fileSize: string;
}

interface SharedFolder {
  id: string;
  name: string;
  files: SharedFile[];
  children: SharedFolder[];
}

interface SharedNote {
  id: string;
  title: string;
  content: string;
  updatedAt: string;
}

interface ShareInfo {
  id: string;
  permission: string;
  shareToken: string | null;
  sharedBy: {
    fullName: string | null;
    email: string;
  };
  file: SharedFile | null;
  folder: SharedFolder | null;
  note: SharedNote | null;
}

function FileCard({ file, token }: { file: SharedFile; token: string }) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const isImage = isImageFile(file.name);
  const isVideo = isVideoFile(file.name);

  return (
    <div
      className={cn(
        "group p-3 rounded-lg border transition-all duration-150 relative",
        isDark
          ? "bg-[#1A1A1A]/50 hover:bg-[#1A1A1A] border-white/[0.04]/50 hover:border-white/[0.04]"
          : "bg-white/80 hover:bg-white border-slate-200 hover:border-slate-300"
      )}
    >
      <a href={`/shared/preview/${token}/${file.id}`} className="block">
        <div
          className={cn(
            "aspect-square rounded-lg overflow-hidden mb-2.5",
            isDark ? "bg-[#232323]/50" : "bg-slate-200"
          )}
        >
          {isImage ? (
            <img
              src={`/api/files/${file.id}/raw?token=${token}`}
              alt={file.name}
              className="w-full h-full object-cover"
              loading="lazy"
            />
          ) : isVideo ? (
            <div className="relative w-full h-full">
              <video
                src={`/api/files/${file.id}/raw?token=${token}`}
                className="w-full h-full object-cover"
                preload="metadata"
                muted
              />
              <div className="absolute inset-0 flex items-center justify-center bg-black/30">
                <div className="w-10 h-10 rounded-full bg-white/20 backdrop-blur-sm flex items-center justify-center">
                  <Play className="w-5 h-5 text-white fill-white" />
                </div>
              </div>
            </div>
          ) : (
            <div className="w-full h-full flex items-center justify-center">
              <KoraFileIcon name={file.name} mimeType={file.mimeType} className="w-10 h-10" />
            </div>
          )}
        </div>
      </a>

      <div className="flex items-center gap-2">
        <div className="shrink-0">
          {isImage ? (
            <img
              src={`/api/files/${file.id}/raw?token=${token}`}
              className="w-4 h-4 rounded object-cover"
              alt=""
            />
          ) : (
            <KoraFileIcon name={file.name} mimeType={file.mimeType} className="w-4 h-4" />
          )}
        </div>
        <a
          href={`/shared/preview/${token}/${file.id}`}
          className={cn(
            "text-sm font-medium truncate hover:text-blue-400 transition-colors flex-1",
            isDark ? "text-white" : "text-slate-900"
          )}
        >
          {file.name}
        </a>
        <a
          href={`/api/files/${file.id}/download?token=${token}`}
          className={cn(
            "p-1 opacity-0 group-hover:opacity-100 transition-opacity shrink-0",
            isDark ? "text-zinc-400 hover:text-slate-900" : "text-zinc-500 hover:text-slate-900"
          )}
          title="Download"
          onClick={(e) => e.stopPropagation()}
        >
          <Download className="w-4 h-4" />
        </a>
      </div>

      <p className={cn("text-xs mt-1", isDark ? "text-zinc-500" : "text-zinc-400")}>
        {formatFileSize(Number(file.fileSize))}
      </p>
    </div>
  );
}

function FolderCard({
  folder,
  onOpen,
}: {
  folder: SharedFolder;
  onOpen: () => void;
}) {
  const { theme } = useTheme();
  const isDark = theme === "dark";

  return (
    <button
      onClick={onOpen}
      className={cn(
        "group p-3 rounded-lg border transition-all duration-150 text-left",
        isDark
          ? "bg-[#1A1A1A]/50 hover:bg-[#1A1A1A] border-white/[0.04]/50 hover:border-white/[0.04]"
          : "bg-white/80 hover:bg-white border-slate-200 hover:border-slate-300"
      )}
    >
      <div
        className={cn(
          "aspect-square rounded-lg overflow-hidden mb-2.5 flex items-center justify-center",
          isDark ? "bg-[#232323]/50" : "bg-slate-200"
        )}
      >
        <KoraFolderIcon className="w-10 h-10" />
      </div>
      <p className={cn("text-sm font-medium truncate", isDark ? "text-white" : "text-slate-900")}>
        {folder.name}
      </p>
    </button>
  );
}

export default function SharedLinkPage() {
  const { token = "" } = useParams<{ token: string }>();
  const navigate = useNavigate();
  const { theme, toggleTheme } = useTheme();
  const isDark = theme === "dark";
  const { addFiles, openFilePicker, openFolderPicker, setFolderTarget, registerRefresh } =
    useUpload();
  const [share, setShare] = useState<ShareInfo | null>(null);
  const [currentFolder, setCurrentFolder] = useState<SharedFolder | null>(null);
  const [currentFolderId, setCurrentFolderId] = useState<string | null>(null);
  const currentFolderIdRef = useRef<string | null>(null);
  const [ancestors, setAncestors] = useState<{ id: string; name: string }[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [needsPassword, setNeedsPassword] = useState(false);
  const [passwordInput, setPasswordInput] = useState("");
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const [passwordLoading, setPasswordLoading] = useState(false);
  const [showUploadMenu, setShowUploadMenu] = useState(false);
  const [showCreateFolderModal, setShowCreateFolderModal] = useState(false);
  const [showCreateTextFileModal, setShowCreateTextFileModal] = useState(false);
  const [showCreateOfficeKind, setShowCreateOfficeKind] = useState<OfficeTemplateKind | null>(null);
  const [isDraggingOver, setIsDraggingOver] = useState(false);
  const uploadMenuRef = useRef<HTMLDivElement>(null);
  // Hardcoded branding for personal use
  const appName = "Ravaa Drive";
  const appLogo = "/logo.svg";
  const [logoError, setLogoError] = useState(false);

  // Close the upload dropdown when clicking anywhere outside it. A fixed
  // backdrop does NOT work here: the header's backdrop-blur creates a
  // stacking context that the (later) content div paints over, so the
  // backdrop would never receive the click (same pattern as the dashboard
  // Header — document-level mousedown + a ref).
  useEffect(() => {
    const handleClickOutside = (e: MouseEvent) => {
      if (uploadMenuRef.current && !uploadMenuRef.current.contains(e.target as Node)) {
        setShowUploadMenu(false);
      }
    };
    document.addEventListener("mousedown", handleClickOutside);
    return () => document.removeEventListener("mousedown", handleClickOutside);
  }, []);

  const canEdit = share?.permission === "edit" && !!share?.folder;

  // Anonymous visitors have no "drive root": at the root of the share page
  // the target IS the shared folder itself. Passing null would mean the
  // owner's drive root, which the token API correctly rejects.
  const targetFolderId = currentFolderId ?? share?.folder?.id ?? null;

  const loadFolder = useCallback(
    async (folderId: string | null, pwd?: string) => {
      try {
        const pw = pwd !== undefined ? pwd : passwordInput;
        const params = new URLSearchParams();
        if (folderId) params.set("folder", folderId);
        if (pw) params.set("password", pw);
        const url = `/api/shared/${token}${params.toString() ? `?${params.toString()}` : ""}`;
        const data = await getJsonStrict<{ data: { share: any; ancestors?: any[] } }>(url);
        setShare(data.data.share);
        setCurrentFolder(data.data.share.folder);
        setAncestors(data.data.ancestors || []);
        setError(null);
        setNeedsPassword(false);
        setPasswordError(null);
      } catch (e: any) {
        // 503 = maintenance_block_shares (pengganti redirect server
        // /maintenance); body 401 membawa needsPassword (ApiError.body).
        if (e instanceof ApiError && e.status === 503) {
          navigate("/maintenance", { replace: true });
          return;
        }
        const body: any = e instanceof ApiError ? e.body : null;
        if (body?.needsPassword || (e instanceof ApiError && e.status === 401)) {
          setNeedsPassword(true);
          setPasswordError(e instanceof ApiError ? e.message : "Password required");
        } else if (e instanceof ApiError) {
          setError(e.message);
        } else {
          setError("Failed to load shared content");
        }
      }
    },
    [token, passwordInput, navigate]
  );

  // Keep the ref in sync so the refresh callback never goes stale.
  useEffect(() => {
    currentFolderIdRef.current = currentFolderId;
  }, [currentFolderId]);

  const loadCurrent = useCallback(() => {
    loadFolder(currentFolderIdRef.current);
  }, [loadFolder]);

  // Initial load
  useEffect(() => {
    setIsLoading(true);
    loadFolder(null).finally(() => setIsLoading(false));
  }, [loadFolder]);

  // Point the global upload widget at the folder being viewed. The token
  // signs the upload requests so anonymous link editors can upload here.
  useEffect(() => {
    if (canEdit) {
      setFolderTarget(targetFolderId, token);
    }
  }, [targetFolderId, canEdit, token, setFolderTarget]);

  // After an upload batch finishes, reload the current folder.
  useEffect(() => {
    registerRefresh(loadCurrent);
    return () => registerRefresh(null);
  }, [registerRefresh, loadCurrent]);

  const navigateTo = useCallback(
    (folderId: string | null) => {
      setCurrentFolderId(folderId);
      loadFolder(folderId);
    },
    [loadFolder]
  );

  const handleCreateTextFile = useCallback(async () => {
    setShowCreateTextFileModal(true);
  }, []);

  const handleTextFileCreated = useCallback(
    (file: { id: string }) => {
      setShowCreateTextFileModal(false);
      navigate(`/shared/preview/${token}/${file.id}`);
    },
    [token, navigate]
  );

  const handleOfficeFileCreated = useCallback(
    (file: { id: string }) => {
      setShowCreateOfficeKind(null);
      loadCurrent();
      // Open the Collabora editor for the new document in a new tab
      // (public link access: pass the share token).
      window.open(`/office/${file.id}?token=${encodeURIComponent(token)}`, "_blank", "noopener");
    },
    [token, loadCurrent]
  );

  const handleCreateFolderComplete = useCallback(() => {
    setShowCreateFolderModal(false);
    loadCurrent();
  }, [loadCurrent]);

  const handleDragOver = useCallback(
    (e: React.DragEvent) => {
      if (!canEdit) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "copy";
      setIsDraggingOver(true);
    },
    [canEdit]
  );

  const handleDragLeave = useCallback((e: React.DragEvent) => {
    if (e.currentTarget.contains(e.relatedTarget as Node)) return;
    setIsDraggingOver(false);
  }, []);

  const handleDrop = useCallback(
    (e: React.DragEvent) => {
      e.preventDefault();
      setIsDraggingOver(false);
      if (!canEdit) return;
      // Folder dari OS tidak muncul di dataTransfer.files — traversal entry dulu.
      void collectDroppedFiles(e.dataTransfer).then((dropped) => {
        if (dropped.files.length === 0 && dropped.dirs.length === 0) return;
        const { files, isFolder, dirs } = toUploadFiles(dropped);
        addFiles(files, isFolder, dirs);
      });
    },
    [canEdit, addFiles]
  );

  const handlePasswordSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!passwordInput.trim()) return;
    setPasswordLoading(true);
    setPasswordError(null);
    await loadFolder(currentFolderIdRef.current, passwordInput.trim());
    setPasswordLoading(false);
  };

  if (isLoading) {
    return (
      <div
        className={cn(
          "min-h-screen flex items-center justify-center",
          isDark ? "bg-[#0A0A0A]" : "bg-slate-100"
        )}
      >
        <div className="animate-spin rounded-full h-6 w-6 border-b-2 border-blue-500"></div>
      </div>
    );
  }

  if (needsPassword) {
    return (
      <div
        className={cn(
          "min-h-screen flex flex-col items-center justify-center p-6",
          isDark ? "bg-[#0A0A0A]" : "bg-slate-100"
        )}
      >
        <div
          className={cn(
            "w-full max-w-sm p-6 rounded-xl border shadow-lg",
            isDark ? "bg-[#141414] border-white/[0.03]" : "bg-white border-slate-200"
          )}
        >
          <div className="flex items-center gap-3 mb-4">
            <div className="w-10 h-10 rounded-full bg-amber-500/20 flex items-center justify-center">
              <Lock className="w-5 h-5 text-amber-500" />
            </div>
            <div>
              <h1
                className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}
              >
                Link diproteksi password
              </h1>
              <p className={cn("text-xs", isDark ? "text-zinc-500" : "text-zinc-500")}>
                Masukkan password yang dibagikan via WA
              </p>
            </div>
          </div>
          <form onSubmit={handlePasswordSubmit} className="space-y-3">
            <input
              type="password"
              placeholder="Password"
              value={passwordInput}
              onChange={(e) => setPasswordInput(e.target.value)}
              className={cn(
                "w-full px-3 py-2.5 text-sm rounded-lg border focus:outline-none focus:ring-2 focus:ring-blue-500",
                isDark
                  ? "bg-[#1A1A1A] border-white/[0.04] text-white placeholder-zinc-500"
                  : "bg-slate-50 border-slate-200 text-white placeholder-zinc-500"
              )}
              autoFocus
            />
            {passwordError && <p className="text-xs text-red-400">{passwordError}</p>}
            <button
              type="submit"
              disabled={passwordLoading || !passwordInput.trim()}
              className="w-full py-2.5 text-sm font-medium bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors disabled:opacity-50 flex items-center justify-center gap-2"
            >
              {passwordLoading ? (
                <div className="w-4 h-4 border-2 border-white/30 border-t-white rounded-full animate-spin" />
              ) : (
                <>
                  <Eye className="w-4 h-4" /> Buka Link
                </>
              )}
            </button>
          </form>
          <p
            className={cn(
              "text-[11px] text-center mt-3",
              isDark ? "text-zinc-500" : "text-zinc-400"
            )}
          >
            Hubungi pemilik link jika tidak tahu password
          </p>
        </div>
      </div>
    );
  }

  if (error || !share) {
    return (
      <div
        className={cn(
          "min-h-screen flex flex-col items-center justify-center",
          isDark ? "bg-[#0A0A0A]" : "bg-slate-100"
        )}
      >
        <p className={cn("mb-4", isDark ? "text-zinc-400" : "text-zinc-400")}>
          {error || "Share not found"}
        </p>
        <button
          onClick={() => navigate("/login")}
          className="px-4 py-2 bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors text-sm"
        >
          Go to Login
        </button>
      </div>
    );
  }

  const sharedFile = share.file;
  const sharedFolder = share.folder;
  const sharedNote = share.note;
  const isImage = sharedFile ? isImageFile(sharedFile.name) : false;
  const isVideo = sharedFile ? isVideoFile(sharedFile.name) : false;
  const folder = currentFolder || sharedFolder;

  return (
    <div className={cn("min-h-screen", isDark ? "bg-[#0A0A0A]" : "bg-slate-100")}>
      {/* Header — relative z-50 so the upload dropdown paints above the
          content below (backdrop-blur alone would trap it in a stacking
          context that later siblings cover). */}
      <div
        className={cn(
          "h-12 backdrop-blur-sm relative z-50 flex items-center justify-between px-4 border-b",
          isDark ? "border-white/[0.04]/50 bg-[#141414]/50" : "border-slate-200 bg-white/70"
        )}
      >
        <div className="flex items-center gap-3">
          <div className="w-8 h-8 flex items-center justify-center flex-shrink-0 overflow-hidden rounded-lg">
            {!logoError ? (
              <img
                src={appLogo}
                alt={appName}
                className="w-full h-full object-contain"
                onError={() => setLogoError(true)}
              />
            ) : (
              <div className="w-8 h-8 bg-gradient-to-br from-blue-500 to-purple-600 rounded-lg flex items-center justify-center">
                <svg
                  className="w-5 h-5 text-white"
                  fill="none"
                  stroke="currentColor"
                  viewBox="0 0 24 24"
                >
                  <path
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    strokeWidth={2}
                    d="M3 7v10a2 2 0 002 2h14a2 2 0 002-2V9a2 2 0 00-2-2h-6l-2-2H5a2 2 0 00-2 2z"
                  />
                </svg>
              </div>
            )}
          </div>
          <div>
            <h1 className={cn("text-sm font-medium", isDark ? "text-white" : "text-slate-900")}>
              {appName}
            </h1>
            <p className={cn("text-xs", isDark ? "text-zinc-500" : "text-zinc-500")}>
              Shared with you{canEdit ? " · Can edit" : ""}
            </p>
          </div>
        </div>
        <div className="flex items-center gap-2">
          <button
            onClick={toggleTheme}
            title={isDark ? "Switch to light mode" : "Switch to dark mode"}
            className={cn(
              "h-8 w-8 flex items-center justify-center rounded-lg transition-colors",
              isDark
                ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
            )}
          >
            {isDark ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
          </button>
          {sharedFile && (
            <a
              href={`/api/files/${sharedFile.id}/download?token=${token}`}
              className={cn(
                "flex items-center gap-1.5 px-3 py-1.5 text-sm rounded-lg transition-colors",
                isDark
                  ? "bg-[#1A1A1A] hover:bg-[#232323] text-white"
                  : "bg-white hover:bg-slate-200 text-slate-900 border border-slate-200"
              )}
            >
              <Download className="w-3.5 h-3.5" />
              Download
            </a>
          )}
          {canEdit && (
            <>
              <button
                onClick={() => setShowCreateFolderModal(true)}
                className={cn(
                  "flex items-center gap-1.5 px-3 py-1.5 text-sm rounded-lg transition-colors",
                  isDark
                    ? "bg-[#1A1A1A] hover:bg-[#232323] text-white"
                    : "bg-white hover:bg-slate-200 text-slate-900 border border-slate-200"
                )}
              >
                <FolderPlus className="w-3.5 h-3.5" />
                <span className="hidden sm:inline">New Folder</span>
              </button>
              <div className="relative" ref={uploadMenuRef}>
                <button
                  onClick={() => setShowUploadMenu((v) => !v)}
                  className="flex items-center gap-1.5 px-3 py-1.5 text-sm bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors"
                >
                  <Upload className="w-3.5 h-3.5" />
                  <span className="hidden sm:inline">Upload</span>
                  <ChevronDown
                    className={cn("w-3 h-3 transition-transform", showUploadMenu && "rotate-180")}
                  />
                </button>
                {showUploadMenu && (
                  <div
                    className={cn(
                      "absolute right-0 top-full mt-1 z-50 w-48 rounded-lg border shadow-xl py-1",
                      isDark ? "bg-[#1A1A1A] border-white/[0.04]" : "bg-white border-slate-200"
                    )}
                  >
                    <button
                      onClick={() => {
                        setShowUploadMenu(false);
                        openFilePicker();
                      }}
                      className={cn(
                        "w-full flex items-center gap-2 px-3 py-2 text-sm transition-colors",
                        isDark ? "text-zinc-200 hover:bg-[#232323]" : "text-zinc-300 hover:bg-slate-100"
                      )}
                    >
                      <Upload className="w-4 h-4" />
                      Upload Files
                    </button>
                    <button
                      onClick={() => {
                        setShowUploadMenu(false);
                        openFolderPicker();
                      }}
                      className={cn(
                        "w-full flex items-center gap-2 px-3 py-2 text-sm transition-colors",
                        isDark ? "text-zinc-200 hover:bg-[#232323]" : "text-zinc-300 hover:bg-slate-100"
                      )}
                    >
                      <FolderPlus className="w-4 h-4" />
                      Upload Folder
                    </button>
                    <button
                      onClick={() => {
                        setShowUploadMenu(false);
                        handleCreateTextFile();
                      }}
                      className={cn(
                        "w-full flex items-center gap-2 px-3 py-2 text-sm transition-colors",
                        isDark ? "text-zinc-200 hover:bg-[#232323]" : "text-zinc-300 hover:bg-slate-100"
                      )}
                    >
                      <FileText className="w-4 h-4" />
                      New Text File
                    </button>
                    <button
                      onClick={() => {
                        setShowUploadMenu(false);
                        setShowCreateOfficeKind("word");
                      }}
                      className={cn(
                        "w-full flex items-center gap-2 px-3 py-2 text-sm transition-colors",
                        isDark ? "text-zinc-200 hover:bg-[#232323]" : "text-zinc-300 hover:bg-slate-100"
                      )}
                    >
                      <FileText className="w-4 h-4 text-blue-400" />
                      New Word Document
                    </button>
                    <button
                      onClick={() => {
                        setShowUploadMenu(false);
                        setShowCreateOfficeKind("spreadsheet");
                      }}
                      className={cn(
                        "w-full flex items-center gap-2 px-3 py-2 text-sm transition-colors",
                        isDark ? "text-zinc-200 hover:bg-[#232323]" : "text-zinc-300 hover:bg-slate-100"
                      )}
                    >
                      <FileSpreadsheet className="w-4 h-4 text-green-400" />
                      New Spreadsheet
                    </button>
                    <button
                      onClick={() => {
                        setShowUploadMenu(false);
                        setShowCreateOfficeKind("presentation");
                      }}
                      className={cn(
                        "w-full flex items-center gap-2 px-3 py-2 text-sm transition-colors",
                        isDark ? "text-zinc-200 hover:bg-[#232323]" : "text-zinc-300 hover:bg-slate-100"
                      )}
                    >
                      <Presentation className="w-4 h-4 text-orange-400" />
                      New Presentation
                    </button>
                  </div>
                )}
              </div>
            </>
          )}
          <button
            onClick={() => navigate("/login")}
            className="flex items-center gap-1.5 px-3 py-1.5 text-sm bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors"
          >
            <ExternalLink className="w-3.5 h-3.5" />
            Open in Drive
          </button>
        </div>
      </div>

      {/* Single File View */}
      {sharedFile && !sharedFolder && !sharedNote && (
        <div className="flex items-center justify-center p-8">
          <div className="w-full max-w-sm">
            <div
              className={cn(
                "rounded-xl border overflow-hidden",
                isDark ? "bg-[#1A1A1A]/50 border-white/[0.04]/50" : "bg-white/80 border-slate-200"
              )}
            >
              <a href={`/shared/preview/${token}/${sharedFile.id}`} className="block">
                <div
                  className={cn(
                    "aspect-video sm:aspect-square flex items-center justify-center overflow-hidden",
                    isDark ? "bg-[#232323]/50" : "bg-slate-200"
                  )}
                >
                  {isImage ? (
                    <img
                      src={`/api/files/${sharedFile.id}/raw?token=${token}`}
                      alt={sharedFile.name}
                      className="w-full h-full object-contain"
                      loading="lazy"
                    />
                  ) : isVideo ? (
                    <div className="relative w-full h-full">
                      <video
                        src={`/api/files/${sharedFile.id}/raw?token=${token}`}
                        className="w-full h-full object-contain"
                        preload="metadata"
                        muted
                      />
                      <div className="absolute inset-0 flex items-center justify-center bg-black/30">
                        <div className="w-12 h-12 rounded-full bg-white/20 backdrop-blur-sm flex items-center justify-center">
                          <Play className="w-6 h-6 text-white fill-white" />
                        </div>
                      </div>
                    </div>
                  ) : (
                    <KoraFileIcon
                      name={sharedFile.name}
                      mimeType={sharedFile.mimeType}
                      className="w-16 h-16"
                    />
                  )}
                </div>
              </a>
              <div className="p-4">
                <h2
                  className={cn(
                    "text-base font-semibold truncate",
                    isDark ? "text-white" : "text-slate-900"
                  )}
                >
                  {sharedFile.name}
                </h2>
                <p className={cn("text-xs mt-1", isDark ? "text-zinc-500" : "text-zinc-500")}>
                  {formatFileSize(Number(sharedFile.fileSize))}
                </p>
                <div className="flex gap-2 mt-4">
                  <a
                    href={`/shared/preview/${token}/${sharedFile.id}`}
                    className="flex-1 flex items-center justify-center gap-1.5 px-3 py-2 text-sm font-medium bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors"
                  >
                    <Eye className="w-4 h-4" />
                    Preview
                  </a>
                  <a
                    href={`/api/files/${sharedFile.id}/download?token=${token}`}
                    className={cn("flex-1 flex items-center justify-center gap-1.5 px-3 py-2 text-sm font-medium rounded-lg transition-colors", isDark ? "bg-[#232323] hover:bg-zinc-700 text-white" : "bg-slate-100 hover:bg-slate-200 text-slate-900")}
                  >
                    <Download className="w-4 h-4" />
                    Download
                  </a>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Note View */}
      {sharedNote && (
        <div className="flex items-center justify-center p-4 md:p-8">
          <div
            className={cn(
              "w-full max-w-3xl rounded-xl border overflow-hidden p-6 md:p-10",
              isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200"
            )}
          >
            <div className="flex items-start gap-4 mb-6">
              <div className="w-12 h-12 rounded-xl flex items-center justify-center shrink-0 bg-blue-500/10 text-blue-500">
                <StickyNote className="w-6 h-6" />
              </div>
              <div className="flex-1 min-w-0">
                <h1
                  className={cn(
                    "text-2xl font-bold truncate",
                    isDark ? "text-white" : "text-slate-900"
                  )}
                >
                  {sharedNote.title}
                </h1>
                <p className={cn("text-sm mt-1", isDark ? "text-zinc-500" : "text-zinc-500")}>
                  Last updated: {new Date(sharedNote.updatedAt).toLocaleDateString()}
                </p>
              </div>
            </div>

            <div
              className={cn(
                "text-sm prose prose-slate max-w-none mt-8",
                isDark && "prose-invert"
              )}
            >
              <ReactMarkdown remarkPlugins={[remarkGfm]}>{sharedNote.content}</ReactMarkdown>
            </div>
          </div>
        </div>
      )}

      {/* Folder View */}
      {sharedFolder && folder && (
        <div
          className="relative"
          onDragOver={handleDragOver}
          onDragLeave={handleDragLeave}
          onDrop={handleDrop}
        >
          {isDraggingOver && canEdit && (
            <div className="fixed inset-0 z-40 bg-blue-500/20 border-2 border-dashed border-blue-500 flex items-center justify-center pointer-events-none">
              <div className="text-center">
                <div className="w-16 h-16 bg-blue-500/30 rounded-full flex items-center justify-center mx-auto mb-4">
                  <svg
                    className="w-8 h-8 text-blue-400"
                    fill="none"
                    stroke="currentColor"
                    viewBox="0 0 24 24"
                  >
                    <path
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      strokeWidth={2}
                      d="M7 16a4 4 0 01-.88-7.903A5 5 0 1115.9 6L16 6a5 5 0 011 9.9M15 13l-3-3m0 0l-3 3m3-3v12"
                    />
                  </svg>
                </div>
                <p className="text-lg font-medium text-white">Drop files to upload</p>
                <p className="text-sm text-blue-200">Release to upload to this folder</p>
              </div>
            </div>
          )}

          <div className="flex items-center justify-center p-8">
            <div className="w-full max-w-4xl">
              {/* Breadcrumb */}
              <div className="flex items-center gap-1 mb-4 flex-wrap">
                {ancestors.length > 0 ? (
                  ancestors.map((crumb, i) => {
                    const isLast = i === ancestors.length - 1;
                    return (
                      <div key={crumb.id} className="flex items-center gap-1">
                        {i > 0 && (
                          <ChevronRight
                            className={cn(
                              "w-3.5 h-3.5",
                              isDark ? "text-zinc-400" : "text-zinc-400"
                            )}
                          />
                        )}
                        {isLast ? (
                          <span
                            className={cn(
                              "text-sm font-medium",
                              isDark ? "text-white" : "text-slate-900"
                            )}
                          >
                            {crumb.name}
                          </span>
                        ) : (
                          <button
                            onClick={() => navigateTo(crumb.id)}
                            className={cn(
                              "text-sm hover:underline transition-colors",
                              isDark
                                ? "text-zinc-400 hover:text-slate-900"
                                : "text-zinc-500 hover:text-slate-900"
                            )}
                          >
                            {crumb.name}
                          </button>
                        )}
                      </div>
                    );
                  })
                ) : (
                  <span
                    className={cn(
                      "text-sm font-medium",
                      isDark ? "text-white" : "text-slate-900"
                    )}
                  >
                    {folder.name}
                  </span>
                )}
              </div>

              {/* Subfolders */}
              {folder.children.length > 0 && (
                <div className="mb-6">
                  <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 gap-2">
                    {folder.children.map((child) => (
                      <FolderCard
                        key={child.id}
                        folder={child}
                        onOpen={() => navigateTo(child.id)}
                      />
                    ))}
                  </div>
                </div>
              )}

              {/* Files */}
              {folder.files.length > 0 && (
                <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 gap-2">
                  {folder.files.map((file) => (
                    <FileCard key={file.id} file={file} token={token} />
                  ))}
                </div>
              )}

              {/* Empty state */}
              {folder.children.length === 0 && folder.files.length === 0 && (
                <div
                  className={cn(
                    "rounded-xl border border-dashed p-10 text-center",
                    isDark ? "border-white/[0.04]" : "border-slate-300"
                  )}
                >
                  <p className={cn("text-sm mb-4", isDark ? "text-zinc-400" : "text-zinc-400")}>
                    {canEdit
                      ? "Nothing here yet — upload files or create a folder."
                      : "Nothing has been shared into this folder yet."}
                  </p>
                  {canEdit && (
                    <div className="flex items-center justify-center gap-2">
                      <button
                        onClick={openFilePicker}
                        className="flex items-center gap-1.5 px-4 py-2 text-sm font-medium bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors"
                      >
                        <Upload className="w-4 h-4" />
                        Upload files
                      </button>
                      <button
                        onClick={() => setShowCreateFolderModal(true)}
                        className={cn("flex items-center gap-1.5 px-4 py-2 text-sm font-medium rounded-lg transition-colors", isDark ? "bg-[#232323] hover:bg-zinc-700 text-white" : "bg-slate-100 hover:bg-slate-200 text-slate-900")}
                      >
                        <FolderPlus className="w-4 h-4" />
                        New Folder
                      </button>
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>
        </div>
      )}

      {showCreateFolderModal && (
        <CreateFolderModal
          folderId={targetFolderId}
          token={canEdit ? token : undefined}
          onClose={() => setShowCreateFolderModal(false)}
          onComplete={handleCreateFolderComplete}
        />
      )}

      {showCreateTextFileModal && (
        <CreateTextFileModal
          folderId={targetFolderId}
          token={canEdit ? token : undefined}
          onClose={() => setShowCreateTextFileModal(false)}
          onCreated={handleTextFileCreated}
        />
      )}

      {showCreateOfficeKind && (
        <CreateOfficeFileModal
          folderId={targetFolderId}
          kind={showCreateOfficeKind}
          token={canEdit ? token : undefined}
          onClose={() => setShowCreateOfficeKind(null)}
          onCreated={handleOfficeFileCreated}
        />
      )}
    </div>
  );
}
