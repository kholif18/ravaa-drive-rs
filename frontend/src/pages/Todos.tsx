import { useEffect, useState } from "react";
import { Header } from "@/components/layout/header";
import { PromptDialog, ConfirmDialog } from "@/components/ui/confirm-dialog";
import { Plus, Trash2, Check, Flag, Calendar, Pencil, Share2 } from "lucide-react";
import { useTheme } from "@/components/providers/theme-provider";
import { useToast } from "@/components/providers/toast-provider";
import { cn } from "@/lib/utils";

interface TodoList { id: string; name: string; color: string; }
interface Todo { id: string; title: string; description: string | null; isCompleted: boolean; priority: string; dueDate: string | null; listId: string | null; }

export default function TodosPage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const { toast } = useToast();
  const [lists, setLists] = useState<TodoList[]>([]);
  const [todos, setTodos] = useState<Todo[]>([]);
  const [activeList, setActiveList] = useState<string | null>(null);
  const [newTitle, setNewTitle] = useState("");
  const [priority, setPriority] = useState("MEDIUM");
  const [dueDate, setDueDate] = useState("");
  const [showNewListDialog, setShowNewListDialog] = useState(false);
  const [contextMenu, setContextMenu] = useState<{ id: string; x: number; y: number } | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editingName, setEditingName] = useState("");
  const [deleteTarget, setDeleteTarget] = useState<TodoList | null>(null);
  const [pluginBlocked, setPluginBlocked] = useState(false);

  async function load() {
    const [lRes, tRes] = await Promise.all([
      fetch(`/api/todo-lists`, { credentials: "include" }).then(r => r.json()).catch(() => ({ success: false })),
      fetch(`/api/todos${activeList ? `?listId=${activeList}` : ""}`, { credentials: "include" }).then(r => r.json()).catch(() => ({ success: false })),
    ]);
    if ((lRes as any).error && String((lRes as any).error).includes("Plugin")) { setPluginBlocked(true); return; }
    if ((tRes as any).error && String((tRes as any).error).includes("Plugin")) { setPluginBlocked(true); return; }
    if (lRes.success) setLists(lRes.data.lists);
    if (tRes.success) setTodos(tRes.data.todos);
  }
  useEffect(() => { load(); }, [activeList]);

  async function createList(name: string) {
    if (!name.trim()) return;
    await fetch("/api/todo-lists", { method: "POST", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ name: name.trim() }) });
    load();
  }
  async function renameList() {
    if (!editingId || !editingName.trim()) { setEditingId(null); return; }
    await fetch(`/api/todo-lists/${editingId}`, { method: "PATCH", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ name: editingName.trim() }) });
    setEditingId(null);
    setEditingName("");
    load();
  }
  async function deleteList() {
    if (!deleteTarget) return;
    await fetch(`/api/todo-lists/${deleteTarget.id}`, { method: "DELETE", credentials: "include" });
    if (activeList === deleteTarget.id) setActiveList(null);
    setDeleteTarget(null);
    load();
  }
  async function createTodo() {
    if (!newTitle.trim()) return;
    await fetch("/api/todos", { method: "POST", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ title: newTitle, priority, dueDate: dueDate || null, listId: activeList }) });
    setNewTitle(""); setPriority("MEDIUM"); setDueDate(""); load();
  }
  async function toggle(todo: Todo) {
    await fetch(`/api/todos/${todo.id}`, { method: "PATCH", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ isCompleted: !todo.isCompleted }) });
    load();
  }
  async function del(id: string) {
    await fetch(`/api/todos/${id}`, { method: "DELETE", credentials: "include" });
    load();
  }

  const priorityColor: any = { HIGH: "text-red-400", MEDIUM: "text-yellow-400", LOW: "text-green-400" };
  const [user, setUser] = useState<any>(null);
  const [search, setSearch] = useState("");
  useEffect(() => {
    fetch("/api/auth/me", { credentials: "include" }).then(r=>r.json()).then(d=>{ if(d.success) setUser(d.data.user); }).catch(()=>{});
  }, []);
  const filteredTodos = todos.filter(t => !search || t.title.toLowerCase().includes(search.toLowerCase()) || (t.description && t.description.toLowerCase().includes(search.toLowerCase())));

  if (pluginBlocked) {
    return (
      <div className={cn("h-screen flex flex-col", isDark ? "bg-[#0A0A0A] text-white" : "bg-[#f8fafc] text-slate-900")}>
        <Header title="Tasks" user={user} showActions={false} />
        <div className="flex-1 flex flex-col items-center justify-center p-8 text-center">
          <div className="w-16 h-16 rounded-2xl bg-amber-500/10 border border-amber-500/20 flex items-center justify-center mb-4"><span className="text-2xl">🔒</span></div>
          <h2 className={cn("text-lg font-semibold", isDark ? "text-white" : "text-slate-900")}>Tasks tidak aktif</h2>
          <p className={cn("text-sm mt-2 max-w-sm", isDark ? "text-zinc-400" : "text-slate-600")}>Fitur Tasks tidak aktif untuk akunmu. Hubungi admin untuk mengaktifkan.</p>
          <button onClick={() => location.href = "/drive"} className="mt-4 px-4 py-2 text-sm bg-blue-600 hover:bg-blue-700 text-white rounded-lg">Kembali ke Drive</button>
        </div>
      </div>
    );
  }

  return (
    <div className={cn("h-screen flex flex-col", isDark ? "bg-[#0A0A0A] text-white" : "bg-[#f8fafc] text-slate-900")}>
      <Header title={`Tasks — ${todos.length} tasks`} user={user} customSearchValue={search} onCustomSearchChange={setSearch} customSearchPlaceholder="Search tasks…" showActions={false} />
      <div className="flex flex-1 overflow-hidden">
        <div className={cn("w-60 border-r p-3 flex flex-col", isDark ? "border-white/[0.04] bg-[#141414]" : "border-slate-200 bg-white")}>
          <button onClick={() => setActiveList(null)} className={cn("w-full text-left px-3 py-2 rounded-xl text-sm", !activeList ? (isDark ? "bg-blue-500/20 text-blue-400 ring-1 ring-blue-500/20" : "bg-blue-50 text-blue-600 ring-1 ring-blue-200") : (isDark ? "hover:bg-[#1A1A1A]" : "hover:bg-slate-100"))}>All Tasks</button>
          <div className="mt-3 space-y-1 flex-1 overflow-auto">
            {lists.map(l => (
              editingId === l.id ? (
                <div key={l.id} className={cn("flex items-center gap-1.5 px-2 py-1.5 rounded-xl border border-blue-500/50", isDark ? "bg-[#1A1A1A]" : "bg-white border-blue-300")}>
                  <span className="w-2 h-2 rounded-full shrink-0" style={{ background: l.color }} />
                  <input
                    autoFocus
                    value={editingName}
                    onChange={(e) => setEditingName(e.target.value)}
                    onKeyDown={(e) => { if (e.key === "Enter") renameList(); if (e.key === "Escape") setEditingId(null); }}
                    onBlur={renameList}
                    className={cn("flex-1 bg-transparent text-sm focus:outline-none placeholder-zinc-500", isDark ? "text-white" : "text-slate-900")}
                    placeholder="Nama list"
                  />
                  <button onClick={renameList} className={cn("p-1 rounded", isDark ? "hover:bg-white/10 text-green-400" : "hover:bg-slate-100 text-green-600")}><Check className="w-3.5 h-3.5" /></button>
                  <button onClick={() => setEditingId(null)} className={cn("p-1 rounded", isDark ? "hover:bg-white/10 text-zinc-400" : "hover:bg-slate-100 text-zinc-500")}><span className="text-xs">×</span></button>
                </div>
              ) : (
                <button
                  key={l.id}
                  onClick={() => setActiveList(l.id)}
                  onContextMenu={(e) => { e.preventDefault(); setContextMenu({ id: l.id, x: e.clientX, y: e.clientY }); }}
                  onDoubleClick={() => { setEditingId(l.id); setEditingName(l.name); }}
                  className={cn("w-full text-left px-3 py-2 rounded-xl text-sm flex items-center gap-2 group", activeList === l.id ? (isDark ? "bg-blue-500/20 text-blue-400 ring-1 ring-blue-500/20" : "bg-blue-50 text-blue-600 ring-1 ring-blue-200") : (isDark ? "hover:bg-[#1A1A1A] text-zinc-300" : "hover:bg-slate-100 text-zinc-700"))}
                >
                  <span className="w-2 h-2 rounded-full" style={{ background: l.color }} /> <span className="truncate flex-1">{l.name}</span>
                  <Pencil onClick={(e) => { e.stopPropagation(); setEditingId(l.id); setEditingName(l.name); }} className={cn("w-3 h-3 opacity-0 group-hover:opacity-100 transition-opacity", isDark ? "text-zinc-300 hover:text-white" : "text-slate-500 hover:text-slate-900")} />
                </button>
              )
            ))}
          </div>
          <button onClick={() => setShowNewListDialog(true)} className={cn("mt-3 w-full py-2 text-xs rounded flex items-center justify-center gap-1", isDark ? "bg-[#1A1A1A] hover:bg-[#232323]" : "bg-slate-100 hover:bg-slate-200 text-slate-700")}><Plus className="w-3 h-3" /> New List</button>
        </div>
        <div className={cn("flex-1 flex flex-col overflow-hidden", isDark ? "bg-[#0A0A0A]" : "bg-[#f8fafc]")}>
          <div className={cn("m-3 p-3 rounded-xl border flex gap-2", isDark ? "border-white/[0.06] bg-[#141414]" : "border-slate-200 bg-white shadow-sm")}>
            <input value={newTitle} onChange={e => setNewTitle(e.target.value)} onKeyDown={e => e.key === "Enter" && createTodo()} placeholder="Task baru... (mis: Buat desain banner toko)" className={cn("flex-1 px-3 py-2 text-sm border rounded-xl focus:outline-none focus:border-blue-500 focus:ring-1 focus:ring-blue-500/30 transition-all", isDark ? "bg-[#0A0A0A] border-white/[0.06] text-white placeholder-zinc-500" : "bg-slate-50 border-slate-200 text-slate-900 placeholder-slate-400")} />
            <select value={priority} onChange={e => setPriority(e.target.value)} className={cn("px-2 py-2 text-xs border rounded-xl focus:outline-none focus:border-blue-500", isDark ? "bg-[#0A0A0A] border-white/[0.06] text-white" : "bg-slate-50 border-slate-200 text-slate-900")}>
              <option value="LOW">Low</option><option value="MEDIUM">Medium</option><option value="HIGH">High</option>
            </select>
            <input type="date" value={dueDate} onChange={e => setDueDate(e.target.value)} className={cn("px-2 py-2 text-xs border rounded-xl focus:outline-none focus:border-blue-500", isDark ? "bg-[#0A0A0A] border-white/[0.06] text-white" : "bg-slate-50 border-slate-200 text-slate-900")} />
            <button onClick={createTodo} className="px-4 py-2 text-sm bg-blue-600 rounded-xl hover:bg-blue-700 text-white font-medium transition-colors">Add</button>
          </div>
          <div className={cn("flex-1 overflow-auto p-4 space-y-2", isDark ? "bg-[#0A0A0A]" : "bg-[#f8fafc]")}>
            {filteredTodos.length === 0 ? <p className={cn("text-sm text-center py-10", isDark ? "text-zinc-500" : "text-slate-500")}>Belum ada task. Buat list baru lalu tambah task dengan prioritas & due date.</p> : filteredTodos.map(t => (
              <div key={t.id} className={cn("flex items-center gap-3 p-3 rounded-xl border", t.isCompleted ? (isDark ? "bg-[#141414] border-white/[0.03] opacity-60" : "bg-slate-100 border-slate-200 opacity-60") : (isDark ? "bg-[#141414] border-white/[0.06]" : "bg-white border-slate-200"))}>
                <button onClick={() => toggle(t)} className={cn(`w-6 h-6 rounded-full border flex items-center justify-center shrink-0 transition-colors`, t.isCompleted ? "bg-green-600 border-green-600" : isDark ? "border-white/20 hover:border-white/40 hover:bg-white/5" : "border-slate-300 hover:border-slate-400 hover:bg-slate-50")}>
                  {t.isCompleted && <Check className="w-4 h-4 text-white" />}
                </button>
                <div className="flex-1 min-w-0">
                  <p className={cn("text-sm", t.isCompleted ? "line-through text-zinc-500" : isDark ? "text-white" : "text-slate-900")}>{t.title}</p>
                  {t.description && <p className={cn("text-xs truncate", isDark ? "text-zinc-300" : "text-slate-500")}>{t.description}</p>}
                  <div className="flex items-center gap-2 mt-1">
                    <span className={`text-xs flex items-center gap-1 ${priorityColor[t.priority]}`}><Flag className="w-3 h-3" /> {t.priority}</span>
                    {t.dueDate && <span className={cn("text-xs flex items-center gap-1", isDark ? "text-zinc-400" : "text-slate-500")}><Calendar className="w-3 h-3" /> {new Date(t.dueDate).toLocaleDateString()}</span>}
                  </div>
                </div>
                <button onClick={() => del(t.id)} className={cn("p-1.5 transition-colors", isDark ? "text-zinc-400 hover:text-red-400" : "text-slate-500 hover:text-red-600")}><Trash2 className="w-4 h-4" /></button>
              </div>
            ))}
          </div>
        </div>
      </div>
      <PromptDialog
        open={showNewListDialog}
        title="New List"
        placeholder="Nama list (mis: Belanja, Kerja)"
        confirmText="Buat"
        cancelText="Batal"
        onSubmit={(v) => { setShowNewListDialog(false); createList(v); }}
        onCancel={() => setShowNewListDialog(false)}
      />
      <ConfirmDialog
        open={!!deleteTarget}
        title="Hapus list ini?"
        description={`"${deleteTarget?.name}" dan semua task di dalamnya akan dihapus. Tidak bisa dibatalkan.`}
        confirmText="Hapus"
        cancelText="Batal"
        variant="danger"
        onConfirm={deleteList}
        onCancel={() => setDeleteTarget(null)}
      />
      {contextMenu && (
        <>
          <div className="fixed inset-0 z-40" onClick={() => setContextMenu(null)} />
          <div
            className={cn("fixed z-50 min-w-[160px] rounded-xl border shadow-xl py-1", isDark ? "bg-[#1A1A1A] border-white/[0.06]" : "bg-white border-slate-200")}
            style={{ left: contextMenu.x, top: contextMenu.y }}
          >
            <button
              onClick={() => { const t = lists.find(l => l.id === contextMenu.id); if (t) { setEditingId(t.id); setEditingName(t.name); } setContextMenu(null); }}
              className={cn("w-full text-left px-3 py-1.5 text-xs flex items-center gap-2", isDark ? "hover:bg-[#232323] text-zinc-300" : "hover:bg-slate-100 text-zinc-700")}
            >
              <Pencil className="w-3 h-3" /> Rename
            </button>
            <button
              onClick={() => { setContextMenu(null); toast.success("Share task list", "Fitur share untuk task list belum diaktifkan — untuk home use biasanya tidak perlu."); }}
              className={cn("w-full text-left px-3 py-1.5 text-xs flex items-center gap-2", isDark ? "hover:bg-[#232323] text-zinc-300" : "hover:bg-slate-100 text-zinc-700")}
            >
              <Share2 className="w-3 h-3" /> Share
            </button>
            <div className={cn("h-px my-1", isDark ? "bg-white/[0.04]" : "bg-slate-200")} />
            <button
              onClick={() => { const t = lists.find(l => l.id === contextMenu.id); if (t) setDeleteTarget(t); setContextMenu(null); }}
              className={cn("w-full text-left px-3 py-1.5 text-xs flex items-center gap-2", isDark ? "hover:bg-red-900/30 text-red-400" : "hover:bg-red-50 text-red-500")}
            >
              <Trash2 className="w-3 h-3" /> Delete
            </button>
          </div>
        </>
      )}
    </div>
  );
}
