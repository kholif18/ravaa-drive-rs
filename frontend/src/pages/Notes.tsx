import { useEffect, useState, useMemo } from "react";
import { Plus, BookOpen, StickyNote, Pin, Trash2, Share2, Bold, Italic, Heading1, List, ListOrdered, Code, Eye, Edit3, Tag, Star, Image as ImageIcon, FolderInput, ArrowRight, ArrowLeft, ChevronRight, PanelLeft, ChevronDown } from "lucide-react";
import { Header } from "@/components/layout/header";
import { MoveNoteDialog } from "@/components/ui/move-note-dialog";
import { ShareDialog } from "@/components/notes/share-note-dialog";
import { ConfirmDialog, PromptDialog } from "@/components/ui/confirm-dialog";
import { useTheme } from "@/components/providers/theme-provider";
import { useToast } from "@/components/providers/toast-provider";
import { cn } from "@/lib/utils";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import rehypeRaw from "rehype-raw";
import rehypeSanitize, { defaultSchema } from "rehype-sanitize";

export default function NotesPage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const { toast } = useToast();
  const toolBtn = cn("px-2 py-1 text-xs rounded-lg border transition-colors", isDark ? "bg-[#1A1A1A] border-transparent text-zinc-300 hover:bg-[#232323] hover:text-white" : "bg-white border-slate-200 text-slate-700 hover:bg-slate-100 hover:text-slate-900");
  const toolBtnFlex = cn(toolBtn, "flex items-center gap-1");
  const toolIconBtn = cn("p-1.5 rounded-lg border transition-colors flex items-center justify-center disabled:opacity-30", isDark ? "bg-[#1A1A1A] border-transparent text-zinc-300 hover:bg-[#232323] hover:text-white" : "bg-white border-slate-200 text-slate-700 hover:bg-slate-100 hover:text-slate-900");
  const [notes, setNotes] = useState<any[]>([]);
  const [notebooks, setNotebooks] = useState<any[]>([]);
  const [selected, setSelected] = useState<any>(null);
  const [title, setTitle] = useState("");
  const [content, setContent] = useState("");
  const [search, setSearch] = useState("");
  const [activeNotebook, setActiveNotebook] = useState<string | null>(null);
  const [showPreview, setShowPreview] = useState(true);
  const [driveUser, setDriveUser] = useState<any>(null);
  const [filterPinned, setFilterPinned] = useState(false);
  const [showTrash, setShowTrash] = useState(false);
  const [tagsInput, setTagsInput] = useState("");
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [sortBy, setSortBy] = useState<"updated" | "created" | "titleAsc" | "titleDesc">("updated");
  const [noteCounts, setNoteCounts] = useState<Record<string, number>>({});
  const [showColorPicker, setShowColorPicker] = useState(false);
  const [selectedColor, setSelectedColor] = useState("#ef4444");
  const sanitizeSchema = {
    ...defaultSchema,
    attributes: {
      ...defaultSchema.attributes,
      span: [...(defaultSchema.attributes?.span || []), ["style", /^color:\s*#[0-9a-fA-F]{3}([0-9a-fA-F]{3})?\s*$/]],
      sup: [],
      sub: [],
      code: [...(defaultSchema.attributes?.code || []), ["className", /^language-.*$/]],
    },
    tagNames: [...(defaultSchema.tagNames || []), "sup", "sub", "span"],
  } as any;
  const historyMapRef = useState(() => new Map<string, { stack: string[]; index: number; isUndoRedo?: boolean }>())[0] as Map<string, { stack: string[]; index: number; isUndoRedo?: boolean }>;
  const [, setHistoryVersion] = useState(0);
  const getHistory = (noteId: string) => {
    if (!historyMapRef.has(noteId)) {
      const note = notes.find((n:any) => n.id === noteId);
      const initial = note ? note.content : "";
      historyMapRef.set(noteId, { stack: [initial], index: 0 });
    }
    return historyMapRef.get(noteId)!;
  };
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [confirmNotebookDelete, setConfirmNotebookDelete] = useState<string | null>(null);
  const [showNewNotebookPrompt, setShowNewNotebookPrompt] = useState(false);
  const [editingNotebook, setEditingNotebook] = useState<string | null>(null);
  const [editingName, setEditingName] = useState("");
  const [newNotebookParent, setNewNotebookParent] = useState<string | null>(null);
  const [moveNote, setMoveNote] = useState<any>(null);
  const [shareNote, setShareNote] = useState<any>(null);
  const [dragOverNotebook, setDragOverNotebook] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [contextMenu, setContextMenu] = useState<{ id: string; x: number; y: number } | null>(null);
  const [noteContextMenu, setNoteContextMenu] = useState<{ id: string; x: number; y: number } | null>(null);
  const [showLinkDialog, setShowLinkDialog] = useState(false);
  const [pluginBlocked, setPluginBlocked] = useState(false);

  async function load() {
    const q = new URLSearchParams();
    if (activeNotebook) q.set("notebookId", activeNotebook);
    if (search) q.set("q", search);
    if (filterPinned) q.set("pinned", "true");
    if (showTrash) q.set("trash", "true");
    const [nRes, nbRes, countRes] = await Promise.all([
      fetch(`/api/notes?${q}`, { credentials: "include" }).then(r => r.json()).catch(() => ({ success: false, error: "fetch failed" })),
      fetch("/api/notebooks", { credentials: "include" }).then(r => r.json()).catch(() => ({ success: false })),
      fetch(`/api/notes`, { credentials: "include" }).then(r => r.json()).catch(() => ({ data: { notes: [] } })),
    ]);
    if ((nRes as any).error && String((nRes as any).error).includes("Plugin")) { setPluginBlocked(true); return; }
    if ((nbRes as any).error && String((nbRes as any).error).includes("Plugin")) { setPluginBlocked(true); return; }
    if (nRes.success) setNotes(nRes.data.notes);
    if (nbRes.success) setNotebooks(nbRes.data.notebooks || nbRes.data.lists || []);
    if (countRes.success) {
      const map: Record<string, number> = {};
      (countRes.data.notes as any[]).forEach((n: any) => {
        if (n.notebookId) map[n.notebookId] = (map[n.notebookId] || 0) + 1;
      });
      setNoteCounts(map);
    }
    
    // Auto-seed jika user pertama kali (kosong)
    if (nRes.success && nbRes.success && nRes.data.notes.length === 0 && nbRes.data.lists.length === 0) {
      await seedDefaultContent();
      // Reload after seed
      const [nRes2, nbRes2, cRes2] = await Promise.all([
        fetch(`/api/notes`, { credentials: "include" }).then(r => r.json()).catch(() => ({ data: { notes: [] } })),
        fetch("/api/notebooks", { credentials: "include" }).then(r => r.json()).catch(() => ({ data: { lists: [] } })),
        fetch(`/api/notes`, { credentials: "include" }).then(r => r.json()).catch(() => ({ data: { notes: [] } })),
      ]);
      if (nRes2.success) setNotes(nRes2.data.notes);
      if (nbRes2.success) setNotebooks(nbRes2.data.lists);
      if (cRes2.success) {
        const map: Record<string, number> = {};
        (cRes2.data.notes as any[]).forEach((n: any) => {
          if (n.notebookId) map[n.notebookId] = (map[n.notebookId] || 0) + 1;
        });
        setNoteCounts(map);
      }
    }
  }
  
  async function seedDefaultContent() {
    // Create "Ravaa Link Note" notebook
    const nbRes = await fetch("/api/notebooks", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      credentials: "include",
      body: JSON.stringify({ name: "Ravaa Link Note", color: "#3b82f6" }),
    });
    const nbData = await nbRes.json();
    if (!nbData.success) return;
    const notebookId = nbData.data.list?.id || nbData.data.notebook?.id;
    if (!notebookId) return;
    
    // Create welcome note — guideline seperti Joplin untuk user baru
    const welcomeContent = `# Ravaa Note — Panduan Memulai

Selamat datang di **Ravaa Note** — catatan Markdown untuk ekosistem Ravaa Drive. Note ini otomatis dibuat untuk user baru sebagai guideline.

## 1. Apa itu Ravaa Note?
Ravaa Note adalah **Welcome Notebook** seperti Joplin: 1 notebook berisi 1 note panduan. Notebook **Ravaa Link Note** adalah tempat awal, kamu bisa rename, hapus, atau jadikan template untuk share ke pelanggan toko via LINK.

## 2. Struktur
- **Notebook** = folder (kiri, bisa nested 2 level, drag & drop note/notebook)
- **Note** = dokumen markdown (tengah: list, kanan: editor + preview)
- **Tags** = label lintas notebook (pisah koma, mis: \`kerja, pribadi\`)

## 3. Cara Pakai Cepat
1. **Buat Notebook:** klik **New Notebook** → isi nama → Enter
2. **Buat Note:** pilih notebook → **New note** (Plus biru di header) → isi Title & Content
3. **Pindah Note:** drag note ke notebook lain, atau klik kanan → Pindah
4. **Pin/Trash:** klik kanan note → Pin (selalu di atas) / Hapus → Trash → Restore/Hapus permanen

## 4. Toolbar Editor (di atas editor)
Bold, Italic, H1-H3, List, Numbered, Task, Quote, Link, HR, Code, Table, [[Internal Link]], Image, x²/x₂, warna, indent, undo/redo.

## 5. Task List
\`\`\`
- [ ] Buat desain banner toko
- [x] Setup Ravaa Note (selesai)
- [ ] Share ke pelanggan via LINK
\`\`\`
Klik checkbox di **preview** untuk toggle selesai (auto-save).

## 6. Share (PRIVATE/FAMILY/LINK)
- **PRIVATE:** hanya owner
- **FAMILY:** butuh login Ravaa Account (email keluarga)
- **LINK:** token 43 char + password + expiry + maxViews, buka via \`/s/{token}\` tanpa login — untuk pelanggan toko

## 7. Tips
- **Search** di header tengah: cari title/content/tags
- **Sort:** Updated, Created, Title A-Z/Z-A (pin selalu di atas)
- **Undo/Redo:** Ctrl+Z / Ctrl+Y, Enter auto-continue list/task
- **Internal Link:** ketik \`[[Nama Note]]\` → klik di preview untuk lompat

---
Hapus note ini setelah paham, atau duplikat sebagai template. Selamat mencatat!
`;

    await fetch("/api/notes", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      credentials: "include",
      body: JSON.stringify({
        title: "Ravaa Link Note",
        content: welcomeContent,
        notebookId: notebookId,
        tags: "welcome,guide",
        isPinned: true,
      }),
    });
  }
  useEffect(() => { load(); }, [activeNotebook, search, filterPinned, showTrash]);
  useEffect(() => {
    if (selected) {
      setTitle(selected.title);
      setContent(selected.content);
      setTagsInput(selected.tags || "");
      // Init history for this note if not exists
      if (!historyMapRef.has(selected.id)) {
        historyMapRef.set(selected.id, { stack: [selected.content || ""], index: 0 });
        setHistoryVersion(v => v + 1);
      }
    }
  }, [selected]);

  // Migrasi legacy "Contoh Ravaa — Ravaa Notes" -> "Ravaa Notes" / "Ravaa Link Note"
  // + auto-rename note isi "Test Hello" jadi guide
  useEffect(() => {
    if (!notes.length) return;
    const legacy = notes.find((n: any) =>
      n.title === "Contoh Ravaa — Ravaa Notes" ||
      n.title === "Contoh Ravaa" ||
      n.title.includes("Contoh Ravaa")
    );
    if (legacy) {
      const isTestHello = !legacy.content || legacy.content.trim() === "Test" || legacy.content.trim() === "Hello" || legacy.content.trim() === "Test\nHello" || legacy.content.trim() === "Test Hello";
      const targetTitle = isTestHello ? "Ravaa Link Note" : "Ravaa Notes";
      if (legacy.title !== targetTitle) {
        fetch(`/api/notes/${legacy.id}`, {
          method: "PATCH",
          headers: { "Content-Type": "application/json" },
          credentials: "include",
          body: JSON.stringify(isTestHello ? {
            title: targetTitle,
            content: `# Ravaa Link Note

Selamat datang di **Ravaa Notes** — Ravaa style notes untuk ekosistem Ravaa.

## Apa itu Ravaa Link Note?
Seperti Ravaa Welcome Notebook, note ini adalah **panduan default** yang otomatis dibuat saat akun pertama kali mengakses Ravaa Notes. Notebook **Ravaa Link Note** berisi guideline cara pakai.

## Cara Pakai Cepat

### 1. Struktur Ravaa
- **Notebook** = folder (kiri, bisa nested 2 level, drag & drop)
- **Note** = dokumen markdown (tengah)
- **Preview/Editor** = kanan (toggle preview, toolbar markdown)

### 2. Toolbar Markdown (sama kayak Ravaa)
Bold, Italic, H1-H3, List, Numbered, Task, Quote, Link, HR, Code, Table, [[Internal Link]], Image

### 3. Task List
\`\`\`
- [ ] Buat project toko
- [x] Setup Ravaa Notes (selesai)
- [ ] Share ke pelanggan via LINK
\`\`\`
Klik checkbox di **preview** untuk toggle selesai (auto striketrough + auto-save).

### 4. Share (PRIVATE/FAMILY/LINK)
- PRIVATE: hanya owner
- FAMILY: butuh login Ravaa Account
- LINK: token 43 char + password + expiry, buka via /s/{token} tanpa login

### 5. Fitur Ravaa yang diadopsi di Header
- **Search global** (header tengah) — cari title/content/tags
- **Sort** — Updated, Created, Title A-Z/Z-A (pinned selalu di atas, kayak Ravaa)
- **Sidebar collapse** — Ravaa toggle notebooks
- **Breadcrumbs** — path notebook aktif

### 6. Tips Ravaa
- Drag note ke notebook untuk pindah
- Right-click notebook/ note untuk context menu
- Pin note penting
- Gunakan tags untuk filter
- Undo/Redo (Ctrl+Z / Ctrl+Y) + auto-continue Enter untuk list

---
Hapus note ini setelah paham, atau jadikan template untuk share ke pelanggan toko via LINK.`
          } : { title: targetTitle }),
        }).then(() => load());
      } else if (isTestHello && legacy.content.trim().length < 50) {
        fetch(`/api/notes/${legacy.id}`, {
          method: "PATCH",
          headers: { "Content-Type": "application/json" },
          credentials: "include",
          body: JSON.stringify({ content: `# Ravaa Link Note

Selamat datang di **Ravaa Notes** — Ravaa style notes untuk ekosistem Ravaa.

## Apa itu Ravaa Link Note?
Seperti Ravaa Welcome Notebook, note ini adalah panduan default yang otomatis dibuat saat akun pertama kali mengakses Ravaa Notes.` }),
        }).then(() => load());
      }
    }
  }, [notes]);

  async function create() {
    const res = await fetch("/api/notes", { method: "POST", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ title: "Untitled", content: "", notebookId: activeNotebook, tags: "" }) });
    const data = await res.json();
    if (data.success) { load(); setSelected(data.data.note); }
  }
  const [saveStatus, setSaveStatus] = useState<{ type: "success" | "error"; message: string } | null>(null);

  async function save() {
    if (!selected) return;
    setSaveStatus(null);
    try {
      const res = await fetch(`/api/notes/${selected.id}`, { method: "PATCH", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ title, content, tags: tagsInput }) });
      const data = await res.json();
      if (data.success) {
        setSaveStatus({ type: "success", message: "Note saved successfully" });
        load();
      } else {
        setSaveStatus({ type: "error", message: data.error || "Failed to save note" });
      }
    } catch (e: any) {
      setSaveStatus({ type: "error", message: e.message || "Failed to save note" });
    }
    setTimeout(() => setSaveStatus(null), 3000);
  }

  function toggleTaskInPreview(lineNumber: number) {
    const lines = content.split("\n");
    const idx = lineNumber - 1; // 1-indexed to 0-indexed
    if (idx >= 0 && idx < lines.length) {
      let line = lines[idx];
      if (/^\s*(?:[-*+]|\d+\.)\s*\[ \]/i.test(line)) {
        lines[idx] = line.replace(/\[ \]/, "[x]");
      } else if (/^\s*(?:[-*+]|\d+\.)\s*\[[xX]\]/.test(line)) {
        lines[idx] = line.replace(/\[[xX]\]/, "[ ]");
      }
    }
    const newContent = lines.join("\n");
    setContent(newContent);
    if (selected) {
      setSelected((prev: any) => (prev ? { ...prev, content: newContent } : prev));
      const h = getHistory(selected.id);
      h.stack = h.stack.slice(0, h.index + 1);
      h.stack.push(newContent);
      h.index = h.stack.length - 1;
    }
    // auto save
    setTimeout(async () => {
      if (selected) {
        await fetch(`/api/notes/${selected.id}`, {
          method: "PATCH",
          headers: { "Content-Type": "application/json" },
          credentials: "include",
          body: JSON.stringify({ content: newContent }),
        });
        load();
      }
    }, 100);
  }

  async function handleImageInsert() {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "image/*,audio/*";
    input.onchange = async (e: any) => {
      const file = e.target.files?.[0];
      if (!file) return;
      const form = new FormData();
      form.append("file", file);
      if (selected?.id) form.append("noteId", selected.id);
      // Upload via notes proxy -> Drive Ravaa Notes/{noteId} biar gak campur My Drive
      try {
        const res = await fetch("/api/upload-proxy", {
          method: "POST",
          credentials: "include",
          body: form,
        });
        const data = await res.json();
        if (data.success && data.data?.file) {
          const url = `http://localhost:2713/api/files/${data.data.file.id}/raw`;
          const md = file.type.startsWith("audio/") ? `[${file.name}](${url})` : `![${file.name}](${url})`;
          insertAtCursor("\n" + md + "\n", "");
        } else {
          toast.error("Upload gagal", data.error || "unknown");
        }
      } catch (err: any) {
        toast.error("Upload error", err.message);
      }
    };
    input.click();
  }
  async function del(id: string) {
    await fetch(`/api/notes/${id}`, { method: "DELETE", credentials: "include" });
    setSelected(null); load();
  }

  async function handleMove(note: any, targetNotebookId: string | null) {
    await fetch(`/api/notes/${note.id}`, { method: "PATCH", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ notebookId: targetNotebookId }) });
    setMoveNote(null);
    // Update selected if it's the moved note
    if (selected?.id === note.id) setSelected({ ...selected, notebookId: targetNotebookId });
    load();
  }

  function handleDragStart(e: React.DragEvent, noteId: string) {
    e.dataTransfer.setData("text/plain", noteId);
    e.dataTransfer.effectAllowed = "move";
  }

  function handleNotebookDragOver(e: React.DragEvent, notebookId: string | null) {
    e.preventDefault();
    setDragOverNotebook(notebookId || "root");
  }

  function handleNotebookDrop(e: React.DragEvent, notebookId: string | null) {
    e.preventDefault();
    setDragOverNotebook(null);
    const noteId = e.dataTransfer.getData("text/plain");
    const notebookIdDrag = e.dataTransfer.getData("text/notebook");
    if (notebookIdDrag) {
      handleNotebookMove(notebookIdDrag, notebookId);
      return;
    }
    if (!noteId) return;
    const note = notes.find((n: any) => n.id === noteId);
    if (note) handleMove(note, notebookId);
  }
  async function restore(id: string) {
    await fetch(`/api/notes/${id}/restore`, { method: "POST", credentials: "include" });
    load();
  }
  async function permanentDel(id: string) {
    await fetch(`/api/notes/${id}/permanent`, { method: "DELETE", credentials: "include" });
    setSelected(null); setConfirmDelete(null); load();
  }
  async function togglePin(n: any) {
    await fetch(`/api/notes/${n.id}`, { method: "PATCH", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ isPinned: !n.isPinned }) });
    load();
  }

  function insertAtCursor(before: string, after: string = "") {
    const textarea = document.getElementById("note-content") as HTMLTextAreaElement;
    if (!textarea) return;
    const start = textarea.selectionStart;
    const end = textarea.selectionEnd;
    const selectedText = content.substring(start, end) || "text";
    const newContent = content.substring(0, start) + before + selectedText + after + content.substring(end);
    setContent(newContent);
    setTimeout(() => {
      textarea.focus();
      textarea.setSelectionRange(start + before.length, start + before.length + selectedText.length);
    }, 0);
  }

  const filtered = useMemo(() => {
    const sorted = [...notes];
    sorted.sort((a: any, b: any) => {
      // Ravaa style: updated, created, title
      if (sortBy === "updated") return new Date(b.updatedAt || b.createdAt).getTime() - new Date(a.updatedAt || a.createdAt).getTime();
      if (sortBy === "created") return new Date(b.createdAt).getTime() - new Date(a.createdAt).getTime();
      if (sortBy === "titleAsc") return (a.title || "").localeCompare(b.title || "");
      if (sortBy === "titleDesc") return (b.title || "").localeCompare(a.title || "");
      return 0;
    });
    // pinned first (Ravaa: pinned notes on top)
    sorted.sort((a: any, b: any) => (b.isPinned ? 1 : 0) - (a.isPinned ? 1 : 0));
    return sorted;
  }, [notes, sortBy]);

  // Build notebook tree
  const tree = useMemo(() => {
    const map = new Map<string, any>();
    notebooks.forEach((nb: any) => map.set(nb.id, { ...nb, children: [] }));
    const roots: any[] = [];
    notebooks.forEach((nb: any) => {
      if (nb.parentId && map.has(nb.parentId)) map.get(nb.parentId).children.push(map.get(nb.id));
      else roots.push(map.get(nb.id));
    });
    return roots;
  }, [notebooks]);

  function toggleExpand(id: string) {
    const next = new Set(expanded);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setExpanded(next);
  }

  function renderNotebook(nbs: any[], depth = 0) {
    return nbs.map((nb: any) => {
      const hasChildren = nb.children && nb.children.length > 0;
      const isExpanded = expanded.has(nb.id) || depth === 0;
      const isActive = activeNotebook === nb.id;
      return (
      <div key={nb.id} style={{ marginLeft: depth * 12 }}>
        <div
          onDragOver={(e) => handleNotebookDragOver(e, nb.id)}
          onDragLeave={() => setDragOverNotebook(null)}
          onDrop={(e) => handleNotebookDrop(e, nb.id)}
          onDragOverCapture={(e) => e.preventDefault()}
          className={cn(`rounded-xl flex items-center gap-1`, dragOverNotebook===nb.id ? "ring-2 ring-blue-500/30 bg-blue-500/10" : "")}
        >
          <button
            type="button"
            onClick={(e) => { e.stopPropagation(); if (hasChildren) toggleExpand(nb.id); }}
            className={cn(`w-4 h-4 flex items-center justify-center shrink-0 -ml-1 bg-transparent border-0 outline-none focus:outline-none focus:ring-0 focus-visible:outline-none select-none`, hasChildren ? (isDark ? "text-zinc-400 hover:text-white" : "text-slate-500 hover:text-slate-900") : "invisible")}
          >
            <ChevronRight className={`w-3.5 h-3.5 transition-transform duration-150 ${isExpanded ? "rotate-90" : ""}`} />
          </button>
          {editingNotebook === nb.id ? (
            <div className={cn("flex-1 flex items-center gap-1.5 px-2 py-1 rounded-lg border border-blue-500/50", isDark ? "bg-[#1A1A1A]" : "bg-white shadow-sm")}>
              <span className="w-2 h-2 rounded-full shrink-0" style={{ background: nb.color }} />
              <input
                autoFocus
                value={editingName}
                onChange={(e) => setEditingName(e.target.value)}
                onKeyDown={async (e) => {
                  if (e.key === "Enter") {
                    if (editingName.trim()) {
                      await fetch(`/api/notebooks/${nb.id}`, { method: "PATCH", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ name: editingName.trim() }) });
                      load();
                    }
                    setEditingNotebook(null);
                  } else if (e.key === "Escape") {
                    setEditingNotebook(null);
                  }
                }}
                onBlur={async () => {
                  if (editingName.trim() && editingName.trim() !== nb.name) {
                    await fetch(`/api/notebooks/${nb.id}`, { method: "PATCH", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ name: editingName.trim() }) });
                    load();
                  }
                  setEditingNotebook(null);
                }}
                className={cn("flex-1 bg-transparent text-sm focus:outline-none", isDark ? "text-white placeholder:text-zinc-500" : "text-slate-900 placeholder:text-slate-400")}
                placeholder="Nama notebook"
              />
              <button
                onClick={async () => {
                  if (editingName.trim()) {
                    await fetch(`/api/notebooks/${nb.id}`, { method: "PATCH", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ name: editingName.trim() }) });
                    load();
                  }
                  setEditingNotebook(null);
                }}
                className={cn("p-1 rounded", isDark ? "hover:bg-white/10 text-green-400" : "hover:bg-green-50 text-green-600")}
              >
                <svg className="w-3.5 h-3.5" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M5 13l4 4L19 7" /></svg>
              </button>
              <button onClick={() => setEditingNotebook(null)} className={cn("p-1 rounded", isDark ? "hover:bg-white/10 text-zinc-400" : "hover:bg-slate-100 text-slate-500")}>
                <span className="text-xs">×</span>
              </button>
            </div>
          ) : (
            <button
              onClick={() => { setActiveNotebook(nb.id); setShowTrash(false); setFilterPinned(false); }}
              onContextMenu={(e) => { e.preventDefault(); setContextMenu({ id: nb.id, x: e.clientX, y: e.clientY }); }}
              draggable
              onDragStart={(e) => { e.dataTransfer.setData("text/notebook", nb.id); e.stopPropagation(); }}
              className={cn(
                "flex-1 text-left rounded-xl transition-all duration-150 text-sm flex items-center gap-2.5 px-3 py-2",
                isActive && !showTrash && !filterPinned ? "bg-blue-500/20 text-blue-400 ring-1 ring-blue-500/20" : isDark ? "text-zinc-300 hover:bg-[#1A1A1A]/60 hover:text-white" : "text-slate-700 hover:bg-slate-100 hover:text-slate-900"
              )}
            >
              <span className="w-2 h-2 rounded-full shrink-0 ml-0" style={{background: nb.color}}></span>
              <span className="truncate flex-1 font-medium">{nb.name}</span>
            {(() => { const c = noteCounts[nb.id] || 0; return c > 0 ? <span className={cn("ml-auto text-[10px] px-1.5 py-0.5 rounded-full border", isDark ? "bg-white/[0.12] text-zinc-300 border-white/10" : "bg-slate-100 text-slate-600 border-slate-200")}>{c}</span> : null; })()}
              {nb.children?.length > 0 && <span className={cn("text-[10px] px-1 rounded", isDark ? "bg-[#232323] text-zinc-300" : "bg-slate-100 text-slate-600 border border-slate-200")}>{nb.children.length}</span>}
            </button>
          )}
        </div>
        {hasChildren && isExpanded && <div className={cn("mt-1 border-l ml-2 pl-1", isDark ? "border-white/[0.06]" : "border-slate-200")}>{renderNotebook(nb.children, depth+1)}</div>}
      </div>
    )});
  }

  async function handleNotebookMove(draggedId: string, targetId: string | null) {
    if (draggedId === targetId) return;
    if (targetId) {
      const target = notebooks.find((n:any)=>n.id===targetId) as any;
      if (target?.parentId) {
        const grandparent = notebooks.find((n:any)=>n.id===target.parentId);
        if (grandparent?.parentId) { toast.error("Cannot move into a sub-notebook"); return; }
      }
    }
    // Prevent moving into own descendant
    const isDescendant = (nodes: any[], target: string, dragged: string): boolean => {
      for (const n of nodes) {
        if (n.id === target) {
          // check if dragged is ancestor of target
          const find = (list: any[], id: string): any => {
            for (const it of list) {
              if (it.id === id) return it;
              const f = it.children ? find(it.children, id) : null;
              if (f) return f;
            }
            return null;
          };
          const draggedNode = find(notebooks, dragged);
          if (draggedNode) {
            const contains = (node: any, tid: string): boolean => {
              if (node.id === tid) return true;
              return node.children?.some((c: any) => contains(c, tid)) || false;
            };
            if (contains(draggedNode, target)) return true;
          }
        }
        if (n.children) if (isDescendant(n.children, target, dragged)) return true;
      }
      return false;
    };
    if (targetId && isDescendant(notebooks, targetId, draggedId)) {
      toast.error("Tidak bisa pindah ke dalam diri sendiri");
      return;
    }
    await fetch(`/api/notebooks`, { method: "PATCH", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ id: draggedId, parentId: targetId }) });
    load();
  }

  useEffect(() => {
    fetch("/api/auth/me", { credentials: "include" }).then(r=>r.json()).then(d=>{ if(d.success) setDriveUser(d.data.user); }).catch(()=>{});
  }, []);

  if (pluginBlocked) {
    return (
      <div className={cn("h-screen flex flex-col overflow-hidden", isDark ? "bg-[#0A0A0A] text-white" : "bg-white text-slate-900")}>
        <Header title="Ravaa Notes" user={driveUser} showActions={false} />
        <div className="flex-1 flex flex-col items-center justify-center p-8 text-center">
          <div className="w-16 h-16 rounded-2xl bg-amber-500/10 border border-amber-500/20 flex items-center justify-center mb-4">
            <span className="text-2xl">🔒</span>
          </div>
          <h2 className="text-lg font-semibold text-white">Notes tidak aktif</h2>
          <p className="text-sm text-zinc-400 mt-2 max-w-sm">Fitur Notes tidak aktif untuk akunmu. Hubungi admin untuk mengaktifkan.</p>
          <button onClick={() => location.href = "/drive"} className="mt-4 px-4 py-2 text-sm bg-blue-600 hover:bg-blue-700 text-white rounded-lg">Kembali ke Drive</button>
        </div>
      </div>
    );
  }

  return (
    <div className={cn("h-screen flex flex-col overflow-hidden", isDark ? "bg-[#0A0A0A] text-white" : "bg-[#f8fafc] text-slate-900")}>
      <Header
        title="Ravaa Notes"
        user={driveUser}
        customSearchValue={search}
        onCustomSearchChange={setSearch}
        customSearchPlaceholder="Search notes… (title / content / tags)"
        showActions={false}
        customRight={
          <>
            <button
              type="button"
              onClick={() => setSidebarOpen(!sidebarOpen)}
              className={cn("p-1.5 rounded hover:bg-[#1A1A1A] transition-colors md:hidden", isDark ? "text-zinc-400 hover:text-white" : "text-slate-600 hover:text-slate-900 hover:bg-slate-100")}
              title={sidebarOpen ? "Collapse notebooks" : "Expand notebooks"}
            >
              <PanelLeft className="w-4 h-4" />
            </button>
            <select
              value={sortBy}
              onChange={e=>setSortBy(e.target.value as any)}
              title="Sort notes — Ravaa style"
              className={cn("px-2 py-1.5 text-xs border rounded-lg focus:outline-none focus:border-blue-500/50", isDark ? "bg-[#141414] border-white/[0.06] text-zinc-300" : "bg-white border-slate-300 text-slate-900")}
            >
              <option value="updated">Updated ↓</option>
              <option value="created">Created ↓</option>
              <option value="titleAsc">Title A-Z</option>
              <option value="titleDesc">Title Z-A</option>
            </select>
            <button onClick={create} title="New note" className="p-1.5 bg-blue-600 rounded-lg hover:bg-blue-700 text-white"><Plus className="w-4 h-4" /></button>
          </>
        }
      />
      <div className="flex flex-1 overflow-hidden min-h-0">
      <div className={cn(`transition-all duration-200 flex flex-col h-full shrink-0 sticky top-0 ${sidebarOpen ? "w-60 p-3 border-r overflow-hidden" : "w-12 p-2 border-r overflow-hidden items-center"}`, isDark ? "glass border-white/[0.02] bg-[#0A0A0A]" : "bg-white border-slate-200")}>
        {sidebarOpen ? (
          <div className="flex items-center justify-between w-full">
            <h2 className={cn("font-semibold flex items-center gap-2", isDark ? "text-white" : "text-slate-900")}><BookOpen className="w-4 h-4" /> Notebooks</h2>
            <button
              type="button"
              onClick={() => setSidebarOpen(false)}
              className={cn("p-1.5 rounded-lg transition-colors", isDark ? "text-zinc-400 hover:text-white hover:bg-[#1A1A1A]" : "text-slate-600 hover:text-slate-900 hover:bg-slate-100")}
              title="Collapse sidebar"
            >
              <PanelLeft className="w-4 h-4" />
            </button>
          </div>
        ) : (
          <button
            type="button"
            onClick={() => setSidebarOpen(true)}
            className={cn("p-2 rounded-lg transition-colors", isDark ? "bg-[#1A1A1A] hover:bg-[#232323] text-zinc-400 hover:text-white" : "bg-slate-100 hover:bg-slate-200 text-slate-600 hover:text-slate-900")}
            title="Expand sidebar"
          >
            <PanelLeft className="w-4 h-4" />
          </button>
        )}
        {sidebarOpen ? (
          <>
            <div
              onDragOver={(e) => handleNotebookDragOver(e, null)}
              onDragLeave={() => setDragOverNotebook(null)}
              onDrop={(e) => handleNotebookDrop(e, null)}
              className={cn(`rounded-xl`, dragOverNotebook==="root" ? "ring-2 ring-blue-500/20 bg-blue-500/10" : "")}
            >
              <button onClick={() => { setActiveNotebook(null); setShowTrash(false); setFilterPinned(false); }} className={cn(`w-full text-left rounded-xl transition-all duration-150 text-sm flex items-center gap-2.5 px-3 py-2`, !activeNotebook && !showTrash && !filterPinned ? "bg-blue-500/20 text-blue-400 ring-1 ring-blue-500/20" : isDark ? "text-zinc-300 hover:bg-[#1A1A1A]/60 hover:text-white" : "text-slate-700 hover:bg-slate-100 hover:text-slate-900")}><span>All Notes</span><span className={cn("ml-auto text-[10px] px-1.5 py-0.5 rounded-full border", isDark ? "bg-white/10 text-zinc-400 border-white/10" : "bg-slate-100 text-slate-600 border-slate-200")}>{notes.length}</span></button>
            </div>
            <div className="mt-2 space-y-1 flex-1 overflow-y-auto min-h-0 pr-1">
              {tree.length===0 ? <p className={cn("text-xs", isDark ? "text-zinc-400" : "text-slate-500")}>No notebooks</p> : renderNotebook(tree)}
            </div>
            <button onClick={() => setShowNewNotebookPrompt(true)} className={cn("mt-4 w-full px-3 py-2 text-xs rounded-xl border flex items-center gap-1 justify-center transition-colors", isDark ? "bg-[#1A1A1A] border-white/[0.06] text-zinc-300 hover:bg-[#232323] hover:text-white" : "bg-white border-slate-300 text-slate-700 hover:bg-slate-50 hover:text-slate-900")}><Plus className="w-3 h-3" /> New Notebook</button>
            <div className={cn("mt-2 pt-2 border-t space-y-1", isDark ? "border-white/[0.04]" : "border-slate-200")}>
              <button onClick={() => { setFilterPinned(true); setShowTrash(false); setActiveNotebook(null); }} className={cn(`w-full text-left rounded-xl transition-all duration-150 text-sm flex items-center gap-2.5 px-3 py-2`, filterPinned && !showTrash ? "bg-amber-500/20 text-amber-400 ring-1 ring-amber-500/20" : isDark ? "text-zinc-300 hover:bg-[#1A1A1A]/60 hover:text-white" : "text-slate-700 hover:bg-slate-100 hover:text-slate-900")}><Star className="w-4 h-4" /> Pinned</button>
              <button onClick={() => { setShowTrash(true); setFilterPinned(false); }} className={cn(`w-full text-left rounded-xl transition-all duration-150 text-sm flex items-center gap-2.5 px-3 py-2`, showTrash ? "bg-red-500/20 text-red-400 ring-1 ring-red-500/20" : isDark ? "text-zinc-300 hover:bg-[#1A1A1A]/60 hover:text-white" : "text-slate-700 hover:bg-slate-100 hover:text-slate-900")}><Trash2 className="w-4 h-4" /> Trash</button>
            </div>
          </>
        ) : (
          <div className="flex-1 flex flex-col items-center gap-2 mt-4">
            <button onClick={() => { setActiveNotebook(null); setShowTrash(false); setFilterPinned(false); }} className={cn(`w-8 h-8 rounded-xl flex items-center justify-center`, !activeNotebook && !showTrash && !filterPinned ? "bg-blue-500/20 text-blue-400 ring-1 ring-blue-500/20" : isDark ? "bg-[#1A1A1A] text-zinc-400 hover:text-white" : "bg-slate-100 text-slate-600 hover:text-slate-900 hover:bg-slate-200")} title="All Notes"><BookOpen className="w-4 h-4" /></button>
            <div className={cn("w-6 h-px my-1", isDark ? "bg-white/[0.04]" : "bg-slate-200")} />
            {tree.slice(0, 6).map((nb: any) => (
              <button key={nb.id} onClick={() => { setActiveNotebook(nb.id); setShowTrash(false); setFilterPinned(false); }} className={cn(`w-8 h-8 rounded-xl flex items-center justify-center`, activeNotebook === nb.id ? "bg-blue-500/20 text-blue-400 ring-1 ring-blue-500/20" : isDark ? "bg-[#1A1A1A] text-zinc-400 hover:text-white" : "bg-slate-100 text-slate-600 hover:text-slate-900 hover:bg-slate-200")} title={nb.name}>
                <span className="w-2.5 h-2.5 rounded-full" style={{ background: nb.color }} />
              </button>
            ))}
            <button onClick={() => setShowNewNotebookPrompt(true)} className={cn("w-8 h-8 rounded-xl flex items-center justify-center", isDark ? "bg-[#1A1A1A] hover:bg-[#232323] text-zinc-400 hover:text-white" : "bg-slate-100 hover:bg-slate-200 text-slate-600 hover:text-slate-900")} title="New Notebook"><Plus className="w-4 h-4" /></button>
            <div className={cn("w-6 h-px my-1", isDark ? "bg-white/[0.04]" : "bg-slate-200")} />
            <button onClick={() => { setFilterPinned(true); setShowTrash(false); setActiveNotebook(null); }} className={cn(`w-8 h-8 rounded-xl flex items-center justify-center`, filterPinned && !showTrash ? "bg-amber-500/20 text-amber-400 ring-1 ring-amber-500/20" : isDark ? "bg-[#1A1A1A] text-zinc-400 hover:text-white" : "bg-slate-100 text-slate-600 hover:text-slate-900 hover:bg-slate-200")} title="Pinned"><Star className="w-4 h-4" /></button>
            <button onClick={() => { setShowTrash(true); setFilterPinned(false); }} className={cn(`w-8 h-8 rounded-xl flex items-center justify-center`, showTrash ? "bg-red-500/20 text-red-400 ring-1 ring-red-500/20" : isDark ? "bg-[#1A1A1A] text-zinc-400 hover:text-white" : "bg-slate-100 text-slate-600 hover:text-slate-900 hover:bg-slate-200")} title="Trash"><Trash2 className="w-4 h-4" /></button>
          </div>
        )}
      </div>

      <div className={cn("w-72 border-r flex flex-col h-full overflow-hidden shrink-0", isDark ? "border-white/[0.02] bg-[#0A0A0A]/60 backdrop-blur" : "border-slate-200 bg-white")}>
        {activeNotebook && (() => {
          const findPath = (nodes: any[], target: string, path: any[] = []): any[] | null => {
            for (const n of nodes) {
              const np = [...path, n];
              if (n.id === target) return np;
              if (n.children) {
                const r = findPath(n.children, target, np);
                if (r) return r;
              }
            }
            return null;
          };
          const path = findPath(tree, activeNotebook);
          if (!path) return null;
          return (
            <div className={cn("px-3 py-2 border-b flex items-center gap-1 text-xs overflow-auto", isDark ? "border-white/[0.02]" : "border-slate-200 bg-slate-50")}>
              <button onClick={() => setActiveNotebook(null)} className={cn("transition-colors", isDark ? "hover:text-white text-zinc-400" : "hover:text-slate-900 text-slate-500")}>All</button>
              {path.map((p: any) => (
                <span key={p.id} className="flex items-center gap-1">
                  <span className={cn(isDark ? "text-zinc-600" : "text-slate-400")}>/</span>
                  <button onClick={() => setActiveNotebook(p.id)} className={cn(p.id===activeNotebook ? "text-blue-500 font-medium" : isDark ? "text-zinc-400 hover:text-white" : "text-slate-600 hover:text-slate-900")}>{p.name}</button>
                </span>
              ))}
            </div>
          );
        })()}
        <div className="flex-1 overflow-y-auto min-h-0">
          {filtered.length===0 ? <p className={cn("p-4 text-sm", isDark ? "text-zinc-400" : "text-slate-500")}>{showTrash ? "Trash kosong" : "No notes"}</p> : filtered.map((n:any)=>(
            <div key={n.id} draggable onDragStart={(e)=>handleDragStart(e, n.id)} onClick={()=>{setSelected(n); setShowPreview(true);}} onContextMenu={(e)=>{e.preventDefault(); e.stopPropagation(); setNoteContextMenu({ id: n.id, x: e.clientX, y: e.clientY });}} className={cn(`p-2.5 border-b cursor-pointer transition-colors`, isDark ? "border-white/[0.02] hover:bg-white/5" : "border-slate-100 hover:bg-slate-50", selected?.id===n.id && (isDark ? "bg-white/10" : "bg-blue-50 border-blue-100"))}>
              <p className={cn("text-sm font-medium flex items-center gap-1", isDark ? "text-white" : "text-slate-900")}>{n.isPinned && <Pin className="w-3 h-3 text-blue-500" />}{n.title || "Untitled"}{n.tags && <span className={cn("ml-1 text-[10px] px-2 py-0.5 rounded-full border text-xs font-medium flex items-center gap-0.5", isDark ? "bg-[#232323] border-white/[0.06] text-zinc-300" : "bg-slate-100 border-slate-200 text-slate-700") }><Tag className="w-2 h-2" />{n.tags.split(",")[0]}</span>}</p>
              <div className={cn("text-xs truncate line-clamp-2 leading-tight prose prose-p:m-0 max-w-none", isDark ? "text-zinc-400 prose-invert prose-strong:text-zinc-200 prose-em:text-zinc-300 prose-code:text-zinc-200 prose-pre:text-zinc-200 prose-a:text-blue-400 prose-a:break-words prose-a:whitespace-pre-wrap prose-a:break-all" : "text-slate-500 prose-slate prose-strong:text-slate-700 prose-em:text-slate-600 prose-code:text-slate-600 prose-a:text-blue-600")}>
                <ReactMarkdown remarkPlugins={[remarkGfm]} components={{ p: ({children}) => <span>{children}</span>, strong: ({children}) => <strong>{children}</strong>, em: ({children}) => <em>{children}</em>, code: ({children}) => <code>{children}</code>, a: ({children}) => <span>{children}</span>, h1: ({children}) => <span>{children}</span>, h2: ({children}) => <span>{children}</span>, h3: ({children}) => <span>{children}</span>, ul: ({children}) => <span>{children}</span>, ol: ({children}) => <span>{children}</span>, li: ({children}) => <span>{children} </span>, blockquote: ({children}) => <span>{children}</span> }}>
                  {(n.content?.slice(0,100) || "No content").replace(/^#\s+/gm, "").replace(/\*\*(.*?)\*\*/g, "$1").replace(/\*(.*?)\*/g, "$1").replace(/`(.*?)`/g, "$1")}
                </ReactMarkdown>
              </div>
              <div className="flex gap-1 mt-1">
                {showTrash ? (
                  <>
                    <button onClick={(e)=>{e.stopPropagation(); restore(n.id);}} className="text-[10px] px-1 py-0.5 rounded bg-green-700 hover:bg-green-600 text-white">Restore</button>
                    <button onClick={(e)=>{e.stopPropagation(); setConfirmDelete(n.id);}} className="text-[10px] px-1 py-0.5 rounded bg-red-700 hover:bg-red-500/20 text-red-400 ring-1 ring-red-500/20">Delete permanently</button>
                  </>
                ) : (
                  <>
                    <button onClick={(e)=>{e.stopPropagation(); togglePin(n);}} className={cn("text-[10px] px-2 py-1 rounded-full border text-xs font-medium", isDark ? "bg-[#232323] border-white/[0.06] text-zinc-300 hover:bg-[#2a2a2a] hover:text-white" : "bg-slate-100 border-slate-200 text-slate-700 hover:bg-slate-200 hover:text-slate-900")}>{n.isPinned ? "Unpin" : "Pin"}</button>
                    <button onClick={(e)=>{e.stopPropagation(); del(n.id);}} className={cn("text-[10px] px-2 py-1 rounded-full border text-xs font-medium", isDark ? "bg-red-900/20 border-red-500/20 text-red-300 hover:bg-red-900/30" : "bg-red-50 border-red-200 text-red-600 hover:bg-red-100")}>Delete</button>
                  </>
                )}
              </div>
            </div>
          ))}
        </div>
      </div>

      <div className={cn("flex-1 flex flex-col h-full overflow-hidden min-h-0", isDark ? "" : "bg-white")}>
        {selected ? (
          <>
            <div className={cn("p-3 border-b flex flex-wrap items-center gap-2", isDark ? "border-white/[0.02]" : "border-slate-200 bg-white")}>
              <input value={title} onChange={e=>setTitle(e.target.value)} className={cn("flex-1 min-w-[150px] px-3 py-2 text-sm border rounded-lg font-medium focus:outline-none focus:border-blue-500/50", isDark ? "bg-[#141414] border-white/[0.06] text-white placeholder:text-zinc-500" : "bg-white border-slate-300 text-slate-900 placeholder:text-slate-400")} placeholder="Title" />
              <input value={tagsInput} onChange={e=>setTagsInput(e.target.value)} placeholder="tags, comma" className={cn("w-32 px-3 py-2 text-xs border rounded-lg focus:outline-none focus:border-blue-500/50", isDark ? "bg-[#141414] border-white/[0.06] text-zinc-300 placeholder:text-zinc-500" : "bg-white border-slate-300 text-slate-900 placeholder:text-slate-400")} />
              <button onClick={save} className="px-3 py-1.5 text-xs bg-blue-600 rounded-lg hover:bg-blue-700 text-white font-medium transition-colors">Save</button>
              {saveStatus && (
                <span className={cn(`text-xs px-2 py-1 rounded-lg border`, saveStatus.type === "success" ? (isDark ? "bg-green-900/30 text-green-300 border-transparent" : "bg-green-50 text-green-700 border-green-200") : (isDark ? "bg-red-900/30 text-red-300 border-transparent" : "bg-red-50 text-red-700 border-red-200"))}>
                  {saveStatus.message}
                </span>
              )}
              <div className="flex gap-1 flex-wrap">
                {(tagsInput.split(",").map((t:string)=>t.trim()).filter(Boolean) as string[]).map((tag:string) => (
                  <span key={tag} className={cn("text-xs px-1.5 py-0.5 rounded-md flex items-center gap-1 border", isDark ? "bg-blue-500/20 text-blue-300 border-transparent" : "bg-blue-50 text-blue-700 border-blue-200")}>
                    {tag} <button onClick={()=>setTagsInput(tagsInput.split(",").filter((x:string)=>x.trim()!==tag).join(", "))} className={cn(isDark ? "hover:text-white" : "hover:text-blue-900")}>×</button>
                  </span>
                ))}
              </div>
              <button onClick={()=>setMoveNote(selected)} className={cn("p-1.5 rounded-lg transition-colors", isDark ? "text-zinc-400 hover:text-blue-400 hover:bg-[#1A1A1A]" : "text-slate-500 hover:text-blue-600 hover:bg-slate-100")} title="Pindah notebook"><FolderInput className="w-4 h-4" /></button>
              <button onClick={()=>del(selected.id)} className={cn("p-1.5 rounded-lg transition-colors", isDark ? "text-zinc-400 hover:text-red-400 hover:bg-[#1A1A1A]" : "text-slate-500 hover:text-red-600 hover:bg-slate-100")}><Trash2 className="w-4 h-4" /></button>
              <button onClick={() => setShareNote(selected)} className={cn("p-1.5 rounded-lg transition-colors", isDark ? "text-zinc-400 hover:text-blue-400 hover:bg-[#1A1A1A]" : "text-slate-500 hover:text-blue-600 hover:bg-slate-100")} title="Share"><Share2 className="w-4 h-4" /></button>
              <button onClick={()=>setShowPreview(!showPreview)} className={cn(`p-1.5 rounded-lg transition-colors`, showPreview ? "bg-blue-500/20 text-blue-400 ring-1 ring-blue-500/20" : isDark ? "text-zinc-400 hover:text-white hover:bg-[#1A1A1A]" : "text-slate-500 hover:text-slate-900 hover:bg-slate-100")}>{showPreview ? <Edit3 className="w-4 h-4" /> : <Eye className="w-4 h-4" />}</button>
            </div>
            <div className={cn("px-3 py-2 border-b flex flex-wrap gap-1", isDark ? "border-white/[0.02] bg-[#0A0A0A]/80 backdrop-blur" : "border-slate-200 bg-slate-50")}>
              <button onClick={()=>insertAtCursor("**", "**")} title="Bold" className={toolBtnFlex}><Bold className="w-3 h-3" /> Bold</button>
              <button onClick={()=>insertAtCursor("*", "*")} title="Italic" className={toolBtnFlex}><Italic className="w-3 h-3" /> Italic</button>
              <button onClick={()=>insertAtCursor("~~", "~~")} title="Strikethrough" className={toolBtn}>S̶</button>
              <button onClick={()=>insertAtCursor("# ", "")} title="H1" className={toolBtnFlex}><Heading1 className="w-3 h-3" /> H1</button>
              <button onClick={()=>insertAtCursor("## ", "")} title="H2" className={toolBtn}>H2</button>
              <button onClick={()=>insertAtCursor("### ", "")} title="H3" className={toolBtn}>H3</button>
              <button onClick={()=>insertAtCursor("- ", "")} title="Bullet List" className={toolBtnFlex}><List className="w-3 h-3" /> List</button>
              <button onClick={()=>insertAtCursor("1. ", "")} title="Numbered List" className={toolBtnFlex}><ListOrdered className="w-3 h-3" /> 1.</button>
              <button onClick={()=>insertAtCursor("- [ ] ", "")} title="Task" className={toolBtn}>☐ Task</button>
              <button onClick={()=>insertAtCursor("> ", "")} title="Quote" className={toolBtn}>❝ Quote</button>
              <button onClick={()=>setShowLinkDialog(true)} title="Link [text](url)" className={toolBtn}>Link</button>
              <button onClick={()=>insertAtCursor("\n---\n", "")} title="HR" className={toolBtn}>— HR</button>
              <button onClick={()=>insertAtCursor("```\n", "\n```")} title="Code" className={toolBtnFlex}><Code className="w-3 h-3" /> Code</button>
              <button onClick={() => {
                const table = "| Header 1 | Header 2 |\n|---|---|\n|  |  |\n|  |  |";
                insertAtCursor("\n" + table + "\n", "");
              }} title="Table" className={toolBtn}>Table</button>
              <button onClick={()=>insertAtCursor("[[", "]]")} title="Internal Link [[Note]]" className={toolBtn}>[[Link]]</button>
              <button onClick={handleImageInsert} title="Image/Audio" className={toolBtnFlex}><ImageIcon className="w-3 h-3" /> Image</button>
              <button onClick={()=>insertAtCursor("<sup>", "</sup>")} title="Superscript x² (Ravaa)" className={toolBtn}>x<sup>2</sup></button>
              <button onClick={()=>insertAtCursor("<sub>", "</sub>")} title="Subscript x₂ (Ravaa)" className={toolBtn}>x<sub>2</sub></button>
              <div className="relative">
                <button
                  onClick={()=>setShowColorPicker(!showColorPicker)}
                  title="Font color — LibreOffice Writer style"
                  className={cn(`px-1.5 py-1 rounded-lg flex items-center gap-0.5 border transition-colors`, showColorPicker ? (isDark ? "bg-[#232323] border-white/20 text-white" : "bg-slate-200 border-slate-300 text-slate-900") : (isDark ? "bg-[#1A1A1A] border-transparent hover:bg-[#232323] hover:border-white/10 text-zinc-200" : "bg-white border-slate-200 hover:bg-slate-100 hover:border-slate-300 text-slate-700"))}
                >
                  <span className="flex flex-col items-center leading-none">
                    <span className="font-serif font-bold text-[15px] leading-none">A</span>
                    <span className={cn("w-5 h-[3px] rounded mt-[1px] border", isDark ? "border-white/20" : "border-slate-300")} style={{background:selectedColor}} />
                  </span>
                  <ChevronDown className={cn("w-3 h-3 ml-0.5", isDark ? "text-zinc-400" : "text-slate-500")} />
                </button>
                {showColorPicker && (
                  <div className={cn("absolute top-full mt-1 left-0 p-2 border rounded-lg z-50 shadow-xl min-w-[148px]", isDark ? "bg-[#1A1A1A] border-white/10" : "bg-white border-slate-200")}>
                    <div className="grid grid-cols-6 gap-1.5">
                      {[ "#000000","#ef4444","#f97316","#eab308","#22c55e","#06b6d4","#3b82f6","#a855f7","#ec4899","#6b7280","#ffffff","#991b1b"].map(c=>(
                        <button key={c} onClick={()=>{ setSelectedColor(c); insertAtCursor(`<span style="color:${c}">`, `</span>`); setShowColorPicker(false); }} className={cn(`w-6 h-6 rounded-lg border hover:scale-105 transition-transform`, selectedColor===c ? (isDark ? "border-white ring-1 ring-white/40" : "border-slate-900 ring-1 ring-slate-400") : (isDark ? "border-white/15" : "border-slate-300"))} style={{background:c}} title={c} />
                      ))}
                    </div>
                    <div className={cn("mt-2 pt-2 border-t flex items-center justify-between", isDark ? "border-white/10" : "border-slate-200")}>
                      <span className={cn("text-[10px]", isDark ? "text-zinc-400" : "text-slate-500")}>Custom</span>
                      <label className={cn("relative w-6 h-6 rounded-lg border cursor-pointer overflow-hidden flex items-center justify-center", isDark ? "border-white/15 bg-[#232323] hover:border-white/30" : "border-slate-300 bg-slate-100 hover:border-slate-400")}>
                        <input type="color" value={selectedColor} className="opacity-0 absolute inset-0 cursor-pointer" onChange={e=>{ setSelectedColor(e.target.value); insertAtCursor(`<span style="color:${e.target.value}">`, `</span>`); setShowColorPicker(false); }} />
                        <span className={cn("w-3 h-3 rounded-lg border", isDark ? "border-white/30" : "border-black/10")} style={{background:selectedColor}} />
                      </label>
                    </div>
                  </div>
                )}
              </div>
              <button onClick={()=>{
                const ta = document.getElementById("note-content") as HTMLTextAreaElement;
                if (!ta) return;
                const s = ta.selectionStart, e = ta.selectionEnd;
                const v = ta.value;
                const before = v.substring(0, s);
                const after = v.substring(e);
                const sel = v.substring(s, e);
                if (s === e) {
                  const lines = before.split("\n");
                  const cur = lines[lines.length-1];
                  lines[lines.length-1] = "  " + cur;
                  const nc = lines.join("\n") + after;
                  setContent(nc);
                  setTimeout(()=>{ ta.selectionStart = ta.selectionEnd = s + 2; ta.focus(); }, 0);
                } else {
                  const indented = sel.split("\n").map(l => "  " + l).join("\n");
                  const nc = v.substring(0, s) + indented + v.substring(e);
                  setContent(nc);
                  setTimeout(()=>{ ta.selectionStart = s + 2; ta.selectionEnd = e + 2*sel.split("\n").length; ta.focus(); }, 0);
                }
              }} title="Increase indent" className={toolIconBtn}><ArrowRight className="w-3 h-3" /></button>
              <button onClick={()=>{
                const ta = document.getElementById("note-content") as HTMLTextAreaElement;
                if (!ta) return;
                const start = ta.selectionStart, end = ta.selectionEnd;
                const val = ta.value;
                if (start === end) {
                  const beforeLines = val.substring(0, start).split("\n");
                  const cur = beforeLines[beforeLines.length-1];
                  if (cur.startsWith("→ ")) {
                    beforeLines[beforeLines.length-1] = cur.slice(2);
                    const newContent = beforeLines.join("\n") + val.substring(end);
                    setContent(newContent);
                    setTimeout(()=>{ ta.selectionStart = ta.selectionEnd = start - 2; ta.focus(); }, 0);
                  } else if (cur.startsWith("  ")) {
                    beforeLines[beforeLines.length-1] = cur.slice(2);
                    const newContent = beforeLines.join("\n") + val.substring(end);
                    setContent(newContent);
                    setTimeout(()=>{ ta.selectionStart = ta.selectionEnd = start - 2; ta.focus(); }, 0);
                  }
                } else {
                  const sel = val.substring(start, end);
                  const lines = sel.split("\n");
                  const outdented = lines.map(l => {
                    if (l.startsWith("→ ")) return l.slice(2);
                    if (l.startsWith("  ")) return l.slice(2);
                    return l;
                  }).join("\n");
                  const newContent = val.substring(0, start) + outdented + val.substring(end);
                  setContent(newContent);
                  setTimeout(()=>{ ta.selectionStart = start; ta.selectionEnd = start + outdented.length; ta.focus(); }, 0);
                }
              }} title="Decrease indent" className={toolIconBtn}><ArrowLeft className="w-3 h-3" /></button>
                            <button onClick={()=>{
                if (!selected) return;
                const h = getHistory(selected.id);
                if (h.index > 0) {
                  (h as any).isUndoRedo = true;
                  h.index--;
                  const val = h.stack[h.index];
                  setContent(val);
                  setHistoryVersion(v=>v+1);
                  setTimeout(()=>{ const ta = document.getElementById("note-content") as HTMLTextAreaElement; if (ta) { ta.focus(); ta.selectionStart = ta.selectionEnd = val.length; } }, 0);
                }
              }} title="Undo (Ctrl+Z)" className={toolIconBtn} disabled={selected ? getHistory(selected.id).index===0 : true}>↩ Undo</button>
              <button onClick={()=>{
                if (!selected) return;
                const h = getHistory(selected.id);
                if (h.index < h.stack.length - 1) {
                  (h as any).isUndoRedo = true;
                  h.index++;
                  const val = h.stack[h.index];
                  setContent(val);
                  setHistoryVersion(v=>v+1);
                  setTimeout(()=>{ const ta = document.getElementById("note-content") as HTMLTextAreaElement; if (ta) { ta.focus(); ta.selectionStart = ta.selectionEnd = val.length; } }, 0);
                }
              }} title="Redo (Ctrl+Y)" className={toolIconBtn} disabled={selected ? getHistory(selected.id).index===getHistory(selected.id).stack.length-1 : true}>↪ Redo</button>
            </div>
            {showPreview ? (
              <div className={cn("flex-1 p-4 overflow-auto prose max-w-none prose-p:whitespace-pre-wrap prose-p:break-words prose-pre:whitespace-pre-wrap prose-pre:break-words prose-pre:overflow-hidden prose-code:whitespace-pre-wrap prose-code:break-words prose-a:break-words prose-a:whitespace-pre-wrap prose-blockquote:border-l-blue-500 prose-li:has-[input:checked]:line-through", isDark ? "prose-invert bg-[#0A0A0A] text-zinc-200 prose-p:break-all prose-pre:bg-[#141414] prose-code:break-all prose-code:text-zinc-200 prose-pre:text-zinc-200 prose-a:text-blue-400 prose-a:break-all prose-headings:text-white prose-strong:text-white prose-li:has-[input:checked]:text-zinc-500" : "bg-white text-slate-900 prose-slate prose-headings:text-slate-900 prose-strong:text-slate-900 prose-p:text-slate-700 prose-li:text-slate-700 prose-code:text-amber-700 prose-pre:bg-slate-100 prose-pre:text-slate-800 prose-a:text-blue-600 prose-blockquote:text-slate-600 prose-li:has-[input:checked]:text-slate-400")}>
                <ReactMarkdown
                  remarkPlugins={[remarkGfm]}
                  rehypePlugins={[rehypeRaw, [rehypeSanitize, sanitizeSchema]]}
                  components={{
                    a: ({ children, href, ...props }: any) => {
                      if (href?.startsWith("#internal:")) {
                        const title = decodeURIComponent(href.replace("#internal:", ""));
                        return (
                          <a
                            href="#"
                            onClick={(e) => {
                              e.preventDefault();
                              const target = notes.find((n: any) => n.title.trim() === title.trim());
                              if (target) setSelected(target);
                              else toast.error(`Note "${title}" tidak ditemukan`);
                            }}
                            className="text-blue-400 hover:underline cursor-pointer font-medium break-words whitespace-pre-wrap"
                            {...props}
                          >
                            {children} ↗
                          </a>
                        );
                      }
                      return (
                        <a href={href} target="_blank" rel="noopener noreferrer" className="break-words whitespace-pre-wrap break-all" {...props}>{children}</a>
                      );
                    },
                    img: ({ src, alt, ...props }: any) => (
                      <img src={src} alt={alt} {...props} className={cn("max-w-full rounded-lg border", isDark ? "border-white/[0.06]" : "border-slate-200")} loading="lazy" />
                    ),
                    input: ({ type, checked, node, ...props }: any) => {
                      if (type === "checkbox") {
                        return null;
                      }
                      return <input type={type} {...props} />;
                    },
                    li: ({ children, node, ...props }: any) => {
                      const firstChild: any = node?.children?.[0];
                      const isTask = firstChild?.tagName === "input" && firstChild?.properties?.type === "checkbox";
                      if (isTask) {
                        const lineNumber: number | undefined = node?.position?.start?.line;
                        const isChecked = Boolean(firstChild.properties.checked);
                        const filteredChildren = Array.isArray(children) ? (children as any[]).filter(Boolean) : children;
                        return (
                          <li className="flex items-start gap-2 list-none" {...props}>
                            <input
                              type="checkbox"
                              checked={isChecked}
                              onChange={() => {
                                if (lineNumber) toggleTaskInPreview(lineNumber);
                              }}
                              className="mt-1 cursor-pointer accent-blue-600 w-4 h-4 flex-shrink-0"
                              aria-label="Toggle task"
                            />
                            <span className={`break-words whitespace-pre-wrap flex-1 ${isChecked ? "line-through text-zinc-500" : ""}`}>{filteredChildren}</span>
                          </li>
                        );
                      }
                      return <li className="break-words whitespace-pre-wrap" {...props}>{children}</li>;
                    },
                    code: ({ children, className, node, ...props }: any) => {
                      const isInline = !className || !String(className).includes("language-");
                      if (isInline) {
                        return <code className={cn("px-1 py-0.5 rounded text-sm break-words border", isDark ? "bg-[#1A1A1A] text-amber-300 border-transparent" : "bg-amber-50 text-amber-700 border-amber-200")} {...props}>{children}</code>;
                      }
                      return <code className={String(className) + " bg-transparent p-0"} {...props}>{children}</code>;
                    },
                    p: ({ children, node, ...props }: any) => {
                      const text = String(children);
                      if (typeof text === "string" && (text.startsWith("→ ") || text.startsWith("  ") || text.startsWith("\u00a0") || text.startsWith("\u200B"))) {
                        const clean = text.replace(/^→\s*/, "").replace(/^\u200B\s*/, "").replace(/^\u00a0+/, "").replace(/^  /, "").trimStart();
                        return <p className="ml-6 break-words whitespace-pre-wrap" {...props}>{clean || children}</p>;
                      }
                      return <p className="break-words whitespace-pre-wrap" {...props}>{children}</p>;
                    },
                    pre: ({ children, node, ...props }: any) => (
                      <div className="relative group">
                        <pre className={cn("p-3 rounded-lg overflow-auto whitespace-pre-wrap break-words border", isDark ? "bg-[#141414] border-transparent break-all" : "bg-slate-100 border-slate-200 text-slate-800")} {...props}>{children}</pre>
                        <button onClick={() => navigator.clipboard.writeText(String((children as any)?.props?.children || children))} className={cn("absolute top-2 right-2 px-2 py-1 text-xs rounded-lg border opacity-0 group-hover:opacity-100 transition-opacity", isDark ? "bg-[#232323] hover:bg-[#2a2a2a] text-zinc-300 border-transparent" : "bg-white hover:bg-slate-100 text-slate-700 border-slate-200 shadow-sm")}>Copy</button>
                      </div>
                    ),
                  }}
                >
                  {(content || "*No content*").replace(/\[\[(.+?)\]\]/g, (_m: string, p1: string) => `[${p1.trim()}](#internal:${encodeURIComponent(p1.trim())})`)}
                </ReactMarkdown>
                <p className={cn("text-xs mt-4", isDark ? "text-zinc-400" : "text-slate-500")}>Tip: klik checkbox di atas untuk toggle tanpa masuk edit</p>
              </div>
            ) : (
              <>
                <div className={cn("px-3 py-1 text-xs border-b flex justify-between", isDark ? "text-zinc-500 border-white/5" : "text-slate-500 border-slate-200 bg-slate-50")}>
                  <span>{content.split(/\s+/).filter(Boolean).length} words • {content.length} chars</span>
                  <span>{content.split("\n").length} lines</span>
                </div>
                <textarea
                id="note-content"
                value={content}
                onChange={e=>{
                  const val = e.target.value;
                  if (selected) {
                    const h = getHistory(selected.id);
                    if (!(h as any).isUndoRedo) {
                      if (h.stack[h.index] !== val) {
                        h.stack = h.stack.slice(0, h.index + 1);
                        h.stack.push(val);
                        h.index = h.stack.length - 1;
                        setHistoryVersion(v=>v+1);
                      }
                    } else {
                      (h as any).isUndoRedo = false;
                      setHistoryVersion(v=>v+1);
                    }
                  }
                  setContent(val);
                }}
                onKeyDown={e=>{
                  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z" && !e.shiftKey) {
                    e.preventDefault();
                    if (selected) {
                      const h = getHistory(selected.id);
                      if (h.index > 0) {
                        (h as any).isUndoRedo = true;
                        h.index--;
                        const val = h.stack[h.index];
                        setContent(val);
                        setHistoryVersion(v=>v+1);
                      }
                    }
                    return;
                  }
                  if ((e.ctrlKey || e.metaKey) && (e.key.toLowerCase() === "y" || (e.key.toLowerCase() === "z" && e.shiftKey))) {
                    e.preventDefault();
                    if (selected) {
                      const h = getHistory(selected.id);
                      if (h.index < h.stack.length - 1) {
                        (h as any).isUndoRedo = true;
                        h.index++;
                        const val = h.stack[h.index];
                        setContent(val);
                        setHistoryVersion(v=>v+1);
                      }
                    }
                    return;
                  }
                  if (e.key === "Enter") {
                    const ta = e.currentTarget as HTMLTextAreaElement;
                    const val = ta.value;
                    const start = ta.selectionStart;
                    const end = ta.selectionEnd;
                    const before = val.substring(0, start);
                    const after = val.substring(end);
                    const lines = before.split("\n");
                    const currentLine = lines[lines.length - 1];
                    // Match indent + marker (task, bullet, numbered)
                    const taskMatch = currentLine.match(/^(\s*)(- \[[ x]\] )(.*)$/i);
                    const bulletMatch = currentLine.match(/^(\s*)(- )(.*)$/);
                    const numberedMatch = currentLine.match(/^(\s*)(\d+)\. (.*)$/);
                    let insert = "";
                    let indent = "";
                    let marker = "";
                    let rest = "";
                    if (taskMatch) {
                      indent = taskMatch[1];
                      marker = taskMatch[2];
                      rest = taskMatch[3];
                      if (rest.trim() === "") {
                        e.preventDefault();
                        lines[lines.length - 1] = "";
                        const newContent = lines.join("\n") + after;
                        setContent(newContent);
                        setTimeout(()=>{ ta.selectionStart = ta.selectionEnd = before.lastIndexOf("\n") + 1; }, 0);
                        return;
                      }
                      insert = "\n" + indent + "- [ ] ";
                    } else if (bulletMatch) {
                      indent = bulletMatch[1];
                      marker = bulletMatch[2];
                      rest = bulletMatch[3];
                      if (rest.trim() === "") {
                        e.preventDefault();
                        lines[lines.length - 1] = "";
                        const newContent = lines.join("\n") + after;
                        setContent(newContent);
                        setTimeout(()=>{ ta.selectionStart = ta.selectionEnd = before.lastIndexOf("\n") + 1; }, 0);
                        return;
                      }
                      insert = "\n" + indent + marker;
                    } else if (numberedMatch) {
                      indent = numberedMatch[1];
                      const num = parseInt(numberedMatch[2], 10);
                      rest = numberedMatch[3];
                      if (rest.trim() === "") {
                        e.preventDefault();
                        lines[lines.length - 1] = "";
                        const newContent = lines.join("\n") + after;
                        setContent(newContent);
                        setTimeout(()=>{ ta.selectionStart = ta.selectionEnd = before.lastIndexOf("\n") + 1; }, 0);
                        return;
                      }
                      insert = "\n" + indent + (num + 1) + ". ";
                    }
                    if (insert) {
                      e.preventDefault();
                      const newContent = before + insert + after;
                      setContent(newContent);
                      setTimeout(()=>{ ta.selectionStart = ta.selectionEnd = start + insert.length; }, 0);
                    }
                  }
                }}
                placeholder="Write markdown... (support **bold**, *italic*, # heading, - list, ```code```, - [ ] task — Enter untuk lanjut otomatis)"
                className={cn("flex-1 p-4 text-sm font-mono resize-none focus:outline-none", isDark ? "bg-[#0A0A0A] text-zinc-200 placeholder:text-zinc-600" : "bg-white text-slate-900 placeholder:text-slate-400")}
              />
              </>
            )}
          </>
        ) : (
          <div className={cn("flex-1 flex flex-col items-center justify-center", isDark ? "text-zinc-500" : "text-slate-500 bg-white")}>
            <StickyNote className="w-12 h-12 mb-2 opacity-20" />
            <p>Select a note or create new</p>
            <p className="text-xs mt-1">Ravaa style: notebooks, tags, pin, search, markdown toolbar, preview</p>
          </div>
        )}
      </div>
      </div>
      <ConfirmDialog
        open={!!confirmDelete}
        title="Permanently delete?"
        description="This note will be permanently deleted and cannot be restored."
        confirmText="Delete permanently"
        variant="danger"
        onConfirm={() => confirmDelete && permanentDel(confirmDelete)}
        onCancel={() => setConfirmDelete(null)}
      />
      <ConfirmDialog
        open={!!confirmNotebookDelete}
        title="Hapus notebook?"
        description="Notebook akan dihapus. Note di dalamnya akan dipindahkan ke All Notes dan sub-notebook naik satu level."
        confirmText="Hapus"
        variant="danger"
        onConfirm={async () => {
          if (!confirmNotebookDelete) return;
          await fetch(`/api/notebooks/${confirmNotebookDelete}`, { method: "DELETE", credentials: "include" });
          setConfirmNotebookDelete(null);
          if (activeNotebook === confirmNotebookDelete) setActiveNotebook(null);
          load();
        }}
        onCancel={() => setConfirmNotebookDelete(null)}
      />
      <PromptDialog
        open={showNewNotebookPrompt}
        title="New notebook name"
        placeholder="e.g. Work, Personal"
        onSubmit={async (name: string) => {
          const parentId = newNotebookParent || activeNotebook || null;
          if (parentId) {
            const parent = notebooks.find((n:any)=>n.id===parentId) as any;
            if (parent?.parentId) {
              const gp = notebooks.find((n:any)=>n.id===parent.parentId);
              if (gp?.parentId) { toast.error("Maximum depth", "Notebook maksimal 2 level."); return; }
            }
          }
          const res = await fetch("/api/notebooks", { method: "POST", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ name, parentId }) });
          const data = await res.json();
          if (!res.ok) toast.error("Gagal membuat notebook", data.error);
          setShowNewNotebookPrompt(false);
          setNewNotebookParent(null);
          load();
        }}
        onCancel={() => { setShowNewNotebookPrompt(false); setNewNotebookParent(null); }}
      />
      <MoveNoteDialog
        open={!!moveNote}
        noteTitle={moveNote?.title || "Untitled"}
        notebooks={notebooks}
        activeNotebookId={activeNotebook}
        currentNotebookId={moveNote?.notebookId || null}
        onMove={(targetId) => moveNote && handleMove(moveNote, targetId)}
        onCancel={() => setMoveNote(null)}
      />
      {shareNote && <ShareDialog note={shareNote} onClose={() => setShareNote(null)} />}
      {contextMenu && (
        <div className={cn("fixed z-50 border rounded-xl shadow-xl py-1 min-w-[180px]", isDark ? "bg-[#1A1A1A] border-white/10" : "bg-white border-slate-200 shadow-lg")} style={{ left: contextMenu.x, top: contextMenu.y }} onMouseLeave={() => setContextMenu(null)}>
          <button onClick={() => { const nb = notebooks.find((n:any)=>n.id===contextMenu.id); if (nb) { setEditingName(nb.name); setEditingNotebook(nb.id); } setContextMenu(null); }} className={cn("w-full text-left px-3 py-1.5 text-sm rounded-lg mx-0", isDark ? "hover:bg-[#232323] text-zinc-200" : "hover:bg-slate-100 text-slate-700")}>Rename</button>
          <button onClick={() => { const target = notebooks.find((n:any)=>n.id===contextMenu.id) as any; if (target?.parentId) { const gp = notebooks.find((n:any)=>n.id===target.parentId); if (gp?.parentId) { toast.error("Maximum depth", "Notebook maksimal 2 level."); return; } } setNewNotebookParent(contextMenu.id); setShowNewNotebookPrompt(true); setContextMenu(null); }} className={cn("w-full text-left px-3 py-1.5 text-sm rounded-lg", isDark ? "hover:bg-[#232323] text-zinc-200" : "hover:bg-slate-100 text-slate-700")}>New Sub-notebook</button>
          <button onClick={() => { setConfirmNotebookDelete(contextMenu.id); setContextMenu(null); }} className={cn("w-full text-left px-3 py-1.5 text-sm rounded-lg", isDark ? "hover:bg-red-900/50 text-red-400" : "hover:bg-red-50 text-red-600")}>Delete</button>
        </div>
      )}
      {contextMenu && <div className="fixed inset-0 z-40" onClick={() => setContextMenu(null)} />}
      {noteContextMenu && (
        <div className={cn("fixed z-50 border rounded-xl shadow-2xl py-1 min-w-[180px]", isDark ? "bg-[#1A1A1A] border-white/10" : "bg-white border-slate-200 shadow-lg")} style={{ left: noteContextMenu.x, top: noteContextMenu.y }}>
          <button onClick={() => { const n = notes.find((x:any)=>x.id===noteContextMenu.id); if (n) togglePin(n); setNoteContextMenu(null); }} className={cn("w-full text-left px-3 py-1.5 text-sm flex items-center gap-2 rounded-lg", isDark ? "hover:bg-white/10 text-zinc-200" : "hover:bg-slate-100 text-slate-700")}><Pin className="w-3 h-3" /> {notes.find((x:any)=>x.id===noteContextMenu.id)?.isPinned ? "Unpin" : "Pin"}</button>
          <button onClick={() => { const n = notes.find((x:any)=>x.id===noteContextMenu.id); if (n) setMoveNote(n); setNoteContextMenu(null); }} className={cn("w-full text-left px-3 py-1.5 text-sm flex items-center gap-2 rounded-lg", isDark ? "hover:bg-white/10 text-zinc-200" : "hover:bg-slate-100 text-slate-700")}><FolderInput className="w-3 h-3" /> Pindah</button>
          <button onClick={() => { const n = notes.find((x:any)=>x.id===noteContextMenu.id); if (n) setShareNote(n); setNoteContextMenu(null); }} className={cn("w-full text-left px-3 py-1.5 text-sm flex items-center gap-2 rounded-lg", isDark ? "hover:bg-white/10 text-zinc-200" : "hover:bg-slate-100 text-slate-700")}><Share2 className="w-3 h-3" /> Share</button>
          <div className={cn("h-px my-1", isDark ? "bg-white/5" : "bg-slate-100")} />
          <button onClick={() => { const n = notes.find((x:any)=>x.id===noteContextMenu.id); if (n) { if (showTrash) permanentDel(n.id); else del(n.id); } setNoteContextMenu(null); }} className={cn("w-full text-left px-3 py-1.5 text-sm flex items-center gap-2 rounded-lg", isDark ? "hover:bg-red-900/50 text-red-400" : "hover:bg-red-50 text-red-600")}><Trash2 className="w-3 h-3" /> {showTrash ? "Hapus permanen" : "Hapus"}</button>
        </div>
      )}
      {noteContextMenu && <div className="fixed inset-0 z-40" onClick={() => setNoteContextMenu(null)} />}
      <PromptDialog
        open={showLinkDialog}
        title="Insert Link"
        placeholder="https://example.com"
        confirmText="Insert"
        cancelText="Batal"
        onSubmit={(url) => { setShowLinkDialog(false); if (url) insertAtCursor("[", `](${url})`); else insertAtCursor("[", "](url)"); }}
        onCancel={() => setShowLinkDialog(false)}
      />
    </div>
  );
}
