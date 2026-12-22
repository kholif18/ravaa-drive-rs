import { useState, useCallback, useEffect, useRef } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  Download,
  AlertTriangle,
  CheckCircle,
  Loader2,
  Bold,
  Italic,
  Heading1,
  Heading2,
  Heading3,
  List,
  ListOrdered,
  Quote,
  Code,
  Link,
  Minus,
  Undo2,
  Redo2,
} from "lucide-react";
import { cn, isMarkdownFile } from "@/lib/utils";
import { ApiError, putJson } from "@/lib/api";

const MAX_TEXT_BYTES = 1024 * 1024; // 1 MB — must match the PUT route

interface TextPreviewProps {
  fileId: string;
  fileName: string;
  /** Public share token — passed to raw/content routes for shared previews. */
  token?: string;
  /** Whether the current user may edit (owner / edit share). */
  canEdit: boolean;
  isDark: boolean;
  /** Controlled mode so the parent header can flip into editing. */
  mode: "view" | "edit";
  onModeChange: (mode: "view" | "edit") => void;
  /** File.updatedAt when this preview was loaded — sent back for conflict detection. */
  updatedAt: string;
  /** Called after a successful save so the parent can re-fetch file info. */
  onSaved?: () => void;
}

export function TextPreview({
  fileId,
  fileName,
  token,
  canEdit,
  isDark,
  mode,
  onModeChange,
  updatedAt,
  onSaved,
}: TextPreviewProps) {
  const [content, setContent] = useState<string | null>(null);
  const [original, setOriginal] = useState("");
  const [draft, setDraft] = useState("");
  // Custom undo/redo history. A controlled <textarea> keeps its value in
  // React state, so the browser's native undo stack no longer applies to the
  // value (it only tracks DOM mutations). We therefore snapshot the draft
  // before every change and push/pop our own stacks.
  const [undoStack, setUndoStack] = useState<string[]>([]);
  const [redoStack, setRedoStack] = useState<string[]>([]);
  const undoStackRef = useRef<string[]>([]);
  const redoStackRef = useRef<string[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [isTooLarge, setIsTooLarge] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [saveState, setSaveState] = useState<"idle" | "saving" | "saved">("idle");
  const [saveError, setSaveError] = useState<string | null>(null);
  const loadedUpdatedAtRef = useRef<string | null>(null);
  // Mirrors `mode` for use inside the load effect (avoids re-running the
  // whole effect when mode changes, which would refetch mid-typing).
  const editingRef = useRef(false);
  const hasContentRef = useRef(false);
  // Monotonically increasing counter — bumped after each save so the raw URL
  // always changes and the browser can never serve a stale cached response.
  // Monotonically increasing counter — bumped after each save so the raw URL
  // always changes and the browser can never serve a stale cached response.
  const [cacheBust, setCacheBust] = useState(() => Date.now());

  const rawUrl = token
    ? `/api/files/${fileId}/raw?token=${token}&v=${cacheBust}`
    : `/api/files/${fileId}/raw?v=${cacheBust}`;
  const downloadUrl = token
    ? `/api/files/${fileId}/download?token=${token}`
    : `/api/files/${fileId}/download`;

  const isMarkdown = isMarkdownFile(fileName);
  const isDirty = draft !== original;

  // Keep the editing flag in a ref so the load effect can check it without
  // being in its dependency array (adding `mode` would refetch on every
  // toggle between view and editor).
  useEffect(() => {
    editingRef.current = mode === "edit";
  }, [mode]);

  // Load the file content whenever the preview (re)loads — e.g. after a save
  // the parent re-fetches file info and updatedAt changes, refreshing this.
  useEffect(() => {
    let cancelled = false;

    const load = async () => {
      // Only show the full-screen spinner when nothing is on screen yet —
      // never replace the editor under the user's hands.
      if (!hasContentRef.current) setIsLoading(true);
      setError(null);
      setSaveError(null);
      try {
        // Konten teks mentah (bukan envelope JSON) — fetch mentah yang sah.
        const response = await fetch(rawUrl);
        if (!response.ok) {
          setError(`Failed to load content (${response.status})`);
          return;
        }
        const text = await response.text();
        const byteLength = new TextEncoder().encode(text).length;
        if (byteLength > MAX_TEXT_BYTES) {
          setIsTooLarge(true);
          setContent(null);
          return;
        }
        setIsTooLarge(false);
        const hadContent = hasContentRef.current;
        hasContentRef.current = true;
        // Skip clobbering the textarea while the user is editing — a reload
        // (e.g. right after a save) must not wipe their keystrokes.
        if (!hadContent || !editingRef.current) {
          setContent(text);
          setOriginal(text);
          setDraft(text);
          clearHistory();
        }
        loadedUpdatedAtRef.current = updatedAt;
      } catch {
        setError("Failed to load file content");
      } finally {
        if (!cancelled) setIsLoading(false);
      }
    };

    load();
    return () => {
      cancelled = true;
    };
  }, [rawUrl, updatedAt]);

  const handleSave = useCallback(async () => {
    if (isSaving) return;
    setIsSaving(true);
    setSaveState("saving");
    setSaveError(null);

    try {
      const url = token
        ? `/api/files/${fileId}/content?token=${token}`
        : `/api/files/${fileId}/content`;
      const data = await putJson<{ data: { file?: { updatedAt?: string } } }>(url, { content: draft, updatedAt: loadedUpdatedAtRef.current });

      // Saved — the old bytes are now a version in the version dialog.
      // Update the conflict baseline from the SERVER's response (it returns
      // the fresh updatedAt). Never rely on the parent refetch chain here:
      // if it doesn't change our updatedAt prop, the next save would 409.
      if (data?.data?.file?.updatedAt) {
        loadedUpdatedAtRef.current = data.data.file.updatedAt;
      }
      // Bust the browser cache so the next fetch (or reload) gets the
      // fresh bytes, not a stale immutable-cached response.
      setCacheBust((n) => n + 1);
      // Set the content immediately: the viewer must show the new text even
      // if the parent refetch chain doesn't re-run the load effect.
      setContent(draft);
      setOriginal(draft);
      setSaveState("saved");
      onSaved?.();
      window.setTimeout(() => {
        setSaveState("idle");
        onModeChange("view");
      }, 700);
    } catch (e: any) {
      // Cabang status lama (409/413/403) dipertahankan lewat ApiError.
      if (e instanceof ApiError && e.status === 409) {
        setSaveError("The file has changed since you opened it. Reload the file first.");
      } else if (e instanceof ApiError && e.status === 413) {
        setSaveError("File size exceeds the 1 MB limit.");
      } else if (e instanceof ApiError && e.status === 403) {
        setSaveError("You do not have permission to edit this file.");
      } else if (e instanceof ApiError) {
        setSaveError(e.message || "Failed to save changes.");
      } else {
        setSaveError("Failed to save changes. Please try again.");
      }
    } finally {
      setIsSaving(false);
    }
  }, [draft, fileId, token, isSaving, onSaved, onModeChange]);

  const handleCancel = useCallback(() => {
    setDraft(original);
    clearHistory();
    setSaveError(null);
    onModeChange("view");
  }, [original, onModeChange]);

  const textareaRef = useRef<HTMLTextAreaElement>(null);

  /**
   * Apply a new draft value, recording the previous value in the undo stack.
   * Any new edit invalidates the redo stack (standard editor behavior).
   */
  const commitDraft = useCallback(
    (next: string) => {
      undoStackRef.current = [...undoStackRef.current, draft];
      setUndoStack(undoStackRef.current);
      redoStackRef.current = [];
      setRedoStack([]);
      setDraft(next);
    },
    [draft]
  );

  const handleUndo = useCallback(() => {
    const prev = undoStackRef.current[undoStackRef.current.length - 1];
    if (prev === undefined) return;
    undoStackRef.current = undoStackRef.current.slice(0, -1);
    setUndoStack(undoStackRef.current);
    redoStackRef.current = [...redoStackRef.current, draft];
    setRedoStack(redoStackRef.current);
    setDraft(prev);
    requestAnimationFrame(() => textareaRef.current?.focus());
  }, [draft]);

  const handleRedo = useCallback(() => {
    const next = redoStackRef.current[redoStackRef.current.length - 1];
    if (next === undefined) return;
    redoStackRef.current = redoStackRef.current.slice(0, -1);
    setRedoStack(redoStackRef.current);
    undoStackRef.current = [...undoStackRef.current, draft];
    setUndoStack(undoStackRef.current);
    setDraft(next);
    requestAnimationFrame(() => textareaRef.current?.focus());
  }, [draft]);

  const clearHistory = useCallback(() => {
    undoStackRef.current = [];
    redoStackRef.current = [];
    setUndoStack([]);
    setRedoStack([]);
  }, []);

  /**
   * Insert an inline markdown pair around the current selection.
   * With no selection the placeholder text is inserted and selected so the
   * user can immediately type over it.
   */
  const applyInlineFormat = useCallback(
    (prefix: string, suffix: string, placeholder: string) => {
      const el = textareaRef.current;
      if (!el) return;
      const start = el.selectionStart;
      const end = el.selectionEnd;
      const selected = draft.slice(start, end);
      const text = selected || placeholder;
      const next = draft.slice(0, start) + prefix + text + suffix + draft.slice(end);
      commitDraft(next);
      requestAnimationFrame(() => {
        el.focus();
        const newStart = start + prefix.length;
        el.setSelectionRange(newStart, newStart + text.length);
      });
    },
    [draft, commitDraft]
  );

  /** Prefix the current line (or all selected lines) with `prefix`. */
  const applyLineFormat = useCallback(
    (prefix: string) => {
      const el = textareaRef.current;
      if (!el) return;
      const start = el.selectionStart;
      const end = el.selectionEnd;
      const lineStart = draft.lastIndexOf("\n", start - 1) + 1;
      const lines = draft.slice(lineStart, end).split("\n");
      const inserted = lines
        .map((l) => (l.startsWith(prefix.trim()) ? l : prefix + l))
        .join("\n");
      const next = draft.slice(0, lineStart) + inserted + draft.slice(end);
      commitDraft(next);
      requestAnimationFrame(() => {
        el.focus();
        el.setSelectionRange(lineStart, lineStart + inserted.length);
      });
    },
    [draft, commitDraft]
  );

  /** Insert a standalone block (horizontal rule) with surrounding blank lines. */
  const applyBlockFormat = useCallback(
    (block: string) => {
      const el = textareaRef.current;
      if (!el) return;
      const pos = el.selectionStart;
      const before = draft.slice(0, pos).replace(/\s+$/, "");
      const after = draft.slice(el.selectionEnd).replace(/^\s+/, "");
      const separator = before ? "\n\n" : "";
      const next = `${before}${separator}${block}${separator}${after}`;
      commitDraft(next);
      requestAnimationFrame(() => {
        el.focus();
        el.setSelectionRange(pos, pos);
      });
    },
    [draft, commitDraft]
  );

  // Ctrl/Cmd+Z undo, Ctrl/Cmd+Shift+Z or Ctrl/Cmd+Y redo, Ctrl/Cmd+S save —
  // prevent the browser's default actions for all three.
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if (mode !== "edit") return;
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      if (mod && key === "z") {
        e.preventDefault();
        if (e.shiftKey) {
          handleRedo();
        } else {
          handleUndo();
        }
      } else if (mod && key === "y") {
        e.preventDefault();
        handleRedo();
      } else if (mod && key === "s") {
        e.preventDefault();
        if (draft !== original && !isSaving) handleSave();
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [mode, draft, original, isSaving, handleSave, handleUndo, handleRedo]);

  const base = isDark
    ? {
        text: "text-zinc-300",
        textStrong: "text-white",
        subtle: "text-zinc-500",
        panel: "bg-[#141414]/60 border border-white/[0.03]",
        editorBg: "bg-[#0A0A0A]",
      }
    : {
        text: "text-zinc-700",
        textStrong: "text-slate-900",
        subtle: "text-zinc-500",
        panel: "bg-white border border-slate-200",
        editorBg: "bg-white",
      };

  // ---- loading / error / too-large states ----
  if (isLoading) {
    return (
      <div className="flex items-center justify-center h-full w-full">
        <div className="animate-spin rounded-full h-6 w-6 border-b-2 border-blue-500" />
      </div>
    );
  }

  if (error) {
    return (
      <div className="flex flex-col items-center justify-center p-12 text-center">
        <p className={cn("mb-4 text-sm", base.subtle)}>{error}</p>
      </div>
    );
  }

  if (isTooLarge) {
    return (
      <div className="flex flex-col items-center justify-center p-12 text-center max-w-md">
        <AlertTriangle className="w-12 h-12 text-amber-400 mb-4" />
        <p className={cn("text-sm font-medium", base.textStrong)}>
          File is too large to open in the editor.
        </p>
        <p className={cn("text-xs mt-1", base.subtle)}>
          The editor supports files up to 1 MB. Please download the file to view it.
        </p>
        <a
          href={downloadUrl}
          className="mt-5 flex items-center gap-2 px-4 py-2 bg-blue-600 hover:bg-blue-700 text-white rounded-lg transition-colors text-sm"
        >
          <Download className="w-4 h-4" />
          Download
        </a>
      </div>
    );
  }

  if (content === null) return null;

  // ---- editor ----
  if (mode === "edit" && canEdit) {
    const fmtBtn = (title: string, onClick: () => void, children: React.ReactNode) => (
      <button
        type="button"
        title={title}
        aria-label={title}
        onClick={onClick}
        className={cn(
          "h-7 w-7 flex items-center justify-center rounded-md transition-colors",
          isDark
            ? "text-zinc-300 hover:bg-[#232323] hover:text-white"
            : "text-zinc-500 hover:bg-slate-200 hover:text-slate-900"
        )}
      >
        {children}
      </button>
    );

    return (
      // absolute inset-0: fills the preview area regardless of the parent
      // flex/height chain (mobile browsers often collapse 100% heights)
      <div className={cn("absolute inset-0 flex flex-col min-h-0", isDark ? "bg-[#0A0A0A]" : "bg-white")}>
        <div className={cn("h-12 shrink-0 flex items-center justify-between px-4 border-b", base.panel, isDark ? "border-white/[0.03]" : "border-slate-200")}>
          <div className="flex items-center gap-2 min-w-0">
            {saveState === "saving" && (
              <span className="flex items-center gap-1.5 text-xs text-blue-400">
                <Loader2 className="w-3.5 h-3.5 animate-spin" /> Saving...
              </span>
            )}
            {saveState === "saved" && (
              <span className="flex items-center gap-1.5 text-xs text-green-400">
                <CheckCircle className="w-3.5 h-3.5" /> Saved
              </span>
            )}
            {saveError && (
              <span className="text-xs text-red-400 truncate">{saveError}</span>
            )}
            {saveState === "idle" && !saveError && isDirty && (
              <span className={cn("text-xs", base.subtle)}>Unsaved changes</span>
            )}
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button
              onClick={handleCancel}
              className={cn(
                "px-3 py-1.5 text-sm rounded-lg transition-colors",
                isDark
                  ? "text-zinc-300 hover:bg-[#1A1A1A]"
                  : "text-zinc-400 hover:bg-slate-100"
              )}
            >
              Cancel
            </button>
            <button
              onClick={handleSave}
              disabled={!isDirty || isSaving}
              className="px-4 py-1.5 text-sm font-medium text-white bg-blue-600 hover:bg-blue-500 disabled:opacity-40 disabled:cursor-not-allowed rounded-lg transition-colors"
            >
              Save
            </button>
          </div>
        </div>

        {/* Toolbar — Undo/Redo always available in the editor for any text
            file; the markdown formatting buttons only show for .md files. */}
        <div
          className={cn(
            "h-10 shrink-0 flex items-center gap-0.5 px-2 border-b overflow-x-auto",
            base.panel,
            isDark ? "border-white/[0.03]" : "border-slate-200"
          )}
        >
          <button
            type="button"
            title="Undo (Ctrl+Z)"
            aria-label="Undo"
            onClick={handleUndo}
            disabled={undoStack.length === 0}
            className={cn(
              "h-7 w-7 flex items-center justify-center rounded-md transition-colors disabled:opacity-30 disabled:cursor-not-allowed",
              isDark
                ? "text-zinc-300 hover:bg-[#232323] hover:text-white"
                : "text-zinc-500 hover:bg-slate-200 hover:text-slate-900"
            )}
          >
            <Undo2 className="w-4 h-4" />
          </button>
          <button
            type="button"
            title="Redo (Ctrl+Y)"
            aria-label="Redo"
            onClick={handleRedo}
            disabled={redoStack.length === 0}
            className={cn(
              "h-7 w-7 flex items-center justify-center rounded-md transition-colors disabled:opacity-30 disabled:cursor-not-allowed",
              isDark
                ? "text-zinc-300 hover:bg-[#232323] hover:text-white"
                : "text-zinc-500 hover:bg-slate-200 hover:text-slate-900"
            )}
          >
            <Redo2 className="w-4 h-4" />
          </button>
          {isMarkdown && (
            <>
              <span className={cn("mx-1 h-4 w-px shrink-0", isDark ? "bg-[#232323]" : "bg-slate-200")} />
              {fmtBtn("Bold", () => applyInlineFormat("**", "**", "bold text"), <Bold className="w-4 h-4" />)}
              {fmtBtn("Italic", () => applyInlineFormat("*", "*", "italic text"), <Italic className="w-4 h-4" />)}
              <span className={cn("mx-1 h-4 w-px shrink-0", isDark ? "bg-[#232323]" : "bg-slate-200")} />
              {fmtBtn("Heading 1", () => applyLineFormat("# "), <Heading1 className="w-4 h-4" />)}
              {fmtBtn("Heading 2", () => applyLineFormat("## "), <Heading2 className="w-4 h-4" />)}
              {fmtBtn("Heading 3", () => applyLineFormat("### "), <Heading3 className="w-4 h-4" />)}
              <span className={cn("mx-1 h-4 w-px shrink-0", isDark ? "bg-[#232323]" : "bg-slate-200")} />
              {fmtBtn("Bulleted list", () => applyLineFormat("- "), <List className="w-4 h-4" />)}
              {fmtBtn("Numbered list", () => applyLineFormat("1. "), <ListOrdered className="w-4 h-4" />)}
              {fmtBtn("Quote", () => applyLineFormat("> "), <Quote className="w-4 h-4" />)}
              <span className={cn("mx-1 h-4 w-px shrink-0", isDark ? "bg-[#232323]" : "bg-slate-200")} />
              {fmtBtn("Inline code", () => applyInlineFormat("`", "`", "code"), <Code className="w-4 h-4" />)}
              {fmtBtn("Link", () => applyInlineFormat("[", "](https://)", "link text"), <Link className="w-4 h-4" />)}
              {fmtBtn("Horizontal rule", () => applyBlockFormat("---"), <Minus className="w-4 h-4" />)}
            </>
          )}
        </div>

        <textarea
          ref={textareaRef}
          value={draft}
          onChange={(e) => commitDraft(e.target.value)}
          className={cn(
            "flex-1 w-full min-h-0 resize-none outline-none font-mono text-sm leading-relaxed p-4",
            base.editorBg,
            isDark ? "text-zinc-100 placeholder-slate-600" : "text-slate-900 placeholder-zinc-400"
          )}
          spellCheck={false}
          autoFocus
        />
      </div>
    );
  }

  // ---- viewer ----
  return (
    <div className={cn("absolute inset-0 min-h-0 overflow-y-auto", isDark ? "bg-[#141414]/40" : "bg-white/60")}>
      {isMarkdown ? (
        <div className={cn("max-w-3xl mx-auto px-6 py-6 text-sm", base.text)}>
          <ReactMarkdown
            remarkPlugins={[remarkGfm]}
            components={{
              h1: ({ children }) => (
                <h1 className={cn("text-2xl font-bold mt-6 mb-3 pb-2 border-b", isDark ? "text-white border-white/[0.04]" : "text-slate-900 border-slate-200")}>
                  {children}
                </h1>
              ),
              h2: ({ children }) => (
                <h2 className={cn("text-xl font-bold mt-5 mb-2", isDark ? "text-white" : "text-slate-900")}>
                  {children}
                </h2>
              ),
              h3: ({ children }) => (
                <h3 className={cn("text-lg font-semibold mt-4 mb-2", isDark ? "text-white" : "text-slate-900")}>
                  {children}
                </h3>
              ),
              h4: ({ children }) => (
                <h4 className={cn("text-base font-semibold mt-4 mb-1", isDark ? "text-white" : "text-slate-900")}>
                  {children}
                </h4>
              ),
              p: ({ children }) => (
                <p className="my-3 leading-relaxed">{children}</p>
              ),
              a: ({ href, children }) => (
                <a
                  href={href}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="text-blue-500 hover:underline"
                >
                  {children}
                </a>
              ),
              ul: ({ children }) => (
                <ul className="list-disc pl-6 my-3 space-y-1">{children}</ul>
              ),
              ol: ({ children }) => (
                <ol className="list-decimal pl-6 my-3 space-y-1">{children}</ol>
              ),
              li: ({ children }) => <li className="leading-relaxed">{children}</li>,
              blockquote: ({ children }) => (
                <blockquote
                  className={cn(
                    "border-l-4 pl-4 my-3 italic",
                    isDark ? "border-white/[0.04] text-zinc-400" : "border-slate-300 text-zinc-500"
                  )}
                >
                  {children}
                </blockquote>
              ),
              hr: () => (
                <hr className={cn("my-6 border-0 border-t", isDark ? "border-white/[0.04]" : "border-slate-200")} />
              ),
              img: ({ src, alt }) => (
                <img src={src} alt={alt || ""} className="max-w-full rounded-lg my-3" />
              ),
              code: ({ className, children, ...props }) => {
                const isBlock = /language-/.test(className || "");
                if (isBlock) {
                  return (
                    <code
                      className={cn("font-mono text-[0.9em]", isDark ? "text-blue-300" : "text-blue-700")}
                      {...props}
                    >
                      {children}
                    </code>
                  );
                }
                return (
                  <code
                    className={cn(
                      "px-1.5 py-0.5 rounded font-mono text-[0.85em]",
                      isDark ? "bg-[#1A1A1A] text-pink-300" : "bg-slate-100 text-pink-600"
                    )}
                    {...props}
                  >
                    {children}
                  </code>
                );
              },
              pre: ({ children }) => (
                <pre
                  className={cn(
                    "p-4 rounded-lg overflow-x-auto my-3 font-mono text-[0.85em] leading-relaxed",
                    isDark ? "bg-[#0A0A0A] border border-white/[0.04]" : "bg-slate-100 border border-slate-200"
                  )}
                >
                  {children}
                </pre>
              ),
              table: ({ children }) => (
                <div className="overflow-x-auto my-3">
                  <table className="w-full border-collapse text-sm">{children}</table>
                </div>
              ),
              thead: ({ children }) => (
                <thead className={cn(isDark ? "bg-[#1A1A1A]" : "bg-slate-100")}>{children}</thead>
              ),
              th: ({ children }) => (
                <th
                  className={cn(
                    "px-3 py-2 text-left font-semibold border",
                    isDark ? "text-white border-white/[0.04]" : "text-slate-900 border-slate-300"
                  )}
                >
                  {children}
                </th>
              ),
              td: ({ children }) => (
                <td className={cn("px-3 py-1.5 border", isDark ? "border-white/[0.04]" : "border-slate-300")}>
                  {children}
                </td>
              ),
            }}
          >
            {content}
          </ReactMarkdown>
        </div>
      ) : (
        <pre className={cn("max-w-3xl mx-auto px-6 py-6 font-mono text-sm whitespace-pre-wrap break-words leading-relaxed", isDark ? "text-zinc-200" : "text-zinc-800")}>
          {content}
        </pre>
      )}
    </div>
  );
}
