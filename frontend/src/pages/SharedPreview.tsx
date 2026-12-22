//! Mirror `app/shared/preview/[token]/[fileId]/page.tsx` — preview file
//! lewat share-link publik (navigasi prev/next antar saudara, edit teks).
//!
//! Adaptasi: `use(params)` → `useParams()`, `useRouter().push` →
//! `useNavigate()`, redirect `/maintenance` saat 503 (dari
//! `app/shared/layout.tsx`).

import { useState, useEffect, useCallback } from "react";
import { ApiError, getJsonStrict } from "@/lib/api";
import { useParams, useNavigate } from "react-router-dom";
import {
  Download,
  ChevronLeft,
  ChevronRight,
  Music,
  X,
  ExternalLink,
  Sun,
  Moon,
  Pencil,
} from "lucide-react";
import {
  cn,
  formatFileSize,
  isImageFile,
  isVideoFile,
  isAudioFile,
  isTextFile,
  isOfficeFile,
} from "@/lib/utils";
import { KoraFileIcon } from "@/components/drive/kora-icon";
import { TextPreview } from "@/components/drive/text-preview";
import { useTheme } from "@/components/providers/theme-provider";

interface SharedFile {
  id: string;
  name: string;
  mimeType: string;
  fileSize: string;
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
  folder: {
    id: string;
    name: string;
    files: SharedFile[];
  } | null;
}

export default function SharedPreviewPage() {
  const { token = "", fileId = "" } = useParams<{ token: string; fileId: string }>();
  const navigate = useNavigate();
  const { theme, toggleTheme } = useTheme();
  const isDark = theme === "dark";
  const [share, setShare] = useState<ShareInfo | null>(null);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [isEditing, setIsEditing] = useState(false);

  useEffect(() => {
    const fetchShare = async () => {
      try {
        // ?file= lets the API return the file wherever it lives in the
        // shared tree (root or any subfolder) plus its containing folder
        // for sibling navigation.
        const data = await getJsonStrict<{ data: { share: any } }>(`/api/shared/${token}?file=${encodeURIComponent(fileId)}`);
        setShare(data.data.share);
      } catch (e: any) {
        // 503 = mode maintenance (pengganti redirect server lama).
        if (e instanceof ApiError && e.status === 503) {
          navigate("/maintenance", { replace: true });
          return;
        }
        setError(e instanceof ApiError ? e.message : "Failed to load shared content");
      } finally {
        setIsLoading(false);
      }
    };
    fetchShare();
  }, [token, fileId, navigate]);

  // Get current file and siblings
  const files: SharedFile[] = share?.folder?.files || (share?.file ? [share.file] : []);
  const currentIndex = files.findIndex((f) => f.id === fileId);
  const currentFile = files[currentIndex] || share?.file;
  const canPrev = currentIndex > 0;
  const canNext = currentIndex < files.length - 1;

  const go = useCallback(
    (direction: "prev" | "next") => {
      if (files.length === 0) return;
      const newIndex = direction === "prev" ? currentIndex - 1 : currentIndex + 1;
      if (newIndex >= 0 && newIndex < files.length) {
        navigate(`/shared/preview/${token}/${files[newIndex].id}`);
      }
    },
    [files, currentIndex, token, navigate]
  );

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "ArrowLeft") go("prev");
      if (e.key === "ArrowRight") go("next");
      if (e.key === "Escape") {
        // While editing, Escape cancels the edit instead of closing.
        if (isEditing) {
          setIsEditing(false);
          return;
        }
        if (share?.folder) {
          navigate(`/shared/${token}`);
        } else {
          navigate("/login");
        }
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [go, navigate, share, token, isEditing]);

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

  if (error || !share || !currentFile) {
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
          onClick={() => navigate("/login")}
          className="px-4 py-2 bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors text-sm"
        >
          Go to Login
        </button>
      </div>
    );
  }

  const handleClose = () => {
    if (share.folder) {
      navigate(`/shared/${token}`);
    } else {
      navigate("/login");
    }
  };

  const renderPreview = () => {
    if (isImageFile(currentFile.name)) {
      return (
        <a
          href={`/api/files/${currentFile.id}/raw?token=${token}`}
          target="_blank"
          rel="noopener noreferrer"
        >
          <img
            src={`/api/files/${currentFile.id}/raw?token=${token}`}
            alt={currentFile.name}
            className="max-w-full max-h-[calc(100vh-140px)] object-contain select-none rounded-lg hover:opacity-90 transition-opacity"
            draggable={false}
          />
        </a>
      );
    }

    if (isVideoFile(currentFile.name)) {
      return (
        <video
          src={`/api/files/${currentFile.id}/raw?token=${token}`}
          controls
          className="max-w-full max-h-[calc(100vh-140px)] rounded-lg"
        >
          Your browser does not support the video tag.
        </video>
      );
    }

    if (isAudioFile(currentFile.name)) {
      return (
        <div className="flex flex-col items-center p-12">
          <div className="w-24 h-24 bg-gradient-to-br from-green-500 to-teal-600 rounded-full flex items-center justify-center mb-4">
            <Music className="w-12 h-12 text-white" />
          </div>
          <audio
            src={`/api/files/${currentFile.id}/raw?token=${token}`}
            controls
            className="w-full max-w-md"
          />
        </div>
      );
    }

    if (isTextFile(currentFile.name)) {
      return (
        <TextPreview
          fileId={currentFile.id}
          fileName={currentFile.name}
          token={token}
          canEdit={share.permission === "edit"}
          isDark={isDark}
          mode={isEditing ? "edit" : "view"}
          onModeChange={(m) => setIsEditing(m === "edit")}
          updatedAt={currentFile.updatedAt}
          onSaved={() => window.location.reload()}
        />
      );
    }

    if (isOfficeFile(currentFile.name) && !isTextFile(currentFile.name)) {
      // Office files: no inline preview — open directly in Collabora (new tab)
      return (
        <div className="flex flex-col items-center p-12">
          <KoraFileIcon
            name={currentFile.name}
            mimeType={currentFile.mimeType}
            className="w-24 h-24 mb-4"
          />
          <p className={cn("mb-4 text-sm", isDark ? "text-zinc-400" : "text-zinc-500")}>
            Preview not available — open with Collabora to view or edit
          </p>
          <div className="flex flex-wrap items-center justify-center gap-2">
            <a
              href={`/office/${currentFile.id}?token=${token}`}
              target="_blank"
              rel="noopener noreferrer"
              className="flex items-center gap-2 px-4 py-2 bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors text-sm"
            >
              <ExternalLink className="w-4 h-4" />
              Open with Collabora
            </a>
            <a
              href={`/api/files/${currentFile.id}/download?token=${token}`}
              className={cn(
                "flex items-center gap-2 px-4 py-2 rounded-lg transition-colors text-sm border",
                isDark
                  ? "bg-[#1A1A1A]/80 hover:bg-[#232323] text-white border-white/[0.04]/50"
                  : "bg-slate-100 hover:bg-slate-200 text-white border-slate-200"
              )}
            >
              <Download className="w-4 h-4" />
              Download ({formatFileSize(Number(currentFile.fileSize))})
            </a>
          </div>
        </div>
      );
    }

    return (
      <div className="flex flex-col items-center p-12">
        <KoraFileIcon
          name={currentFile.name}
          mimeType={currentFile.mimeType}
          className="w-24 h-24 mb-4"
        />
        <p className={cn("mb-4 text-sm", isDark ? "text-zinc-400" : "text-zinc-500")}>
          Preview not available
        </p>
        <a
          href={`/api/files/${currentFile.id}/download?token=${token}`}
          className="flex items-center gap-2 px-4 py-2 bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors text-sm"
        >
          <Download className="w-4 h-4" />
          Download ({formatFileSize(Number(currentFile.fileSize))})
        </a>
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
          <button
            onClick={handleClose}
            className={cn(
              "p-1.5 rounded-lg transition-colors shrink-0",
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
              {currentFile.name}
            </h1>
            <p className={cn("text-xs", isDark ? "text-zinc-500" : "text-zinc-500")}>
              {formatFileSize(Number(currentFile.fileSize))}
              {files.length > 1 && ` · ${currentIndex + 1}/${files.length}`}
            </p>
          </div>
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {/* Desktop-only: keeps the mobile header from pushing the title off-line */}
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
          {share.permission === "edit" && isTextFile(currentFile.name) && !isEditing && (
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
          {share.permission === "edit" &&
            isOfficeFile(currentFile.name) &&
            !isTextFile(currentFile.name) && (
              <button
                onClick={() =>
                  window.open(`/office/${currentFile.id}?token=${token}`, "_blank", "noopener")
                }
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
          <a
            href={`/api/files/${currentFile.id}/download?token=${token}`}
            className={cn(
              "p-1.5 rounded-lg transition-colors",
              isDark
                ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
            )}
            title="Download"
          >
            <Download className="w-4 h-4" />
          </a>
          <button
            onClick={() => navigate("/login")}
            className={cn(
              "p-1.5 rounded-lg transition-colors",
              isDark
                ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]"
                : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
            )}
            title="Open in Drive"
          >
            <ExternalLink className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Preview Content */}
      <div className="flex-1 flex items-center justify-center relative min-h-0">
        {/* Prev Button */}
        {canPrev && (
          <button
            onClick={() => go("prev")}
            className={cn(
              "absolute left-3 top-1/2 -translate-y-1/2 z-10 p-2 rounded-full transition-all backdrop-blur-sm border",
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
        <div className="flex items-center justify-center p-4 w-full h-full">
          {renderPreview()}
        </div>

        {/* Next Button */}
        {canNext && (
          <button
            onClick={() => go("next")}
            className={cn(
              "absolute right-3 top-1/2 -translate-y-1/2 z-10 p-2 rounded-full transition-all backdrop-blur-sm border",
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
    </div>
  );
}
