import { Folder, Home } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";

interface Notebook {
  id: string;
  name: string;
  color: string;
  parentId?: string | null;
  children?: Notebook[];
}

interface MoveNoteDialogProps {
  open: boolean;
  noteTitle: string;
  notebooks: Notebook[];
  activeNotebookId: string | null;
  currentNotebookId: string | null;
  onMove: (notebookId: string | null) => void;
  onCancel: () => void;
}

function NotebookTree({ nodes, depth = 0, activeId, currentId, isDark, onSelect }: { nodes: Notebook[]; depth?: number; activeId: string | null; currentId: string | null; isDark: boolean; onSelect: (id: string | null) => void }) {
  return (
    <>
      {nodes.map((nb) => (
        <div key={nb.id} style={{ marginLeft: depth * 12 }}>
          <button
            onClick={() => onSelect(nb.id)}
            className={cn(
              "w-full text-left px-3 py-2 rounded-xl text-sm flex items-center gap-2 border",
              currentId === nb.id
                ? "bg-blue-600 border-blue-500 text-white"
                : activeId === nb.id
                  ? isDark
                    ? "bg-blue-500/20 border-blue-500/50 text-blue-300"
                    : "bg-blue-50 border-blue-300 text-blue-700"
                  : isDark
                    ? "bg-white/5 border-white/[0.04] hover:bg-white/10 text-white"
                    : "bg-white border-slate-200 hover:bg-slate-50 text-slate-900"
            )}
          >
            <span className="w-2 h-2 rounded-full shrink-0" style={{ background: nb.color }} />
            <span className="truncate">{nb.name}</span>
            {currentId === nb.id && (
              <span
                className={cn(
                  "ml-auto text-[10px] px-1.5 py-0.5 rounded",
                  isDark ? "bg-white/20" : "bg-white/25"
                )}
              >
                saat ini
              </span>
            )}
          </button>
          {nb.children && nb.children.length > 0 && <div className="mt-1"><NotebookTree nodes={nb.children} depth={depth + 1} activeId={activeId} currentId={currentId} isDark={isDark} onSelect={onSelect} /></div>}
        </div>
      ))}
    </>
  );
}

export function MoveNoteDialog({ open, noteTitle, notebooks, activeNotebookId, currentNotebookId, onMove, onCancel }: MoveNoteDialogProps) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  if (!open) return null;

  const buildTree = (list: Notebook[]): Notebook[] => {
    const map = new Map<string, Notebook & { children: Notebook[] }>();
    list.forEach((nb) => map.set(nb.id, { ...nb, children: [] }));
    const roots: Notebook[] = [];
    list.forEach((nb) => {
      const node = map.get(nb.id)!;
      if (nb.parentId && map.has(nb.parentId)) map.get(nb.parentId)!.children.push(node);
      else roots.push(node);
    });
    return roots;
  };

  const tree = buildTree(notebooks as any);

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
      <div
        className={cn(
          "absolute inset-0 backdrop-blur-md",
          isDark ? "bg-[#0A0A0A]/60" : "bg-black/40"
        )}
        onClick={onCancel}
      />
      <div
        className={cn(
          "relative w-full max-w-md rounded-2xl border backdrop-blur-xl shadow-2xl flex flex-col max-h-[80vh]",
          isDark
            ? "bg-[#1A1A1A]/90 border-white/[0.04]/50"
            : "bg-white border-slate-200"
        )}
      >
        <div
          className={cn(
            "p-5 border-b",
            isDark ? "border-white/[0.04]" : "border-slate-200"
          )}
        >
          <h3
            className={cn(
              "font-semibold flex items-center gap-2",
              isDark ? "text-white" : "text-slate-900"
            )}
          >
            <Folder className="w-4 h-4" /> Pindah note
          </h3>
          <p
            className={cn(
              "text-sm mt-1 truncate",
              isDark ? "text-zinc-400" : "text-zinc-500"
            )}
          >
            “{noteTitle}”
          </p>
        </div>
        <div className="p-4 overflow-y-auto space-y-3 flex-1 min-h-0 scrollbar-thin pr-1">
          <button
            onClick={() => onMove(null)}
            className={cn(
              "w-full text-left px-3 py-3 rounded-xl text-sm flex items-center gap-2 border",
              currentNotebookId === null
                ? "bg-blue-600 border-blue-500 text-white"
                : isDark
                  ? "bg-white/5 border-white/[0.04] hover:bg-white/10 text-white"
                  : "bg-white border-slate-200 hover:bg-slate-50 text-slate-900"
            )}
          >
            <Home className="w-4 h-4" /> All Notes
            {currentNotebookId === null && (
              <span
                className={cn(
                  "ml-auto text-[10px] px-1.5 py-0.5 rounded",
                  isDark ? "bg-white/20" : "bg-white/25"
                )}
              >
                saat ini
              </span>
            )}
          </button>
          <div className="pt-2">
            <p
              className={cn(
                "text-xs mb-2 px-1",
                isDark ? "text-zinc-400" : "text-zinc-500"
              )}
            >
              Pilih notebook tujuan:
            </p>
            {tree.length === 0 ? (
              <p className="text-xs text-zinc-500 px-1">Belum ada notebook</p>
            ) : (
              <NotebookTree nodes={tree} activeId={activeNotebookId} currentId={currentNotebookId} isDark={isDark} onSelect={onMove} />
            )}
          </div>
        </div>
        <div
          className={cn(
            "p-4 border-t flex justify-end",
            isDark ? "border-white/[0.04]" : "border-slate-200"
          )}
        >
          <button
            onClick={onCancel}
            className={cn(
              "px-4 py-2 text-sm rounded-xl border transition-colors",
              isDark
                ? "border-white/[0.04] bg-white/5 hover:bg-white/10 text-white"
                : "border-slate-300 bg-white hover:bg-slate-100 text-slate-700"
            )}
          >
            Batal
          </button>
        </div>
      </div>
    </div>
  );
}
