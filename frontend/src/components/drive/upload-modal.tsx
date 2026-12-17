import { useState, useCallback, useEffect } from "react";
import { Upload, File, CheckCircle } from "lucide-react";
import { cn, formatFileSize } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { Modal, ModalHeader, ModalBody, ModalFooter } from "@/components/ui/modal";

interface UploadModalProps {
  folderId: string | null;
  onClose: () => void;
  onComplete: () => void;
}

interface UploadFile {
  file: File;
  progress: number;
  status: "pending" | "uploading" | "success" | "error" | "paused";
  error?: string;
}

export function UploadModal({ folderId, onClose, onComplete }: UploadModalProps) {
  const [uploads, setUploads] = useState<UploadFile[]>([]);
  const [isDragging, setIsDragging] = useState(false);
  const [autoCloseTimer, setAutoCloseTimer] = useState<ReturnType<typeof setTimeout> | null>(null);
  const xhrRef = useState(() => ({ current: null as XMLHttpRequest | null }))[0];
  const { theme } = useTheme();
  const isDark = theme === "dark";

  const addFiles = (files: FileList | File[]) => {
    const newUploads = Array.from(files).map((file) => ({
      file,
      progress: 0,
      status: "pending" as const,
    }));
    setUploads((prev) => [...prev, ...newUploads]);
  };

  const handleDrop = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    setIsDragging(false);
    addFiles(e.dataTransfer.files);
  }, []);

  const handleFileInput = (e: React.ChangeEvent<HTMLInputElement>) => {
    if (e.target.files) {
      addFiles(e.target.files);
    }
  };

  const uploadFile = async (upload: UploadFile, index: number) => {
    const formData = new FormData();
    formData.append("file", upload.file);
    if (folderId) {
      formData.append("folderId", folderId);
    }

    try {
      setUploads((prev) =>
        prev.map((u, i) => (i === index ? { ...u, status: "uploading" } : u))
      );

      await new Promise<void>((resolve, reject) => {
        const xhr = new XMLHttpRequest();
        xhrRef.current = xhr;
        xhr.open("POST", "/api/files/upload");
        xhr.upload.onprogress = (e) => {
          if (e.lengthComputable) {
            const pct = Math.round((e.loaded / e.total) * 100);
            setUploads((prev) => prev.map((u, i) => (i === index ? { ...u, progress: pct } : u)));
          }
        };
        xhr.onload = () => {
          xhrRef.current = null;
          try {
            const data = JSON.parse(xhr.responseText);
            if (xhr.status >= 200 && xhr.status < 300 && data.success) resolve();
            else reject(new Error(data.error || `Upload failed (${xhr.status})`));
          } catch { reject(new Error(`Upload failed (${xhr.status})`)); }
        };
        xhr.onerror = () => { xhrRef.current = null; reject(new Error("Network error")); };
        xhr.onabort = () => { xhrRef.current = null; reject(new Error("Paused")); };
        xhr.send(formData);
      });

      setUploads((prev) =>
        prev.map((u, i) =>
          i === index ? { ...u, status: "success", progress: 100 } : u
        )
      );
    } catch (error) {
      const msg = error instanceof Error ? error.message : "Upload failed";
      if (msg === "Paused") {
        setUploads((prev) => prev.map((u, i) => (i === index ? { ...u, status: "paused" } : u)));
        return;
      }
      setUploads((prev) =>
        prev.map((u, i) =>
          i === index
            ? { ...u, status: "error", error: msg }
            : u
        )
      );
    }
  };

  const handlePause = (index: number) => {
    if (uploads[index]?.status === "uploading") {
      xhrRef.current?.abort();
    } else {
      setUploads((prev) => prev.map((u, i) => (i === index ? { ...u, status: "paused" as const } : u)));
    }
  };
  const handleResume = (index: number) => {
    setUploads((prev) => prev.map((u, i) => (i === index ? { ...u, status: "pending" as const, progress: 0 } : u)));
  };

  const startUpload = async () => {
    const pendingIndices = uploads
      .map((upload, index) => ({ upload, index }))
      .filter(({ upload }) => upload.status === "pending");

    for (const { upload, index } of pendingIndices) {
      await uploadFile(upload, index);
    }
  };

  const removeUpload = (index: number) => {
    setUploads((prev) => prev.filter((_, i) => i !== index));
  };

  const hasPendingUploads = uploads.some((u) => u.status === "pending");
  const isUploading = uploads.some((u) => u.status === "uploading");
  const allDone = uploads.length > 0 && uploads.every((u) => u.status === "success" || u.status === "error");
  const successCount = uploads.filter((u) => u.status === "success").length;
  const errorCount = uploads.filter((u) => u.status === "error").length;

  useEffect(() => {
    if (allDone && !autoCloseTimer) {
      const timer = setTimeout(() => {
        onComplete();
      }, 1500);
      setAutoCloseTimer(timer);
    }
    return () => {
      if (autoCloseTimer) clearTimeout(autoCloseTimer);
    };
  }, [allDone, onComplete, autoCloseTimer]);

  return (
    <Modal onClose={onClose} size="lg">
      <ModalHeader title="Upload Files" onClose={onClose} />

      {/* Drop Zone */}
      <ModalBody className="px-4 py-3">
        <div
          onDragOver={(e) => {
            e.preventDefault();
            setIsDragging(true);
          }}
          onDragLeave={() => setIsDragging(false)}
          onDrop={handleDrop}
          className={cn(
            "border-2 border-dashed rounded-lg p-6 text-center transition-colors",
            isDragging
              ? "border-blue-500 bg-blue-500/10"
              : isDark
                ? "border-white/[0.04] hover:border-slate-500"
                : "border-slate-300 hover:border-slate-400"
          )}
        >
          <Upload className="w-8 h-8 text-zinc-400 mx-auto mb-2" />
          <p className={cn("text-xs mb-1", isDark ? "text-zinc-300" : "text-zinc-700")}>
            Drag & drop or{" "}
            <label
              className={cn(
                "cursor-pointer",
                isDark ? "text-blue-400 hover:text-blue-300" : "text-blue-600 hover:text-blue-700"
              )}
            >
              browse
              <input
                type="file"
                multiple
                onChange={handleFileInput}
                className="hidden"
              />
            </label>
          </p>
          <p className="text-[10px] text-zinc-500">All file types supported</p>
        </div>

        {/* Upload List */}
        {uploads.length > 0 && (
          <div className="mt-3 max-h-48 overflow-y-auto space-y-1">
            {uploads.map((upload, index) => (
              <div
                key={index}
                className={cn(
                  "flex items-center gap-2 px-2.5 py-1.5 rounded-lg",
                  isDark ? "bg-[#141414]" : "bg-slate-100"
                )}
              >
                <File className="w-3.5 h-3.5 text-zinc-400 shrink-0" />
                <div className="flex-1 min-w-0">
                  <p className={cn("text-xs truncate", isDark ? "text-white" : "text-slate-900")}>
                    {upload.file.name}
                  </p>
                  <div className="flex items-center gap-1.5 mt-0.5">
                    <p className="text-[10px] text-zinc-400">
                      {formatFileSize(upload.file.size)}
                    </p>
                    {upload.status === "uploading" && (
                      <p className="text-[10px] text-blue-400">{upload.progress}%</p>
                    )}
                    {upload.status === "paused" && (
                      <p className="text-[10px] text-amber-400">Paused {upload.progress}%</p>
                    )}
                    {upload.status === "error" && (
                      <p className="text-[10px] text-red-400">{upload.error}</p>
                    )}
                  </div>
                  {(upload.status === "uploading" || upload.status === "paused") && (
                    <div
                      className={cn(
                        "h-0.5 rounded-full mt-1",
                        isDark ? "bg-[#232323]" : "bg-slate-200"
                      )}
                    >
                      <div
                        className={`h-full rounded-full transition-all duration-300 ${upload.status === "paused" ? "bg-amber-500" : "bg-blue-500"}`}
                        style={{ width: `${upload.progress}%` }}
                      />
                    </div>
                  )}
                </div>
                {upload.status === "success" && (
                  <CheckCircle className="w-3.5 h-3.5 text-green-400 shrink-0" />
                )}
                {upload.status === "paused" && (
                  <button
                    onClick={() => handleResume(index)}
                    title="Resume"
                    className="p-1 text-amber-400 hover:text-blue-400 shrink-0"
                  >
                    <span className="w-0 h-0 border-l-[6px] border-l-current border-y-[4px] border-y-transparent ml-0.5 block" />
                  </button>
                )}
                {upload.status === "error" && (
                  <button
                    onClick={() => removeUpload(index)}
                    className="text-[10px] text-red-400 hover:text-red-300 shrink-0"
                  >
                    Remove
                  </button>
                )}
                {upload.status === "uploading" && (
                  <button
                    onClick={() => handlePause(index)}
                    title="Pause"
                    className="p-1 text-zinc-400 hover:text-amber-400 shrink-0"
                  >
                    <span className="w-3 h-3 flex gap-0.5 items-center justify-center"><span className="w-0.5 h-3 bg-current rounded" /><span className="w-0.5 h-3 bg-current rounded" /></span>
                  </button>
                )}
                {upload.status === "pending" && (
                  <button
                    onClick={() => handlePause(index)}
                    title="Pause (pending)"
                    className="p-1 text-zinc-500 hover:text-amber-400 shrink-0"
                  >
                    <span className="w-3 h-3 flex gap-0.5 items-center justify-center"><span className="w-0.5 h-3 bg-current rounded" /><span className="w-0.5 h-3 bg-current rounded" /></span>
                  </button>
                )}
              </div>
            ))}
          </div>
        )}

        {/* Success Summary */}
        {allDone && (
          <div className="mt-2">
            <div className={cn(
              "p-2 rounded-lg text-xs",
              errorCount > 0
                ? isDark
                  ? "bg-yellow-500/10 text-yellow-300"
                  : "bg-yellow-50 text-yellow-700"
                : isDark
                  ? "bg-green-500/10 text-green-300"
                  : "bg-green-50 text-green-700"
            )}>
              {errorCount > 0
                ? `${successCount} uploaded, ${errorCount} failed`
                : `${successCount} uploaded successfully`}
            </div>
          </div>
        )}
      </ModalBody>

      <ModalFooter>
        <button
          onClick={onClose}
          className={cn(
            "px-3 py-1.5 text-xs rounded-lg transition-colors",
            isDark
              ? "text-zinc-300 hover:text-white hover:bg-[#232323]"
              : "text-zinc-600 hover:text-slate-900 hover:bg-slate-100"
          )}
        >
          {allDone ? "Close" : "Cancel"}
        </button>
        {!allDone && (
          <button
            onClick={startUpload}
            disabled={!hasPendingUploads || isUploading}
            className={cn(
              "px-3 py-1.5 text-xs bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors flex items-center gap-1.5",
              (!hasPendingUploads || isUploading) && "opacity-50 cursor-not-allowed"
            )}
          >
            {isUploading ? (
              <>
                <div className="w-3 h-3 border-2 border-white border-t-transparent rounded-full animate-spin" />
                Uploading...
              </>
            ) : (
              <>
                <Upload className="w-3 h-3" />
                Upload {uploads.filter((u) => u.status === "pending").length} files
              </>
            )}
          </button>
        )}
      </ModalFooter>
    </Modal>
  );
}
