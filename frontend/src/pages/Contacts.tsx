import { useCallback, useEffect, useState } from "react";
import { Header } from "@/components/layout/header";
import { EmptyState } from "@/components/ui/empty-state";
import { Modal, ModalBody, ModalFooter, ModalHeader } from "@/components/ui/modal";
import { useTheme } from "@/components/providers/theme-provider";
import { deleteJson, getJson, patchJson, postJson, ApiError } from "@/lib/api";
import { cn } from "@/lib/utils";
import { Pencil, Plus, Trash2, Users } from "lucide-react";

interface UserInfo {
  fullName: string | null;
  email: string;
  role: string;
  storageLimit: string;
  storageUsed: string;
}

interface Contact {
  id: string;
  uid: string;
  firstName: string | null;
  lastName: string | null;
  displayName: string;
  email: string | null;
  phone: string | null;
  organization: string | null;
  title: string | null;
  note: string | null;
}

interface ContactForm {
  firstName: string;
  lastName: string;
  displayName: string;
  email: string;
  phone: string;
  organization: string;
  title: string;
  note: string;
}

const EMPTY_FORM: ContactForm = {
  firstName: "",
  lastName: "",
  displayName: "",
  email: "",
  phone: "",
  organization: "",
  title: "",
  note: "",
};

export default function ContactsPage() {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const [contacts, setContacts] = useState<Contact[]>([]);
  const [user, setUser] = useState<UserInfo | null>(null);
  const [isLoading, setIsLoading] = useState(true);
  const [search, setSearch] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [form, setForm] = useState<ContactForm>(EMPTY_FORM);
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<Contact | null>(null);

  const fetchUser = useCallback(async () => {
    try {
      const res = await getJson<{ data: { user: UserInfo } }>("/api/auth/me");
      if (res) setUser(res.data.user);
    } catch {}
  }, []);

  const fetchContacts = useCallback(async () => {
    try {
      const res = await getJson<{ data: { contacts: Contact[] } }>("/api/contacts");
      setContacts(res?.data.contacts ?? []);
      setError(null);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Gagal memuat kontak");
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    void fetchUser();
    void fetchContacts();
  }, [fetchUser, fetchContacts]);

  const filtered = contacts.filter((c) => {
    if (!search) return true;
    const q = search.toLowerCase();
    return [c.displayName, c.email, c.phone, c.organization, c.title]
      .filter(Boolean)
      .some((v) => v!.toLowerCase().includes(q));
  });

  const openCreate = () => {
    setEditingId(null);
    setForm(EMPTY_FORM);
    setFormError(null);
    setFormOpen(true);
  };

  const openEdit = (c: Contact) => {
    setEditingId(c.id);
    setForm({
      firstName: c.firstName ?? "",
      lastName: c.lastName ?? "",
      displayName: c.displayName ?? "",
      email: c.email ?? "",
      phone: c.phone ?? "",
      organization: c.organization ?? "",
      title: c.title ?? "",
      note: c.note ?? "",
    });
    setFormError(null);
    setFormOpen(true);
  };

  const handleSubmit = async () => {
    const payload = Object.fromEntries(
      Object.entries(form).map(([k, v]) => [k, v.trim()])
    );
    if (!payload.firstName && !payload.lastName && !payload.displayName && !payload.email) {
      setFormError("Minimal isi nama depan, nama belakang, nama tampilan, atau email");
      return;
    }
    setBusy(true);
    setFormError(null);
    try {
      if (editingId) await patchJson(`/api/contacts/${editingId}`, payload);
      else await postJson("/api/contacts", payload);
      setFormOpen(false);
      await fetchContacts();
    } catch (e) {
      setFormError(e instanceof ApiError ? e.message : "Gagal menyimpan kontak");
    } finally {
      setBusy(false);
    }
  };

  const handleDelete = async (c: Contact) => {
    setBusy(true);
    setError(null);
    try {
      await deleteJson(`/api/contacts/${c.id}`);
      setDeleteTarget(null);
      await fetchContacts();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "Gagal menghapus kontak");
    } finally {
      setBusy(false);
    }
  };

  const inputCls = cn(
    "w-full rounded-lg border px-3 py-2 text-sm outline-none focus:ring-2 focus:ring-blue-500/40",
    isDark
      ? "bg-[#232323] border-white/10 text-zinc-100 placeholder:text-zinc-500"
      : "bg-white border-slate-300 text-slate-800 placeholder:text-slate-400"
  );
  const labelCls = cn("block text-xs font-medium mb-1", isDark ? "text-zinc-400" : "text-slate-600");
  const primaryBtn =
    "px-3 py-1.5 rounded-lg text-sm bg-blue-500 hover:bg-blue-600 text-white disabled:opacity-50 inline-flex items-center gap-1.5";
  const ghostBtn = cn(
    "px-3 py-1.5 rounded-lg text-sm border inline-flex items-center gap-1.5 disabled:opacity-50",
    isDark
      ? "border-white/10 text-zinc-300 hover:bg-[#232323]"
      : "border-slate-300 text-slate-600 hover:bg-slate-100"
  );

  const setField = (key: keyof ContactForm) => (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) =>
    setForm((f) => ({ ...f, [key]: e.target.value }));

  return (
    <div className="flex flex-col h-full">
      <Header
        title="Contacts"
        showActions={false}
        user={user}
        customSearchValue={search}
        onCustomSearchChange={setSearch}
        customSearchPlaceholder="Search contacts…"
      />
      <div className={cn("flex-1 overflow-auto p-6", isDark ? "bg-[#0A0A0A]" : "bg-white")}>
        <div className="max-w-3xl mx-auto">
          <div className="flex items-center gap-3 mb-4">
            <p className={cn("text-sm flex-1", isDark ? "text-zinc-400" : "text-slate-500")}>
              {contacts.length} kontak — tersinkron ke CardDAV (`/carddav/`) untuk Thunderbird/DAVx5.
            </p>
            <button className={primaryBtn} onClick={openCreate}>
              <Plus className="w-4 h-4" /> Kontak Baru
            </button>
          </div>

          {error && (
            <div className="mb-4 rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-sm text-red-500">
              {error}
            </div>
          )}

          {isLoading ? (
            <div className="space-y-2">
              {Array.from({ length: 5 }).map((_, i) => (
                <div
                  key={i}
                  className={cn("h-16 rounded-xl animate-pulse", isDark ? "bg-[#1A1A1A]" : "bg-slate-100")}
                />
              ))}
            </div>
          ) : contacts.length === 0 ? (
            <EmptyState
              icon={<Users className="w-12 h-12" />}
              title="No contacts yet"
              description="Tambahkan kontak pertama — akan muncul juga di aplikasi CardDAV Anda"
            />
          ) : filtered.length === 0 ? (
            <div className="text-center py-16">
              <p className={cn("text-sm", isDark ? "text-zinc-500" : "text-slate-500")}>
                Tidak ada hasil untuk &quot;{search}&quot;
              </p>
            </div>
          ) : (
            <div className="space-y-2">
              {filtered.map((c) => (
                <div
                  key={c.id}
                  onClick={() => openEdit(c)}
                  className={cn(
                    "flex items-center gap-3 p-3 rounded-xl border cursor-pointer transition-colors",
                    isDark
                      ? "bg-[#141414] border-white/[0.06] hover:bg-[#1A1A1A]"
                      : "bg-white border-slate-200 hover:bg-slate-50"
                  )}
                >
                  <div className="w-10 h-10 rounded-full bg-blue-500/15 text-blue-500 flex items-center justify-center text-sm font-semibold shrink-0">
                    {(c.displayName || "?").charAt(0).toUpperCase()}
                  </div>
                  <div className="min-w-0 flex-1">
                    <p className={cn("text-sm font-medium truncate", isDark ? "text-zinc-100" : "text-slate-900")}>
                      {c.displayName}
                    </p>
                    <p className={cn("text-xs truncate", isDark ? "text-zinc-500" : "text-slate-500")}>
                      {[c.email, c.phone].filter(Boolean).join(" · ")}
                      {c.organization || c.title
                        ? `${c.email || c.phone ? " · " : ""}${[c.title, c.organization].filter(Boolean).join(" @ ")}`
                        : ""}
                    </p>
                  </div>
                  <button
                    onClick={(e) => {
                      e.stopPropagation();
                      openEdit(c);
                    }}
                    className={cn("p-2 rounded-lg", isDark ? "text-zinc-400 hover:bg-[#232323]" : "text-slate-500 hover:bg-slate-100")}
                    title="Ubah"
                  >
                    <Pencil className="w-4 h-4" />
                  </button>
                  <button
                    onClick={(e) => {
                      e.stopPropagation();
                      setDeleteTarget(c);
                    }}
                    className={cn(
                      "p-2 rounded-lg",
                      isDark
                        ? "text-zinc-400 hover:bg-red-500/10 hover:text-red-400"
                        : "text-slate-500 hover:bg-red-50 hover:text-red-500"
                    )}
                    title="Hapus"
                  >
                    <Trash2 className="w-4 h-4" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>

      {formOpen && (
        <Modal onClose={() => setFormOpen(false)} size="md">
          <ModalHeader
            title={editingId ? "Ubah Kontak" : "Kontak Baru"}
            onClose={() => setFormOpen(false)}
            icon={<Users className="w-4 h-4" />}
          />
          <ModalBody>
            <div className="px-4 py-4 space-y-3">
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className={labelCls} htmlFor="ct-first">Nama depan</label>
                  <input id="ct-first" className={inputCls} value={form.firstName} onChange={setField("firstName")} placeholder="Budi" />
                </div>
                <div>
                  <label className={labelCls} htmlFor="ct-last">Nama belakang</label>
                  <input id="ct-last" className={inputCls} value={form.lastName} onChange={setField("lastName")} placeholder="Santoso" />
                </div>
              </div>
              <div>
                <label className={labelCls} htmlFor="ct-display">Nama tampilan</label>
                <input id="ct-display" className={inputCls} value={form.displayName} onChange={setField("displayName")} placeholder="Otomatis dari nama/email bila kosong" />
              </div>
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className={labelCls} htmlFor="ct-email">Email</label>
                  <input id="ct-email" type="email" className={inputCls} value={form.email} onChange={setField("email")} placeholder="budi@contoh.id" />
                </div>
                <div>
                  <label className={labelCls} htmlFor="ct-phone">Telepon</label>
                  <input id="ct-phone" className={inputCls} value={form.phone} onChange={setField("phone")} placeholder="+62…" />
                </div>
              </div>
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className={labelCls} htmlFor="ct-org">Organisasi</label>
                  <input id="ct-org" className={inputCls} value={form.organization} onChange={setField("organization")} />
                </div>
                <div>
                  <label className={labelCls} htmlFor="ct-title">Jabatan</label>
                  <input id="ct-title" className={inputCls} value={form.title} onChange={setField("title")} />
                </div>
              </div>
              <div>
                <label className={labelCls} htmlFor="ct-note">Catatan</label>
                <textarea id="ct-note" className={cn(inputCls, "min-h-20 resize-y")} value={form.note} onChange={setField("note")} />
              </div>
              {formError && (
                <div className="rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-sm text-red-500">
                  {formError}
                </div>
              )}
            </div>
          </ModalBody>
          <ModalFooter>
            <button className={ghostBtn} onClick={() => setFormOpen(false)}>
              Batal
            </button>
            <button className={primaryBtn} disabled={busy} onClick={() => void handleSubmit()}>
              {editingId ? "Simpan Perubahan" : "Tambah Kontak"}
            </button>
          </ModalFooter>
        </Modal>
      )}

      {deleteTarget && (
        <Modal onClose={() => setDeleteTarget(null)} size="sm">
          <ModalHeader
            title="Hapus kontak?"
            subtitle={deleteTarget.displayName}
            onClose={() => setDeleteTarget(null)}
            icon={<Trash2 className="w-4 h-4" />}
          />
          <ModalBody>
            <p className={cn("px-4 py-4 text-sm", isDark ? "text-zinc-400" : "text-slate-600")}>
              Kontak dihapus dari daftar dan dari CardDAV. Tindakan ini tidak bisa dibatalkan.
            </p>
          </ModalBody>
          <ModalFooter>
            <button className={ghostBtn} onClick={() => setDeleteTarget(null)}>
              Batal
            </button>
            <button
              className="px-3 py-1.5 rounded-lg text-sm bg-red-500 hover:bg-red-600 text-white disabled:opacity-50"
              disabled={busy}
              onClick={() => void handleDelete(deleteTarget)}
            >
              Hapus
            </button>
          </ModalFooter>
        </Modal>
      )}
    </div>
  );
}
