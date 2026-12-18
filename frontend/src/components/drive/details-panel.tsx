import { useState, useEffect } from "react";
import { X, File, Calendar, HardDrive, Tag, Cloud, History, MessageCircle, Send, Trash2 } from "lucide-react";
import { formatFileSize, formatDate, isImageFile, isVideoFile } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { cn } from "@/lib/utils";
import { KoraFileIcon } from "./kora-icon";
import { VersionsDialog } from "./versions-dialog";

interface FileInfo {
  id: string;
  name: string;
  mimeType: string;
  fileSize: bigint;
  isStarred: boolean;
  createdAt: string;
  updatedAt: string;
  folderId: string | null;
  ownerId: string;
  _count?: { shares: number };
}

interface DetailsPanelProps {
  file: FileInfo;
  onClose: () => void;
}

function getFileType(mimeType: string, name: string): string {
  if (isImageFile(name)) return "Image";
  if (isVideoFile(name)) return "Video";
  if (mimeType.startsWith("audio/")) return "Audio";
  if (mimeType.includes("pdf")) return "PDF Document";
  if (mimeType.includes("zip") || mimeType.includes("rar") || mimeType.includes("7z"))
    return "Archive";
  if (mimeType.includes("text/")) return "Text File";
  if (mimeType.includes("json")) return "JSON File";
  if (mimeType.includes("javascript")) return "JavaScript File";
  return "File";
}

export function DetailsPanel({ file, onClose }: DetailsPanelProps) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const [closing, setClosing] = useState(false);
  const [showVersions, setShowVersions] = useState(false);
  const [tags, setTags] = useState<any[]>([]);
  const [newTag, setNewTag] = useState("");
  const [comments, setComments] = useState<any[]>([]);
  const [newComment, setNewComment] = useState("");

  const close = () => {
    setClosing(true);
    window.setTimeout(onClose, 300);
  };



  useEffect(() => {
    fetch(`/api/files/${file.id}/tags`, { credentials: "include" }).then(r=>r.json()).then(d=>{ if(d.success) setTags(d.data.tags); }).catch(()=>{});
    fetch(`/api/files/${file.id}/comments`, { credentials: "include" }).then(r=>r.json()).then(d=>{ if(d.success) setComments(d.data.comments); }).catch(()=>{});
  }, [file.id]);

  const handleAddTag = async () => {
    if (!newTag.trim()) return;
    const res = await fetch(`/api/files/${file.id}/tags`, { method: "POST", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ name: newTag.trim() }) });
    const data = await res.json();
    if (data.success) { setTags([...tags, data.data.tag]); setNewTag(""); }
  };
  const handleDeleteTag = async (tag: any) => {
    await fetch(`/api/files/${file.id}/tags?tagId=${tag.id}`, { method: "DELETE", credentials: "include" });
    setTags(tags.filter(t => t.id !== tag.id));
  };
  const handleAddComment = async () => {
    if (!newComment.trim()) return;
    const res = await fetch(`/api/files/${file.id}/comments`, { method: "POST", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ content: newComment.trim() }) });
    const data = await res.json();
    if (data.success) { setComments([data.data.comment, ...comments]); setNewComment(""); }
  };
  const handleDeleteComment = async (id: string) => {
    await fetch(`/api/files/${file.id}/comments/${id}`, { method: "DELETE", credentials: "include" });
    setComments(comments.filter(c => c.id !== id));
  };

  return (
    <div className="fixed inset-0 z-50 flex justify-end" onClick={close} data-modal-overlay="true">
      <div className={cn(
        "absolute inset-0 bg-black/30",
        closing ? "animate-fade-out" : "animate-fade-in"
      )} />
      <div
        className={cn(
          "relative w-72 h-full flex flex-col shadow-2xl border-l",
          closing ? "animate-slide-out" : "animate-slide-in",
          isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200"
        )}
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div
          className={cn(
            "flex items-center justify-between px-4 py-3 border-b",
            isDark ? "border-white/[0.04]/50" : "border-slate-200"
          )}
        >
          <h3 className={cn("text-sm font-semibold", isDark ? "text-white" : "text-slate-900")}>Details</h3>
          <button
            onClick={close}
            className={cn(
              "p-1 rounded-lg transition-colors",
              isDark ? "text-zinc-400 hover:text-slate-900 hover:bg-[#1A1A1A]" : "text-zinc-400 hover:text-slate-900 hover:bg-slate-100"
            )}
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Content */}
        <div className="flex-1 overflow-y-auto p-4">
          {/* Preview */}
          <div className="flex justify-center mb-6">
            {isImageFile(file.name) ? (
              <img
                src={`/api/files/${file.id}/raw`}
                alt={file.name}
                className="w-40 h-40 object-cover rounded-lg"
              />
            ) : (
              <div className={cn("w-40 h-40 rounded-lg flex items-center justify-center", isDark ? "bg-[#1A1A1A]" : "bg-slate-100")}>
                <KoraFileIcon name={file.name} mimeType={file.mimeType} className="w-10 h-10" />
              </div>
            )}
          </div>

          {/* File Name */}
          <div className="mb-6">
            <p className={cn("text-sm font-medium break-words", isDark ? "text-white" : "text-slate-900")}>{file.name}</p>
            <p className={cn("text-xs mt-1", isDark ? "text-zinc-400" : "text-slate-500")}>{getFileType(file.mimeType, file.name)}</p>
          </div>

          {/* Info List */}
          <div className="space-y-4">
            <div className="flex items-start gap-3">
              <HardDrive className={cn("w-4 h-4 mt-0.5 shrink-0", isDark ? "text-zinc-400" : "text-zinc-500")} />
              <div>
                <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-slate-500")}>Size</p>
                <p className={cn("text-sm", isDark ? "text-white" : "text-slate-900")}>{formatFileSize(Number(file.fileSize))}</p>
              </div>
            </div>

            <div className="flex items-start gap-3">
              <Calendar className={cn("w-4 h-4 mt-0.5 shrink-0", isDark ? "text-zinc-400" : "text-zinc-500")} />
              <div>
                <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-slate-500")}>Created</p>
                <p className={cn("text-sm", isDark ? "text-white" : "text-slate-900")}>{formatDate(file.createdAt)}</p>
              </div>
            </div>

            <div className="flex items-start gap-3">
              <Calendar className={cn("w-4 h-4 mt-0.5 shrink-0", isDark ? "text-zinc-400" : "text-zinc-500")} />
              <div>
                <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-slate-500")}>Modified</p>
                <p className={cn("text-sm", isDark ? "text-white" : "text-slate-900")}>{formatDate(file.updatedAt)}</p>
              </div>
            </div>

            <div className="flex items-start gap-3">
              <Tag className={cn("w-4 h-4 mt-0.5 shrink-0", isDark ? "text-zinc-400" : "text-zinc-500")} />
              <div>
                <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-slate-500")}>MIME Type</p>
                <p className={cn("text-sm", isDark ? "text-white" : "text-slate-900")}>{file.mimeType}</p>
              </div>
            </div>

            <div className="flex items-start gap-3">
              <Cloud
                className={cn(
                  "w-4 h-4 mt-0.5 shrink-0",
                  (file._count?.shares ?? 0) > 0 ? "text-blue-400" : isDark ? "text-zinc-400" : "text-zinc-500"
                )}
              />
              <div>
                <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-slate-500")}>Sharing</p>
                <p
                  className={cn(
                    "text-sm",
                    (file._count?.shares ?? 0) > 0 ? "text-blue-400" : isDark ? "text-white" : "text-slate-900"
                  )}
                >
                  {(file._count?.shares ?? 0) > 0 ? "Shared" : "Not shared"}
                </p>
              </div>
            </div>

            <div className="flex items-start gap-3">
              <File className={cn("w-4 h-4 mt-0.5 shrink-0", isDark ? "text-zinc-400" : "text-zinc-500")} />
              <div>
                <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-slate-500")}>File ID</p>
                <p className={cn("text-xs font-mono break-all", isDark ? "text-zinc-400" : "text-zinc-500")}>{file.id}</p>
              </div>
            </div>
          </div>

          {/* Version history */}
          <button
            onClick={() => setShowVersions(true)}
            className={cn(
              "w-full flex items-center gap-2 px-3 py-2 rounded-lg text-sm transition-colors mt-6",
              isDark
                ? "text-blue-400 hover:bg-[#1A1A1A]"
                : "text-blue-600 hover:bg-slate-100"
            )}
          >
            <History className="w-4 h-4" />
            Version history
          </button>

          {/* Tags */}
          <div className="mt-6">
            <p className={cn("text-xs font-medium mb-2 flex items-center gap-1.5", isDark ? "text-zinc-300" : "text-zinc-600")}><Tag className="w-3.5 h-3.5" /> Tags</p>
            <div className="flex flex-wrap gap-1.5 mb-2">
              {tags.map((t:any) => (
                <span key={t.id} className={cn("text-xs px-2 py-1 rounded-full border flex items-center gap-1", isDark ? "bg-blue-500/20 text-blue-300 border-blue-500/20" : "bg-blue-50 text-blue-700 border-blue-200")}>
                  {t.name} <button onClick={()=>handleDeleteTag(t)} className={cn(isDark ? "hover:text-white" : "hover:text-blue-900")}>×</button>
                </span>
              ))}
              {tags.length===0 && <span className="text-xs text-zinc-500">No tags</span>}
            </div>
            <div className="flex gap-1.5">
              <input value={newTag} onChange={e=>setNewTag(e.target.value)} onKeyDown={e=>e.key==="Enter"&&handleAddTag()} placeholder="Add tag…" className={cn("flex-1 px-2.5 py-1.5 rounded-lg text-xs border", isDark ? "bg-[#1A1A1A] border-white/[0.04] text-white placeholder-zinc-500 focus:border-blue-500" : "bg-white border-slate-200 text-slate-700 placeholder-zinc-400")} />
              <button onClick={handleAddTag} className="px-3 py-1.5 text-xs bg-blue-600 hover:bg-blue-700 text-white rounded-lg">Add</button>
            </div>
          </div>

          {/* Comments */}
          <div className="mt-6">
            <p className={cn("text-xs font-medium mb-2 flex items-center gap-1.5", isDark ? "text-zinc-300" : "text-zinc-600")}><MessageCircle className="w-3.5 h-3.5" /> Comments</p>
            <div className="flex gap-1.5 mb-3">
              <input value={newComment} onChange={e=>setNewComment(e.target.value)} onKeyDown={e=>e.key==="Enter"&&handleAddComment()} placeholder="Add a comment…" className={cn("flex-1 px-2.5 py-1.5 rounded-lg text-xs border", isDark ? "bg-[#1A1A1A] border-white/[0.04] text-white placeholder-zinc-500 focus:border-blue-500" : "bg-white border-slate-200 text-slate-700")} />
              <button onClick={handleAddComment} className="p-1.5 bg-blue-600 hover:bg-blue-700 text-white rounded-lg"><Send className="w-3.5 h-3.5" /></button>
            </div>
            <div className="space-y-2 max-h-40 overflow-auto">
              {comments.map((c:any)=>(
                <div key={c.id} className={cn("p-2.5 rounded-lg border", isDark ? "bg-[#1A1A1A] border-white/[0.04]" : "bg-slate-50 border-slate-200")}>
                  <div className="flex items-center justify-between">
                    <span className="text-xs font-medium text-blue-400">{c.user?.fullName || c.user?.email || "Unknown"}</span>
                    <button onClick={()=>handleDeleteComment(c.id)} className="p-1 text-zinc-500 hover:text-red-400"><Trash2 className="w-3 h-3" /></button>
                  </div>
                  <p className={cn("text-xs mt-1", isDark ? "text-zinc-300" : "text-slate-600")}>{c.content}</p>
                  <p className="text-[10px] text-zinc-500 mt-1">{formatDate(c.createdAt)}</p>
                </div>
              ))}
              {comments.length===0 && <p className="text-xs text-zinc-500">No comments yet</p>}
            </div>
          </div>
        </div>
      </div>

      {showVersions && (
        <VersionsDialog
          fileId={file.id}
          fileName={file.name}
          onClose={() => setShowVersions(false)}
        />
      )}
    </div>
  );
}
