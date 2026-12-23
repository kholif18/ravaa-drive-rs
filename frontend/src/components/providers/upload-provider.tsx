"use client";

import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useRef,
  useState,
} from "react";
import { UploadWidget, type UploadWidgetHandle } from "@/components/drive/upload-widget";

interface UploadContextValue {
  /**
   * Target folder for NEW uploads from this page (null = My Drive root).
   * The optional `token` is a public share token — when set, the upload
   * widget signs its requests with `?token=` so ANONYMOUS visitors of an
   * edit-shared public link can upload into the shared tree.
   */
  setFolderTarget: (folderId: string | null, token?: string | null) => void;
  /** Page-level refresh callback fired when an upload batch completes. */
  registerRefresh: (cb: (() => void) | null) => void;
  openFilePicker: () => void;
  openFolderPicker: () => void;
  addFiles: (files: FileList | File[], folderMode?: boolean, dirs?: string[]) => void;
  /** True while any upload is pending or in flight (used by IdleLogout). */
  hasActiveUploads: () => boolean;
}

const UploadContext = createContext<UploadContextValue | null>(null);

export function useUpload(): UploadContextValue {
  const ctx = useContext(UploadContext);
  if (!ctx) throw new Error("useUpload must be used within UploadProvider");
  return ctx;
}

/**
 * Mounts the global UploadWidget ONCE (here, in the root layout) so uploads
 * keep running in the background while the user navigates between pages.
 * Pages never render their own widget — they only point the target folder
 * at the current context and register a refresh callback via useUpload().
 */
export function UploadProvider({ children }: { children: React.ReactNode }) {
  const [uploadTarget, setUploadTarget] = useState<{
    folderId: string | null;
    token: string | null;
  }>({ folderId: null, token: null });
  const [hasActive, setHasActive] = useState(false);
  const refreshRef = useRef<(() => void) | null>(null);
  const widgetRef = useRef<UploadWidgetHandle>(null);

  const setFolderTarget = useCallback(
    (folderId: string | null, token: string | null = null) =>
      setUploadTarget({ folderId, token }),
    []
  );

  const registerRefresh = useCallback((cb: (() => void) | null) => {
    refreshRef.current = cb;
  }, []);

  const openFilePicker = useCallback(() => widgetRef.current?.openFilePicker(), []);

  const openFolderPicker = useCallback(() => widgetRef.current?.openFolderPicker(), []);

  const addFiles = useCallback((files: FileList | File[], folderMode = false, dirs?: string[]) => {
    widgetRef.current?.addFiles(files, folderMode, dirs);
  }, []);

  const hasActiveUploads = useCallback(() => hasActive, [hasActive]);

  const value = useMemo<UploadContextValue>(
    () => ({
      setFolderTarget,
      registerRefresh,
      openFilePicker,
      openFolderPicker,
      addFiles,
      hasActiveUploads,
    }),
    [setFolderTarget, registerRefresh, openFilePicker, openFolderPicker, addFiles, hasActiveUploads]
  );

  return (
    <UploadContext.Provider value={value}>
      {children}
      <UploadWidget
        ref={widgetRef}
        folderId={uploadTarget.folderId}
        token={uploadTarget.token}
        onActiveChange={setHasActive}
        onUploadComplete={() => refreshRef.current?.()}
      />
    </UploadContext.Provider>
  );
}