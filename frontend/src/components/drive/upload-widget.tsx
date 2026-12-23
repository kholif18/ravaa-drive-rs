import { useState, useRef, useCallback, useEffect, useImperativeHandle } from "react";
import { X, ChevronUp, ChevronDown, CheckCircle, AlertCircle, Copy, RefreshCw, XCircle, SkipForward } from "lucide-react";
import { formatFileSize } from "@/lib/utils";
import { cn } from "@/lib/utils";
import { deleteJson, getJson, postJson } from "@/lib/api";
import { useTheme } from "@/components/providers/theme-provider";
import { KoraFolderIcon, KoraFileIcon } from "./kora-icon";
import { Modal, ModalHeader, ModalBody, ModalFooter } from "@/components/ui/modal";

type ConflictMode =
  | "overwrite"
  | "keep-both"
  | "skip"
  | "overwrite-all"
  | "keep-both-all"
  | "skip-all"
  | "cancel";

interface UploadItem {
  id: string;
  file: File;
  relativePath?: string;
  progress: number;
  status: "pending" | "uploading" | "success" | "error" | "paused";
  error?: string;
  isFolderUpload?: boolean;
}

export interface UploadWidgetHandle {
  addFiles: (files: FileList | File[], folderMode?: boolean, dirs?: string[]) => void;
  openFilePicker: () => void;
  openFolderPicker: () => void;
}

interface UploadWidgetProps {
  folderId: string | null;
  /**
   * Public share token for anonymous uploads (edit-shared link). When set,
   * every upload request is signed with `?token=`. Null for authenticated
   * dashboard uploads.
   */
  token?: string | null;
  onUploadComplete?: () => void;
  /** Called with true while any upload is pending/in-flight (idle logout). */
  onActiveChange?: (active: boolean) => void;
  ref?: React.Ref<UploadWidgetHandle>;
}

export function UploadWidget({ folderId, token, onUploadComplete, onActiveChange, ref }: UploadWidgetProps) {
  const [uploads, setUploads] = useState<UploadItem[]>([]);
  const [isExpanded, setIsExpanded] = useState(true);
  const [isVisible, setIsVisible] = useState(false);
  const [, setIsFolderMode] = useState(false);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const folderInputRef = useRef<HTMLInputElement>(null);
  const uploadingRef = useRef(false);
  // Cancel-all: the in-flight XHR (aborted on cancel) + a flag the
  // sequential loop checks between files so nothing new starts.
  const activeXhrRef = useRef<XMLHttpRequest | null>(null);
  const cancelRequestedRef = useRef(false);
  const pauseRequestedRef = useRef<string | null>(null);
  // Direktori (termasuk yang kosong) dari drop folder — dibuat server
  // lewat field `dirs`; chunk yang sudah ter-ack per item upload
  // (resume sesi ini tidak menebak dari ukuran .part yang bisa berlubang).
  const pendingDirsRef = useRef<string[]>([]);
  const ackedChunksRef = useRef<Map<string, Set<number>>>(new Map());
  // Conflict dialog: the upload is paused until the user picks an action.
  const [conflictName, setConflictName] = useState<string | null>(null);
  const conflictResolveRef = useRef<((mode: ConflictMode) => void) | null>(null);
  // "Apply to all" choice for this upload run — later conflicts resolve
  // silently with this mode instead of asking again. Reset per run.
  const bulkConflictRef = useRef<"overwrite" | "keep-both" | "skip" | null>(null);
  const { theme } = useTheme();
  const isDark = theme === "dark";

  const pendingCount = uploads.filter((u) => u.status === "pending").length;
  const uploadingCount = uploads.filter((u) => u.status === "uploading").length;
  const pausedCount = uploads.filter((u) => u.status === "paused").length;
  const activeCount = pendingCount + uploadingCount + pausedCount;
  const overallProgress =
    uploads.length > 0
      ? Math.round(uploads.reduce((sum, u) => sum + u.progress, 0) / uploads.length)
      : 0;

  // Tell the provider whether an upload is active (used by IdleLogout so a
  // long upload keeps the session alive even without user interaction).
  useEffect(() => {
    onActiveChange?.(activeCount > 0);
  }, [activeCount, onActiveChange]);

  const addFiles = useCallback(
    (files: FileList | File[], folderMode = false, dirs?: string[]) => {
      if (dirs && dirs.length > 0) pendingDirsRef.current.push(...dirs);
      const newUploads = Array.from(files).map((file) => ({
        id: `${Date.now()}-${Math.random().toString(36).slice(2, 9)}`,
        file,
        relativePath: (file as any).webkitRelativePath || undefined,
        progress: 0,
        status: "pending" as const,
        isFolderUpload: folderMode,
      }));
      setUploads((prev) => [...prev, ...newUploads]);
      setIsVisible(true);
      if (folderMode) setIsFolderMode(true);
    },
    []
  );

  const openFilePicker = useCallback(() => {
    cancelRequestedRef.current = false;
    fileInputRef.current?.click();
  }, []);

  const openFolderPicker = useCallback(() => {
    cancelRequestedRef.current = false;
    folderInputRef.current?.click();
  }, []);

  useImperativeHandle(
    ref,
    () => ({ addFiles, openFilePicker, openFolderPicker }),
    [addFiles, openFilePicker, openFolderPicker]
  );

  // XHR-based upload with real progress events — fetch() has no upload progress.
  const uploadWithProgress = (
    url: string,
    formData: FormData,
    onProgress: (percent: number) => void
  ) =>
    new Promise<void>((resolve, reject) => {
      const xhr = new XMLHttpRequest();
      xhr.open("POST", url);
      activeXhrRef.current = xhr;

      xhr.upload.onprogress = (e) => {
        if (e.lengthComputable) {
          onProgress(Math.round((e.loaded / e.total) * 100));
        }
      };

      xhr.onload = () => {
        if (activeXhrRef.current === xhr) activeXhrRef.current = null;
        try {
          const data = JSON.parse(xhr.responseText);
          if (xhr.status >= 200 && xhr.status < 300 && data.success) {
            resolve();
          } else {
            // Attach status + body so callers can react to 409 conflicts.
            const error = new Error(data.error || `Upload failed (${xhr.status})`) as Error & {
              status?: number;
              data?: unknown;
            };
            error.status = xhr.status;
            error.data = data;
            reject(error);
          }
        } catch {
          const error = new Error(`Upload failed (${xhr.status})`) as Error & {
            status?: number;
            data?: unknown;
          };
          error.status = xhr.status;
          reject(error);
        }
      };

      xhr.onerror = () => {
        if (activeXhrRef.current === xhr) activeXhrRef.current = null;
        reject(new Error("Network error"));
      };

      xhr.onabort = () => {
        if (activeXhrRef.current === xhr) activeXhrRef.current = null;
        if (pauseRequestedRef.current) {
          const pausedId = pauseRequestedRef.current;
          pauseRequestedRef.current = null;
          const err = new Error("Upload paused") as Error & { paused?: boolean; pausedId?: string };
          err.paused = true;
          err.pausedId = pausedId;
          reject(err);
        } else {
          reject(new Error("Upload aborted"));
        }
      };

      xhr.send(formData);
    });

  // Pauses the current upload and asks the user how to handle a name conflict.
  const waitForConflictResolution = useCallback(
    (name: string) =>
      new Promise<ConflictMode>((resolve) => {
        conflictResolveRef.current = resolve;
        setConflictName(name);
      }),
    []
  );

  const resolveConflict = useCallback((mode: ConflictMode) => {
    conflictResolveRef.current?.(mode);
    conflictResolveRef.current = null;
    setConflictName(null);
  }, []);

  // Pause single upload: abort XHR and mark as paused (resume = restart from 0, HOME simple)
  const handlePause = useCallback((id: string) => {
    const uploading = uploads.find((u) => u.id === id && u.status === "uploading");
    if (uploading) {
      pauseRequestedRef.current = id;
      activeXhrRef.current?.abort();
    } else {
      setUploads((prev) => prev.map((u) => (u.id === id ? { ...u, status: "paused" as const } : u)));
    }
  }, [uploads]);

  const handleResume = useCallback((id: string) => {
    setUploads((prev) => prev.map((u) => (u.id === id ? { ...u, status: "pending" as const, progress: 0 } : u)));
    setTimeout(() => {
      if (!uploadingRef.current) {
      }
    }, 0);
  }, []);

  const handlePauseAll = useCallback(() => {
    const uploadingIds = uploads.filter((u) => u.status === "uploading").map((u) => u.id);
    if (uploadingIds.length > 0) {
      // pause the in-flight XHR first
      const first = uploadingIds[0];
      pauseRequestedRef.current = first;
      activeXhrRef.current?.abort();
    }
    // pending juga jadi paused
    setUploads((prev) => prev.map((u) => (u.status === "pending" || u.status === "uploading") ? { ...u, status: "paused" as const } : u));
  }, [uploads]);

  const handleResumeAll = useCallback(() => {
    setUploads((prev) => prev.map((u) => (u.status === "paused" ? { ...u, status: "pending" as const, progress: 0 } : u)));
  }, []);

  // Cancel every upload: abort the in-flight XHR, drop pending/active items,
  // stop the sequential loop, and dismiss a pending conflict dialog.
  const handleCancelAll = useCallback(() => {
    cancelRequestedRef.current = true;
    pauseRequestedRef.current = null;
    activeXhrRef.current?.abort();
    activeXhrRef.current = null;
    setUploads((prev) =>
      prev.filter((u) => u.status !== "pending" && u.status !== "uploading" && u.status !== "paused")
    );
    uploadingRef.current = false;
    conflictResolveRef.current?.("cancel");
    conflictResolveRef.current = null;
    setConflictName(null);
  }, []);

  // Sign requests with the public share token when uploading anonymously
  // into an edit-shared public link (null for dashboard uploads).
  const uploadUrl = (path: string) =>
    token ? `${path}?token=${encodeURIComponent(token)}` : path;

  const CHUNK_SIZE = 2 * 1024 * 1024;
  const uploadSingleFile = async (
    item: UploadItem,
    mode?: "overwrite" | "keep-both",
    targetFolderId?: string | null,
    displayName?: string
  ): Promise<void> => {
    if (cancelRequestedRef.current) return;
    const effFolderId = targetFolderId !== undefined ? targetFolderId : folderId;
    // Chunked resumable for files > 2MB (true resume, not restart)
    if (item.file.size > CHUNK_SIZE && !mode) {
      const totalChunks = Math.ceil(item.file.size / CHUNK_SIZE);
      // Chunk paralel (4 worker) dengan protokol offset backend.
      // Chunk TERAKHIR selalu dikirim sendiri setelah semua chunk
      // lain ter-ack — kontrak ini yang membuat finalisasi aman
      // (tidak ada hole). Resume sesi ini memakai himpunan chunk
      // ter-ack di memori, bukan ukuran .part server yang pada
      // protokol paralel bisa berlubang.
      const acked = ackedChunksRef.current.get(item.id) ?? new Set<number>();
      ackedChunksRef.current.set(item.id, acked);
      const chunkLen = (i: number) => Math.min(CHUNK_SIZE, item.file.size - i * CHUNK_SIZE);
      const loadedByChunk = new Map<number, number>();
      for (const i of acked) loadedByChunk.set(i, chunkLen(i));
      const reportProgress = () => {
        let doneBytes = 0;
        for (const v of loadedByChunk.values()) doneBytes += v;
        const overall = Math.min(99, Math.round((doneBytes / item.file.size) * 100));
        setUploads((prev) => prev.map((u) => (u.id === item.id ? { ...u, progress: overall } : u)));
      };
      const sendChunk = async (i: number) => {
        const start = i * CHUNK_SIZE;
        const end = Math.min(start + CHUNK_SIZE, item.file.size);
        const chunk = item.file.slice(start, end);
        const formData = new FormData();
        formData.append("chunk", chunk);
        formData.append("fileId", item.id);
        formData.append("chunkIndex", String(i));
        formData.append("totalChunks", String(totalChunks));
        formData.append("fileName", displayName ?? item.file.name);
        formData.append("fileSize", String(item.file.size));
        formData.append("chunkOffset", String(start));
        if (effFolderId) formData.append("folderId", effFolderId);
        await uploadWithProgress(uploadUrl("/api/files/chunk"), formData, (chunkPct) => {
          loadedByChunk.set(i, Math.round((chunkPct / 100) * (end - start)));
          reportProgress();
        });
        loadedByChunk.set(i, end - start);
        acked.add(i);
        reportProgress();
      };
      let pausedLocal = false;
      const markPaused = () => {
        pausedLocal = true;
        setUploads((prev) => prev.map((u) => (u.id === item.id ? { ...u, status: "paused" as const } : u)));
      };
      let nextChunk = 0;
      const chunkWorker = async () => {
        for (;;) {
          if (cancelRequestedRef.current || pausedLocal) return;
          if (pauseRequestedRef.current === item.id) {
            pauseRequestedRef.current = null;
            markPaused();
            return;
          }
          const i = nextChunk++;
          if (i >= totalChunks - 1) return;
          if (acked.has(i)) continue;
          try {
            await sendChunk(i);
          } catch (e) {
            if ((e as { paused?: boolean }).paused) {
              markPaused();
              return;
            }
            throw e;
          }
        }
      };
      const parallelCount = Math.max(0, totalChunks - 1);
      if (parallelCount > 0) {
        await Promise.all(
          Array.from({ length: Math.min(4, parallelCount) }, () => chunkWorker())
        );
      }
      if (cancelRequestedRef.current || pausedLocal) return;
      if (pauseRequestedRef.current === item.id) {
        pauseRequestedRef.current = null;
        markPaused();
        return;
      }
      // Chunk terakhir — sendiri, setelah semua chunk lain ter-ack.
      const lastIndex = totalChunks - 1;
      if (!acked.has(lastIndex)) {
        try {
          await sendChunk(lastIndex);
        } catch (e) {
          if ((e as { paused?: boolean }).paused) {
            markPaused();
            return;
          }
          throw e;
        }
      }
      ackedChunksRef.current.delete(item.id);
      return;
    }
    const formData = new FormData();
    formData.append("file", item.file);
    if (effFolderId) {
      formData.append("folderId", effFolderId);
    }
    if (mode) {
      formData.append("mode", mode);
    }

    try {
      await uploadWithProgress(uploadUrl("/api/files/upload"), formData, (percent) => {
        setUploads((prev) =>
          prev.map((u) => (u.id === item.id ? { ...u, progress: percent } : u))
        );
      });
    } catch (error) {
      if ((error as { paused?: boolean }).paused) {
        setUploads((prev) => prev.map((u) => (u.id === item.id ? { ...u, status: "paused" as const } : u)));
        return;
      }
      // Name already taken and no mode chosen yet → ask the user.
      if ((error as { status?: number }).status === 409) {
        // "Apply to all" already chosen for this run → resolve silently.
        const bulk = bulkConflictRef.current;
        if (bulk === "overwrite" || bulk === "keep-both") {
          return uploadSingleFile(item, bulk);
        }
        if (bulk === "skip") {
          setUploads((prev) => prev.filter((u) => u.id !== item.id));
          return;
        }

        const choice = await waitForConflictResolution(item.file.name);
        if (cancelRequestedRef.current) return; // cancelled while dialog open
        if (choice === "cancel") {
          // Cancel = stop the ENTIRE upload (all files), not just this one.
          handleCancelAll();
          return;
        }
        if (choice === "skip") {
          // Skip just this file, keep uploading the rest.
          setUploads((prev) => prev.filter((u) => u.id !== item.id));
          return;
        }
        if (choice === "skip-all") {
          bulkConflictRef.current = "skip";
          setUploads((prev) => prev.filter((u) => u.id !== item.id));
          return;
        }
        if (choice === "overwrite-all" || choice === "keep-both-all") {
          bulkConflictRef.current = choice === "overwrite-all" ? "overwrite" : "keep-both";
          return uploadSingleFile(item, bulkConflictRef.current);
        }
        // overwrite | keep-both → this file only, next conflict asks again.
        return uploadSingleFile(item, choice);
      }
      throw error;
    }
  };

  const uploadFolderFiles = async (
    items: UploadItem[],
    mode?: "overwrite" | "keep-both" | "skip",
    dirs?: string[]
  ): Promise<void> => {
    if (cancelRequestedRef.current) return;
    const formData = new FormData();

    for (const item of items) {
      formData.append("files", item.file);
      formData.append("paths", item.relativePath || item.file.name);
    }

    if (folderId) {
      formData.append("rootFolderId", folderId);
    }
    if (mode) {
      formData.append("mode", mode);
    }
    if (dirs && dirs.length > 0) {
      formData.append("dirs", JSON.stringify([...new Set(dirs)]));
    }

    try {
      // One request for the whole folder — XHR gives overall progress;
      // mirror it on every item of the batch.
      await uploadWithProgress(uploadUrl("/api/files/upload-folder"), formData, (percent) => {
        setUploads((prev) =>
          prev.map((u) =>
            items.some((item) => item.id === u.id) ? { ...u, progress: percent } : u
          )
        );
      });

      // Mark all as success
      setUploads((prev) =>
        prev.map((u) =>
          items.some((item) => item.id === u.id)
            ? { ...u, status: "success", progress: 100 }
            : u
        )
      );
      } catch (error) {
      if ((error as { paused?: boolean }).paused) {
        // Pause folder batch → semua item jadi paused
        setUploads((prev) => prev.map((u) => items.some((it) => it.id === u.id) ? { ...u, status: "paused" as const } : u));
        return;
      }
      // First conflict in the batch → ask the user once; the chosen mode
      // applies to the whole folder upload.
      if ((error as { status?: number }).status === 409) {
        const conflictData = (error as { data?: { conflict?: { name?: string } } }).data;
        const name = conflictData?.conflict?.name || items[0]?.file.name || "file";

        // "Apply to all" already chosen for this run → resolve silently.
        const bulk = bulkConflictRef.current;
        if (bulk === "overwrite" || bulk === "keep-both") {
          return uploadFolderFiles(items, bulk);
        }
        if (bulk === "skip") {
          // Server-side skip: one request, conflicting files untouched.
          return uploadFolderFiles(items, "skip");
        }

        const choice = await waitForConflictResolution(name);
        if (cancelRequestedRef.current) return; // cancelled while dialog open
        if (choice === "cancel") {
          // Cancel = stop the ENTIRE upload (all files), not just this batch.
          handleCancelAll();
          return;
        }
        if (choice === "skip") {
          // Skip only the conflicting file, keep the rest — drop it from
          // this batch and retry WITHOUT a mode so the next conflict asks.
          const remaining = items.filter((item) => item.file.name !== name);
          if (remaining.length === 0) {
            setUploads((prev) => prev.filter((u) => !items.some((item) => item.id === u.id)));
            return;
          }
          return uploadFolderFiles(remaining);
        }
        if (choice === "skip-all") {
          bulkConflictRef.current = "skip";
          return uploadFolderFiles(items, "skip");
        }
        if (choice === "overwrite-all" || choice === "keep-both-all") {
          bulkConflictRef.current = choice === "overwrite-all" ? "overwrite" : "keep-both";
          return uploadFolderFiles(items, bulkConflictRef.current);
        }
        // overwrite | keep-both → whole batch (single request), as before.
        return uploadFolderFiles(items, choice);
      }
      throw error;
    }
  };

  // Pool paralel 5 worker dengan isolasi error per item + retry
  // (chunked resume dari offset server). Dipakai jalur reguler dan
  // file besar dari upload folder.
  const runUploadPool = async (items: UploadItem[], fn: (item: UploadItem) => Promise<void>) => {
    const CONCURRENCY = 5;
    const queue = [...items];
    const workers = Array.from({ length: Math.min(CONCURRENCY, queue.length) }, async () => {
      while (queue.length) {
        if (cancelRequestedRef.current) break;
        const next = queue.shift();
        if (!next) break;
        let attempts = 0;
        for (;;) {
          try {
            await fn(next);
            break;
          } catch (e) {
            attempts++;
            if (cancelRequestedRef.current || attempts >= 3) {
              setUploads((prev) =>
                prev.map((u) =>
                  u.id === next.id
                    ? { ...u, status: "error", error: e instanceof Error ? e.message : "Upload failed" }
                    : u
                )
              );
              break;
            }
            await new Promise((r) => setTimeout(r, 800 * attempts));
          }
        }
        setUploads((prev) => {
          const cur = prev.find((u) => u.id === next.id);
          if (cur?.status === "paused") return prev;
          const isError = cur?.status === "error";
          if (isError) return prev;
          return prev.map((u) =>
            u.id === next.id ? { ...u, status: "success", progress: 100 } : u
          );
        });
      }
    });
    await Promise.all(workers);
  };

  const startUpload = useCallback(async () => {
    if (uploadingRef.current) return;
    uploadingRef.current = true;
    cancelRequestedRef.current = false;
    // "Apply to all" is per run — a fresh queue starts asking again.
    bulkConflictRef.current = null;

    const pendingItems = uploads.filter((u) => u.status === "pending");

    if (pendingItems.length === 0 && pendingDirsRef.current.length === 0) {
      uploadingRef.current = false;
      return;
    }

    // Mark all pending as uploading
    setUploads((prev) =>
      prev.map((u) => (u.status === "pending" ? { ...u, status: "uploading" } : u))
    );

    try {
      // Check if any file has a relativePath (folder upload)
      const hasFolderFiles = pendingItems.some((u) => u.relativePath);

      if (hasFolderFiles || pendingDirsRef.current.length > 0) {
        // File besar (>32 MiB) TIDAK lewat multipart folder: satu
        // request utuh mudah kena batas ukuran/timeout tunnel
        // (Cloudflare ~100 MB/request), persis gejala "berhenti di
        // tengah" pada folder kompleks. Mereka diupload lewat jalur
        // chunked-resume ke subfoldernya masing-masing. Sisanya
        // batch kecil per request seperti sebelumnya.
        const BIG_FILE_BYTES = 32 * 1024 * 1024;
        const bigItems = pendingItems.filter((u) => u.file.size > BIG_FILE_BYTES);
        const smallItems = pendingItems.filter((u) => u.file.size <= BIG_FILE_BYTES);
        const dirsToSend = pendingDirsRef.current.length > 0 ? [...new Set(pendingDirsRef.current)] : undefined;

        // Batch kecil untuk file kecil (maks 25 file / 64 MiB).
        const batches: UploadItem[][] = [];
        let batch: UploadItem[] = [];
        let batchBytes = 0;
        for (const item of smallItems) {
          if (batch.length > 0 && (batch.length >= 25 || batchBytes + item.file.size > 64 * 1024 * 1024)) {
            batches.push(batch);
            batch = [];
            batchBytes = 0;
          }
          batch.push(item);
          batchBytes += item.file.size;
        }
        if (batch.length > 0) batches.push(batch);
        // Hanya-folder-kosong: satu batch kosong khusus dirs.
        if (batches.length === 0 && dirsToSend) batches.push([]);
        let firstBatch = true;
        for (const b of batches) {
          if (cancelRequestedRef.current) break;
          try {
            await uploadFolderFiles(b, undefined, firstBatch ? dirsToSend : undefined);
            if (firstBatch) pendingDirsRef.current = [];
          } catch (e) {
            if (cancelRequestedRef.current) break;
            setUploads((prev) =>
              prev.map((u) =>
                b.some((item) => item.id === u.id)
                  ? { ...u, status: "error", error: e instanceof Error ? e.message : "Upload failed" }
                  : u
              )
            );
          }
          firstBatch = false;
        }

        if (bigItems.length > 0 && !cancelRequestedRef.current) {
          const listCache = new Map<string, { folders: any[]; files: any[] }>();
          const listFolder = async (fid: string | null) => {
            const key = fid ?? "root";
            const hit = listCache.get(key);
            if (hit) return hit;
            const data = await getJson<{ data: { folders: any[]; files: any[] } }>(
              uploadUrl(`/api/files?folderId=${fid ?? "root"}`)
            );
            const v = data?.data ?? { folders: [], files: [] };
            listCache.set(key, v);
            return v;
          };
          const resolveDir = async (relDir: string): Promise<string | null> => {
            let current: string | null = folderId;
            for (const seg of relDir.split("/").filter(Boolean)) {
              const listing = await listFolder(current);
              const found = listing.folders.find((f: any) => f.name === seg);
              if (found) {
                current = found.id;
                continue;
              }
              const created = await postJson<{ data: { folder: { id: string } } }>(
                uploadUrl("/api/folders"),
                current ? { name: seg, parentId: current } : { name: seg }
              );
              listing.folders.push(created.data.folder);
              current = created.data.folder.id;
            }
            return current;
          };
          const uniqueName = (name: string, taken: Set<string>) => {
            if (!taken.has(name)) return name;
            const dot = name.lastIndexOf(".");
            const base = dot > 0 ? name.slice(0, dot) : name;
            const ext = dot > 0 ? name.slice(dot) : "";
            let n = 1;
            while (taken.has(`${base} (${n})${ext}`)) n++;
            return `${base} (${n})${ext}`;
          };
          await runUploadPool(bigItems, async (item) => {
            const parts = (item.relativePath || item.file.name).split("/");
            const dirRel = parts.slice(0, -1).join("/");
            const targetFolderId = dirRel ? await resolveDir(dirRel) : folderId;
            let displayName = item.file.name;
            const listing = await listFolder(targetFolderId);
            const clash = listing.files.find((f: any) => f.name === displayName);
            if (clash) {
              const bulk = bulkConflictRef.current;
              if (bulk === "skip") {
                setUploads((prev) => prev.filter((u) => u.id !== item.id));
                return;
              }
              if (bulk === "overwrite") {
                await deleteJson(uploadUrl(`/api/files/${clash.id}`)).catch(() => undefined);
              } else if (bulk === "keep-both") {
                displayName = uniqueName(displayName, new Set(listing.files.map((f: any) => f.name)));
              } else {
                const choice = await waitForConflictResolution(displayName);
                if (cancelRequestedRef.current) return;
                if (choice === "cancel") {
                  handleCancelAll();
                  return;
                }
                if (choice === "skip" || choice === "skip-all") {
                  if (choice === "skip-all") bulkConflictRef.current = "skip";
                  setUploads((prev) => prev.filter((u) => u.id !== item.id));
                  return;
                }
                if (choice === "overwrite" || choice === "overwrite-all") {
                  if (choice === "overwrite-all") bulkConflictRef.current = "overwrite";
                  await deleteJson(uploadUrl(`/api/files/${clash.id}`)).catch(() => undefined);
                } else {
                  if (choice === "keep-both-all") bulkConflictRef.current = "keep-both";
                  displayName = uniqueName(displayName, new Set(listing.files.map((f: any) => f.name)));
                }
              }
            }
            await uploadSingleFile(item, undefined, targetFolderId, displayName);
          });
        }
      } else {
        // Upload files paralel 5 sekaligus (bukan 1 per 1)
        await runUploadPool(pendingItems, (item) => uploadSingleFile(item));
      }
    } catch (error) {
      // Cancelled uploads already had their items removed by handleCancelAll
      // — don't mark anything as an error (and don't refresh).
      if (cancelRequestedRef.current) {
        uploadingRef.current = false;
        return;
      }
      setUploads((prev) =>
        prev.map((u) =>
          u.status === "uploading"
            ? {
                ...u,
                status: "error",
                error: error instanceof Error ? error.message : "Upload failed",
              }
            : u
        )
      );
    }

    uploadingRef.current = false;
    onUploadComplete?.();
  }, [uploads, folderId, token, onUploadComplete]);

  useEffect(() => {
    if ((pendingCount > 0 || pendingDirsRef.current.length > 0) && !uploadingRef.current) {
      startUpload();
    }
  }, [uploads, pendingCount, startUpload]);

  const removeItem = (id: string) => {
    setUploads((prev) => prev.filter((u) => u.id !== id));
  };

  const clearCompleted = () => {
    setUploads((prev) => prev.filter((u) => u.status !== "success" && u.status !== "error"));
  };

  const handleFileInput = (e: React.ChangeEvent<HTMLInputElement>) => {
    if (e.target.files && e.target.files.length > 0) {
      addFiles(e.target.files, false);
      e.target.value = "";
    }
  };

  const handleFolderInput = (e: React.ChangeEvent<HTMLInputElement>) => {
    if (e.target.files && e.target.files.length > 0) {
      addFiles(e.target.files, true);
      e.target.value = "";
    }
  };

  // Expose addFiles and openFilePicker via global function — MUST be before any early return
  useEffect(() => {
    (window as any).__uploadWidget = { addFiles, openFilePicker, openFolderPicker };
    return () => {
      delete (window as any).__uploadWidget;
    };
  }, [addFiles, openFilePicker, openFolderPicker]);

  if (!isVisible && uploads.length === 0) {
    return (
      <>
        <input
          ref={fileInputRef}
          type="file"
          multiple
          onChange={handleFileInput}
          className="hidden"
        />
        <input
          ref={folderInputRef}
          type="file"
          multiple
          // @ts-ignore - webkitdirectory is not in the type definitions
          webkitdirectory=""
          onChange={handleFolderInput}
          className="hidden"
        />
      </>
    );
  }

  const isAllDone = uploads.length > 0 && activeCount === 0;

  // Get display name (show folder path if available)
  const getDisplayName = (item: UploadItem) => {
    if (item.relativePath) {
      // Show relative path but truncate
      const parts = item.relativePath.split("/");
      if (parts.length > 2) {
        return `.../${parts.slice(-2).join("/")}`;
      }
      return item.relativePath;
    }
    return item.file.name;
  };

  return (
    <>
      <input
        ref={fileInputRef}
        type="file"
        multiple
        onChange={handleFileInput}
        className="hidden"
      />
      <input
        ref={folderInputRef}
        type="file"
        multiple
        // @ts-ignore - webkitdirectory is not in the type definitions
        webkitdirectory=""
        onChange={handleFolderInput}
        className="hidden"
      />

      {/* Floating widget */}
      <div className="fixed bottom-[calc(4.5rem+env(safe-area-inset-bottom))] right-4 z-50 md:bottom-4">
        <div
          className={cn(
            "border rounded-xl shadow-2xl w-80 max-w-[calc(100vw-2rem)] overflow-hidden transition-all duration-200",
            isDark ? "bg-[#1A1A1A] border-white/[0.04]" : "bg-white border-slate-200"
          )}
        >
          {/* Header */}
          <div
            className={cn(
              "flex items-center justify-between px-4 py-2.5 cursor-pointer select-none",
              isDark ? "bg-[#1A1A1A]" : "bg-white"
            )}
            onClick={() => setIsExpanded(!isExpanded)}
          >
            <div className="flex items-center gap-2">
              {activeCount > 0 ? (
                <div className="w-5 h-5 border-2 border-blue-500 border-t-transparent rounded-full animate-spin" />
              ) : isAllDone ? (
                <CheckCircle className="w-5 h-5 text-green-400" />
              ) : (
                <KoraFileIcon name="file" mimeType="" className="w-5 h-5" />
              )}
              <span
                className={cn(
                  "text-sm font-medium",
                  isDark ? "text-white" : "text-slate-900"
                )}
              >
                {activeCount > 0
                  ? `Uploading ${uploads.length} file${uploads.length > 1 ? "s" : ""}`
                  : isAllDone
                  ? "Upload complete"
                  : `${uploads.length} file${uploads.length > 1 ? "s" : ""}`}
              </span>
            </div>
            <div className="flex items-center gap-1">
              {uploadingCount > 0 && (
                <button
                  onClick={(e) => {
                    e.stopPropagation();
                    handlePauseAll();
                  }}
                  title="Pause all"
                  className={cn(
                    "p-1 rounded transition-colors",
                    isDark
                      ? "text-zinc-400 hover:text-amber-400"
                      : "text-zinc-500 hover:text-amber-500 hover:bg-slate-100"
                  )}
                >
                  <span className="w-3 h-3 flex gap-0.5 items-center justify-center"><span className="w-0.5 h-3 bg-current rounded" /><span className="w-0.5 h-3 bg-current rounded" /></span>
                </button>
              )}
              {pausedCount > 0 && (
                <button
                  onClick={(e) => {
                    e.stopPropagation();
                    handleResumeAll();
                  }}
                  title="Resume all"
                  className="p-1 text-amber-400 hover:text-blue-400 rounded transition-colors"
                >
                  <span className="w-0 h-0 border-l-[7px] border-l-current border-y-[5px] border-y-transparent ml-0.5 block" />
                </button>
              )}
              <button
                title={isExpanded ? "Collapse" : "Expand"}
                className={cn(
                  "p-1 rounded transition-colors",
                  isDark
                    ? "text-zinc-400 hover:text-slate-900"
                    : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
                )}
              >
                {isExpanded ? (
                  <ChevronDown className="w-4 h-4" />
                ) : (
                  <ChevronUp className="w-4 h-4" />
                )}
              </button>
              {activeCount > 0 && (
                <button
                  onClick={(e) => {
                    e.stopPropagation();
                    handleCancelAll();
                  }}
                  title="Cancel all uploads"
                  className={cn(
                    "p-1 rounded transition-colors",
                    isDark
                      ? "text-zinc-400 hover:text-red-400"
                      : "text-zinc-500 hover:text-red-500 hover:bg-slate-100"
                  )}
                >
                  <XCircle className="w-4 h-4" />
                </button>
              )}
              {isAllDone && (
                <button
                  title="Close"
                  onClick={(e) => {
                    e.stopPropagation();
                    clearCompleted();
                    setIsVisible(false);
                    setIsFolderMode(false);
                  }}
                  className={cn(
                    "p-1 rounded transition-colors",
                    isDark
                      ? "text-zinc-400 hover:text-slate-900"
                      : "text-zinc-500 hover:text-slate-900 hover:bg-slate-100"
                  )}
                >
                  <X className="w-4 h-4" />
                </button>
              )}
            </div>
          </div>

          {/* Overall progress bar */}
          {activeCount > 0 && (
            <div className={cn("h-0.5", isDark ? "bg-[#232323]" : "bg-slate-200")}>
              <div
                className="h-full bg-blue-500 transition-all duration-300"
                style={{ width: `${overallProgress}%` }}
              />
            </div>
          )}

          {/* File list */}
          {isExpanded && (
            <div
              className={cn(
                "max-h-60 overflow-y-auto divide-y",
                isDark ? "divide-white/5/50" : "divide-slate-100"
              )}
            >
              {uploads.map((item) => (
                <div
                  key={item.id}
                  className={cn(
                    "flex items-center gap-3 px-4 py-2 transition-colors",
                    isDark ? "hover:bg-[#232323]/30" : "hover:bg-slate-50"
                  )}
                >
                  <div
                    className={cn(
                      "w-8 h-8 rounded-md flex items-center justify-center shrink-0",
                      isDark ? "bg-[#232323]/50" : "bg-slate-100"
                    )}
                  >
                    {item.status === "success" ? (
                      <CheckCircle className="w-4 h-4 text-green-400" />
                    ) : item.status === "error" ? (
                      <AlertCircle className="w-4 h-4 text-red-400" />
                    ) : item.status === "uploading" ? (
                      <div className="w-4 h-4 border-2 border-blue-500 border-t-transparent rounded-full animate-spin" />
                    ) : item.relativePath ? (
                      <KoraFolderIcon className="w-5 h-5" />
                    ) : (
                      <KoraFileIcon name={item.file.name} mimeType={item.file.type || ""} className="w-5 h-5" />
                    )}
                  </div>
                  <div className="flex-1 min-w-0">
                    <p
                      className={cn(
                        "text-xs truncate",
                        isDark ? "text-white" : "text-slate-900"
                      )}
                    >
                      {getDisplayName(item)}
                    </p>
                    <div className="flex items-center gap-2 mt-0.5">
                      <p className="text-[10px] text-zinc-500">
                        {formatFileSize(item.file.size)}
                      </p>
                      {item.status === "uploading" && (
                        <p className="text-[10px] text-blue-400">{item.progress}%</p>
                      )}
                      {item.status === "paused" && (
                        <p className="text-[10px] text-amber-400">Paused {item.progress}%</p>
                      )}
                      {item.status === "error" && (
                        <p className="text-[10px] text-red-400">{item.error}</p>
                      )}
                    </div>
                    {(item.status === "uploading" || item.status === "paused") && (
                      <div
                        className={cn(
                          "h-0.5 rounded-full mt-1",
                          isDark ? "bg-[#232323]" : "bg-slate-200"
                        )}
                      >
                        <div
                          className={`h-full rounded-full transition-all duration-300 ${item.status === "paused" ? "bg-amber-500" : "bg-blue-500"}`}
                          style={{ width: `${item.progress}%` }}
                        />
                      </div>
                    )}
                  </div>
                  {item.status === "uploading" && (
                    <button
                      onClick={() => handlePause(item.id)}
                      title="Pause"
                      className="p-1 text-zinc-400 hover:text-amber-400 rounded transition-colors shrink-0"
                    >
                      <span className="w-3 h-3 flex gap-0.5 items-center justify-center"><span className="w-0.5 h-3 bg-current rounded" /><span className="w-0.5 h-3 bg-current rounded" /></span>
                    </button>
                  )}
                  {item.status === "paused" && (
                    <button
                      onClick={() => handleResume(item.id)}
                      title="Resume"
                      className="p-1 text-amber-400 hover:text-blue-400 rounded transition-colors shrink-0"
                    >
                      <span className="w-0 h-0 border-l-[6px] border-l-current border-y-[4px] border-y-transparent ml-0.5" />
                    </button>
                  )}
                  <button
                    onClick={() => removeItem(item.id)}
                    className={cn(
                      "p-0.5 rounded transition-colors shrink-0",
                      isDark
                        ? "text-zinc-500 hover:text-slate-900"
                        : "text-zinc-400 hover:text-slate-900"
                    )}
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>

      {/* Name-conflict confirmation dialog */}
      {conflictName && (
        <Modal onClose={() => resolveConflict("cancel")} size="md">
          <ModalHeader title="File already exists" onClose={() => resolveConflict("cancel")} />
          <ModalBody className="px-4 py-3">
            <div className="flex items-start gap-3">
              <div className="w-9 h-9 rounded-lg bg-amber-500/10 flex items-center justify-center shrink-0">
                <AlertCircle className="w-5 h-5 text-amber-400" />
              </div>
              <div className="min-w-0">
                <p
                  className={cn(
                    "text-sm font-medium break-all",
                    isDark ? "text-white" : "text-slate-900"
                  )}
                >
                  "{conflictName}"
                </p>
                <p
                  className={cn(
                    "text-xs mt-1",
                    isDark ? "text-zinc-400" : "text-zinc-600"
                  )}
                >
                  A file with this name already exists in this folder. What would you like to do?
                </p>
                <p className="text-[11px] text-zinc-500 mt-2">
                  <span className={cn(isDark ? "text-zinc-300" : "text-zinc-700")}>
                    Overwrite
                  </span>{" "}
                  — the old file is saved as a version in the version history.
                </p>
              </div>
            </div>
          </ModalBody>
          <ModalFooter className="flex flex-col items-stretch justify-start gap-1.5">
            {/* This file only */}
            <div className="flex gap-1.5">
              <button
                onClick={() => resolveConflict("skip")}
                className={cn(
                  "flex-1 flex items-center justify-center gap-1.5 px-2 py-1.5 text-xs font-medium rounded-lg transition-colors",
                  isDark
                    ? "text-zinc-200 bg-[#232323] hover:bg-zinc-700"
                    : "text-zinc-700 bg-slate-100 hover:bg-slate-200"
                )}
              >
                <SkipForward className="w-3.5 h-3.5" />
                Skip
              </button>
              <button
                onClick={() => resolveConflict("keep-both")}
                className={cn(
                  "flex-1 flex items-center justify-center gap-1.5 px-2 py-1.5 text-xs font-medium rounded-lg transition-colors",
                  isDark
                    ? "text-white bg-[#232323] hover:bg-zinc-700"
                    : "text-slate-900 bg-slate-100 hover:bg-slate-200"
                )}
              >
                <Copy className="w-3.5 h-3.5" />
                Keep both
              </button>
              <button
                onClick={() => resolveConflict("overwrite")}
                className="flex-1 flex items-center justify-center gap-1.5 px-2 py-1.5 text-xs font-medium text-white bg-blue-600 hover:bg-blue-500 rounded-lg transition-colors"
              >
                <RefreshCw className="w-3.5 h-3.5" />
                Overwrite
              </button>
            </div>
            {/* Apply to every remaining conflict */}
            <div className="flex gap-1.5">
              <button
                onClick={() => resolveConflict("skip-all")}
                className={cn(
                  "flex-1 flex items-center justify-center gap-1.5 px-2 py-1.5 text-[11px] border rounded-lg transition-colors",
                  isDark
                    ? "text-zinc-300 border-white/[0.04] hover:bg-[#232323]/50"
                    : "text-zinc-600 border-slate-200 hover:bg-slate-100"
                )}
              >
                <SkipForward className="w-3 h-3" />
                Skip all
              </button>
              <button
                onClick={() => resolveConflict("keep-both-all")}
                className={cn(
                  "flex-1 flex items-center justify-center gap-1.5 px-2 py-1.5 text-[11px] border rounded-lg transition-colors",
                  isDark
                    ? "text-zinc-300 border-white/[0.04] hover:bg-[#232323]/50"
                    : "text-zinc-600 border-slate-200 hover:bg-slate-100"
                )}
              >
                <Copy className="w-3 h-3" />
                Keep both all
              </button>
              <button
                onClick={() => resolveConflict("overwrite-all")}
                className={cn(
                  "flex-1 flex items-center justify-center gap-1.5 px-2 py-1.5 text-[11px] border rounded-lg transition-colors",
                  isDark
                    ? "text-zinc-300 border-white/[0.04] hover:bg-[#232323]/50"
                    : "text-zinc-600 border-slate-200 hover:bg-slate-100"
                )}
              >
                <RefreshCw className="w-3 h-3" />
                Overwrite all
              </button>
            </div>
            {/* Cancel the whole upload */}
            <button
              onClick={() => resolveConflict("cancel")}
              className={cn(
                "flex items-center justify-center gap-1.5 px-2 py-1.5 text-xs font-medium border rounded-lg transition-colors",
                isDark
                  ? "text-red-400 border-red-500/30 hover:bg-red-500/10"
                  : "text-red-600 border-red-200 hover:bg-red-50"
              )}
            >
              <XCircle className="w-3.5 h-3.5" />
              Cancel upload
            </button>
          </ModalFooter>
        </Modal>
      )}
    </>
  );
}