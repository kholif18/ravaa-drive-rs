//! Halaman preview file — mirror `app/preview/[fileId]/page.tsx`.
//!
//! Full-screen (tanpa dashboard shell), navigasi ←/→ antar sibling,
//! Escape kembali ke folder berisi, editor teks inline (TextPreview),
//! lightbox gambar, share & version history.

import { useState, useEffect, useCallback, useMemo } from "react";
import { ApiError, getJson, patchJson } from "@/lib/api";
import { useLocation, useNavigate, useParams } from "react-router-dom";
import {
  Download,
  Star,
  Trash2,
  ChevronLeft,
  ChevronRight,
  Music,
  X,
  Share2,
  Sun,
  Moon,
  History,
  Pencil,
  Maximize,
  ExternalLink,
} from "lucide-react";
import {
  cn,
  formatFileSize,
  formatDate,
  isImageFile,
  isVideoFile,
  isAudioFile,
  isPdfFile,
  isTextFile,
  isOfficeFile,
} from "@/lib/utils";
import { KoraFileIcon } from "@/components/drive/kora-icon";
import { ShareDialog } from "@/components/drive/share-dialog";
import { VersionsDialog } from "@/components/drive/versions-dialog";
import { TextPreview } from "@/components/drive/text-preview";
import { PhotoLightbox } from "@/components/drive/photo-lightbox";
import { IdleLogout } from "@/components/auth/idle-logout";
import { useTheme } from "@/components/providers/theme-provider";

interface FileInfo {
  id: string;
  name: string;
  mimeType: string;
  // BigInt Prisma → string via sanitizeBigInt (Number() dipakai saat render).
  fileSize: string;
  isStarred: boolean;
  createdAt: string;
  updatedAt: string;
  filePath: string;
  folderId: string | null;
}

interface FileListItem {
  id: string;
  name: string;
  mimeType: string;
}

export default function PreviewPage() {
  const { fileId } = useParams<{ fileId: string }>();
  const location = useLocation();
  // Diklik dari overlay play kartu video (`?play=1`) → video langsung jalan;
  // navigasi normal (klik 2x / ←/→ sibling) tetap tanpa autoplay.
  const autoPlay = new URLSearchParams(location.search).get("play") === "1";
  const router = useNavigate();
  const { theme, toggleTheme } = useTheme();
  const isDark = theme === "dark";
  const [file, setFile] = useState<FileInfo | null>(null);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [siblings, setSiblings] = useState<FileListItem[]>([]);
  const [currentIndex, setCurrentIndex] = useState(-1);
  const [showShare, setShowShare] = useState(false);
  const [showVersions, setShowVersions] = useState(false);
  const [showLightbox, setShowLightbox] = useState(false);
  const [canEdit, setCanEdit] = useState(false);
  const [isEditing, setIsEditing] = useState(false);

  const fetchFile = useCallback(async () => {
    try {
      const data = await getJson<{ data: { file: any; canEdit?: boolean } }>(`/api/files/${fileId}`);
      if (!data) {
        // 401: helper mengembalikan null (dulu cabang else success=false).
        setError("Unauthorized");
        return;
      }
      {
        const fileInfo = data.data.file;
        setFile(fileInfo);
        setCanEdit(!!data.data.canEdit);

        // Fetch siblings — gagal di sini tidak menggagalkan preview
        // file (perilaku lama melempar ke catch luar).
        const folderParam = fileInfo.folderId || "root";
        try {
          const siblingsData = await getJson<{ data: { folders: { id: string; name: string }[]; files: FileListItem[] } }>(`/api/files?folderId=${folderParam}`);
          if (siblingsData) {
          const allFiles: FileListItem[] = [
            ...siblingsData.data.folders.map((f: { id: string; name: string }) => ({
              id: f.id,
              name: f.name,
              mimeType: "folder",
            })),
            ...siblingsData.data.files,
          ];
          setSiblings(allFiles);
          const idx = allFiles.findIndex((f) => f.id === fileId);
          setCurrentIndex(idx);
          }
        } catch {}
      }
    } catch (e: any) {
      setError(e instanceof ApiError ? e.message : "Failed to load file");
    } finally {
      setIsLoading(false);
    }
  }, [fileId]);

  useEffect(() => {
    fetchFile();
  }, [fetchFile]);

  const navigate = useCallback(
    (direction: "prev" | "next") => {
      if (siblings.length === 0) return;
      const newIndex = direction === "prev" ? currentIndex - 1 : currentIndex + 1;
      if (newIndex >= 0 && newIndex < siblings.length) {
        const target = siblings[newIndex];
        if (target.mimeType === "folder") {
          router(`/drive/folder/${target.id}`);
        } else {
          router(`/preview/${target.id}`);
        }
      }
    },
    [siblings, currentIndex, router]
  );

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      // Lightbox owns the keyboard while it's open.
      if (showLightbox) return;
      // While editing text, let the textarea handle all arrow keys
      // (cursor movement, word-jump with Ctrl, selection, etc.)
      if (isEditing) {
        if (e.key === "Escape") {
          setIsEditing(false);
        }
        return;
      }
      if (e.key === "ArrowLeft") navigate("prev");
      if (e.key === "ArrowRight") navigate("next");
      if (e.key === "Escape") {
        if (file?.folderId) {
          router(`/drive/folder/${file.folderId}`);
        } else {
          router("/drive");
        }
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [navigate, router, file, isEditing, showLightbox]);

  // Image-only siblings — the lightbox navigates between these.
  // NOTE: must stay above the early returns (isLoading/error) so the hook
  // order never changes between renders.
  const imageSiblings = useMemo(
    () =>
      siblings.filter(
        (s): s is FileListItem =>
          s.mimeType !== "folder" && s.mimeType.startsWith("image/")
      ),
    [siblings]
  );
  const lightboxStartIndex = Math.max(
    imageSiblings.findIndex((s) => s.id === fileId),
    0
  );

  const handleClose = () => {
    if (file?.folderId) {
      router(`/drive/folder/${file.folderId}`);
    } else {
      router("/drive");
    }
  };

  // Mobile: always navigate to the containing folder (or /drive).
  // Using router.back() breaks when user has navigated between images
  // because each navigation pushes a new history entry.
  const handleBack = () => {
    if (file?.folderId) {
      router(`/drive/folder/${file.folderId}`);
    } else {
      router("/drive");
    }
  };

  const handleDownload = () => {
    window.open(`/api/files/${fileId}/download`, "_blank");
  };

  const handleStar = async () => {
    if (!file) return;
    await patchJson(`/api/files/${fileId}`, { isStarred: !file.isStarred }).catch(() => undefined);
    setFile({ ...file, isStarred: !file.isStarred });
  };

  // Move to trash immediately — no confirmation (recoverable from trash).
  const handleDelete = async () => {
    if (!file) return;
    await patchJson(`/api/files/${fileId}`, { isTrashed: true }).catch(() => undefined);
    router("/drive");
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

  if (error || !file) {
    return (
      <div
        className={cn(
          "min-h-screen flex flex-col items-center justify-center",
          isDark ? "bg-[#0A0A0A]" : "bg-slate-100"
        )}
      >
        <p className={cn("mb-4", isDark ? "text-zinc-400" : "text-zinc-400")}>
          {error || "File not found"}
        </p>
        <button
          onClick={() => router(-1)}
          className={cn(
            "px-4 py-2 rounded-lg transition-colors",
            isDark
              ? "bg-[#1A1A1A] hover:bg-[#232323] text-white"
              : "bg-white hover:bg-slate-200 text-slate-900 border border-slate-200"
          )}
        >
          Go Back
        </button>
      </div>
    );
  }

  const canPrev = currentIndex > 0;
  const canNext = currentIndex < siblings.length - 1;
  const isPdf = isPdfFile(file.name) || file.mimeType === "application/pdf";

  const renderPreview = () => {
    if (isImageFile(file.name)) {
      return (
        <img
          src={`/api/files/${fileId}/raw`}
          alt={file.name}
          className="max-w-full max-h-[calc(100vh-140px)] object-contain select-none"
          draggable={false}
        />
      );
    }

    if (isVideoFile(file.name)) {
      return (
        <video
          src={`/api/files/${fileId}/raw`}
          controls
          autoPlay={autoPlay}
          className="max-w-full max-h-[calc(100vh-140px)]"
        >
          Your browser does not support the video tag.
        </video>
      );
    }

    if (isAudioFile(file.name)) {
      return (
        <div className="flex flex-col items-center justify-center p-12">
          <div className="w-24 h-24 bg-gradient-to-br from-green-500 to-teal-600 rounded-full flex items-center justify-center mb-4">
            <Music className="w-12 h-12 text-white" />
          </div>
          <audio src={`/api/files/${fileId}/raw`} controls className="w-full max-w-md" />
        </div>
      );
    }

    if (isPdf) {
      return (
        <iframe
          src={`/api/files/${fileId}/raw`}
          className="w-full h-full absolute inset-0 border-0"
          title={file.name}
        />
      );
    }

    if (isTextFile(file.name)) {
      return (
        <TextPreview
          fileId={fileId!}
          fileName={file.name}
          canEdit={canEdit}
          isDark={isDark}
          mode={isEditing ? "edit" : "view"}
          onModeChange={(m) => setIsEditing(m === "edit")}
          updatedAt={file.updatedAt}
          onSaved={fetchFile}
        />
      );
    }

    if (isOfficeFile(file.name) && !isTextFile(file.name)) {
      // Office files: no inline preview — open directly in Collabora (new tab)
      return (
        <div className="flex flex-col items-center justify-center p-12">
          <KoraFileIcon name={file.name} mimeType={file.mimeType} className="w-24 h-24 mb-4" />
          <p className={cn("mb-4 text-sm", isDark ? "text-zinc-400" : "text-zinc-500")}>
            Preview not available — open with Collabora to view or edit
          </p>
          <div className="flex flex-wrap items-center justify-center gap-2">
            <button
              onClick={() => window.open(`/office/${file.id}`, "_blank", "noopener")}
              className="flex items-center gap-2 px-4 py-2 bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors text-sm"
            >
              <ExternalLink className="w-4 h-4" />
              Open with Collabora
            </button>
            <button
              onClick={handleDownload}
              className={cn(
                "flex items-center gap-2 px-4 py-2 rounded-lg transition-colors text-sm border",
                isDark
                  ? "bg-[#1A1A1A]/80 hover:bg-[#232323] text-white border-white/[0.04]/50"
                  : "bg-slate-100 hover:bg-slate-200 text-white border-slate-200"
              )}
            >
              <Download className="w-4 h-4" />
              Download
            </button>
          </div>
        </div>
      );
    }

    return (
      <div className="flex flex-col items-center justify-center p-12">
        <KoraFileIcon name={file.name} mimeType={file.mimeType} className="w-24 h-24 mb-4" />
        <p className={cn("mb-4 text-sm", isDark ? "text-zinc-400" : "text-zinc-500")}>
          Preview not available
        </p>
        <button
          onClick={handleDownload}
          className="px-4 py-2 bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors text-sm"
        >
          Download to view
        </button>
      </div>
    );
  };

  return (
    <div
      className={cn(
        "min-h-screen flex flex-col",
        isDark ? "bg-[#0A0A0A]" : "bg-slate-100"
      )}
    >
      {/* Header */}
      <div
        className={cn(
          "h-12 backdrop-blur-sm flex items-center justify-between px-4 shrink-0 border-b",
          isDark ? "border-white/[0.04]/50 bg-[#141414]/50" : "border-slate-200 bg-white/70"
        )}
      >
        <div className="flex items-center gap-3 min-w-0">
          {/* Mobile: native back button — desktop keeps the X close button */}
          <button
            onClick={handleBack}
            className={cn(
              "md:hidden p-1.5 rounded-lg transition-colors shrink-0",
              isDark
                ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
            )}
            title="Back"
          >
            <ChevronLeft className="w-5 h-5" />
          </button>
          <button
            onClick={handleClose}
            className={cn(
              "hidden md:flex p-1.5 rounded-lg transition-colors shrink-0",
              isDark
                ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
            )}
            title="Close (Esc)"
          >
            <X className="w-4 h-4" />
          </button>
          <div className="min-w-0">
            <h1
              className={cn(
                "text-sm font-medium truncate max-w-md",
                isDark ? "text-white" : "text-slate-900"
              )}
            >
              {file.name}
            </h1>
            <p className={cn("text-xs", isDark ? "text-zinc-500" : "text-zinc-500")}>
              {formatFileSize(Number(file.fileSize))} · {formatDate(file.createdAt)}
              {siblings.length > 1 && ` · ${currentIndex + 1}/${siblings.length}`}
            </p>
          </div>
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {/* Theme / star / history stay desktop-only — mobile header
              needs the space for the file title (they'd push it off-line). */}
          <button
            onClick={toggleTheme}
            title={isDark ? "Switch to light mode" : "Switch to dark mode"}
            className={cn(
              "hidden md:flex p-1.5 rounded-lg transition-colors",
              isDark
                ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
            )}
          >
            {isDark ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
          </button>
          {canEdit && isTextFile(file.name) && !isEditing && (
            <button
              onClick={() => setIsEditing(true)}
              title="Edit"
              className={cn(
                "p-1.5 rounded-lg transition-colors",
                isDark
                  ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                  : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
              )}
            >
              <Pencil className="w-4 h-4" />
            </button>
          )}
          {canEdit && isOfficeFile(file.name) && !isTextFile(file.name) && (
            <button
              onClick={() => window.open(`/office/${file.id}`, "_blank", "noopener")}
              title="Edit in office"
              className={cn(
                "p-1.5 rounded-lg transition-colors",
                isDark
                  ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                  : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
              )}
            >
              <Pencil className="w-4 h-4" />
            </button>
          )}
          <button
            onClick={handleStar}
            className={cn(
              "hidden md:flex p-1.5 rounded-lg transition-colors",
              file.isStarred
                ? "text-yellow-400 bg-yellow-500/20"
                : isDark
                  ? "text-zinc-400 hover:text-yellow-400 hover:bg-[#1A1A1A]"
                  : "text-zinc-500 hover:text-yellow-400 hover:bg-slate-100"
            )}
          >
            <Star className={cn("w-4 h-4", file.isStarred && "fill-current")} />
          </button>
          <button
            onClick={() => setShowShare(true)}
            className={cn(
              "p-1.5 rounded-lg transition-colors",
              isDark
                ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
            )}
          >
            <Share2 className="w-4 h-4" />
          </button>
          <button
            onClick={() => setShowVersions(true)}
            title="Version history"
            className={cn(
              "hidden md:flex p-1.5 rounded-lg transition-colors",
              isDark
                ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
            )}
          >
            <History className="w-4 h-4" />
          </button>
          {isImageFile(file.name) && imageSiblings.length > 0 && (
            <button
              onClick={() => setShowLightbox(true)}
              title="Fullscreen gallery"
              className={cn(
                "hidden md:flex p-1.5 rounded-lg transition-colors",
                isDark
                  ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                  : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
              )}
            >
              <Maximize className="w-4 h-4" />
            </button>
          )}
          <button
            onClick={handleDownload}
            className={cn(
              "p-1.5 rounded-lg transition-colors",
              isDark
                ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
            )}
          >
            <Download className="w-4 h-4" />
          </button>
          <button
            onClick={handleDelete}
            className={cn(
              "p-1.5 rounded-lg transition-colors",
              isDark
                ? "text-zinc-400 hover:text-red-400 hover:bg-[#1A1A1A]"
                : "text-zinc-500 hover:text-red-500 hover:bg-slate-100"
            )}
          >
            <Trash2 className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Preview Content */}
      <div className="flex-1 flex items-center justify-center relative min-h-0">
        {/* Prev Button */}
        {canPrev && (
          <button
            onClick={() => navigate("prev")}
            className={cn(
              "absolute left-3 top-1/2 -translate-y-1/2 z-20 p-2 rounded-full transition-all backdrop-blur-sm border",
              isDark
                ? "bg-[#1A1A1A]/80 hover:bg-[#232323] text-white border-white/[0.04]/50"
                : "bg-white/80 hover:bg-white text-zinc-300 border-slate-200 shadow-sm"
            )}
            title="Previous (←)"
          >
            <ChevronLeft className="w-5 h-5" />
          </button>
        )}

        {/* Preview */}
        <div
          className={cn(
            "flex items-center justify-center w-full h-full",
            isPdf ? "p-0" : "p-4"
          )}
        >
          {renderPreview()}
        </div>

        {/* Next Button */}
        {canNext && (
          <button
            onClick={() => navigate("next")}
            className={cn(
              "absolute right-3 top-1/2 -translate-y-1/2 z-20 p-2 rounded-full transition-all backdrop-blur-sm border",
              isDark
                ? "bg-[#1A1A1A]/80 hover:bg-[#232323] text-white border-white/[0.04]/50"
                : "bg-white/80 hover:bg-white text-zinc-300 border-slate-200 shadow-sm"
            )}
            title="Next (→)"
          >
            <ChevronRight className="w-5 h-5" />
          </button>
        )}
      </div>

      {showShare && (
        <ShareDialog
          items={[{ id: file.id, type: "file" }]}
          fileName={file.name}
          onClose={() => setShowShare(false)}
        />
      )}
      {showVersions && (
        <VersionsDialog
          fileId={file.id}
          fileName={file.name}
          onClose={() => setShowVersions(false)}
          onChanged={fetchFile}
        />
      )}
      {showLightbox && imageSiblings.length > 0 && (
        <PhotoLightbox
          images={imageSiblings}
          initialIndex={lightboxStartIndex}
          onClose={() => setShowLightbox(false)}
        />
      )}
      <IdleLogout />
    </div>
  );
}
