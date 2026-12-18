import { useEffect, useMemo, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { ChevronLeft, ChevronRight, Plus, Clock, MapPin, X, Cloud, RefreshCw } from "lucide-react";
import { Header } from "@/components/layout/header";
import { useTheme } from "@/components/providers/theme-provider";
import { cn } from "@/lib/utils";

interface CalendarInfo { id: string; name: string; color: string; timezone: string; isVisible: boolean }
interface CalendarEvent { id: string; calendarId: string; title: string; startAt: string; endAt: string | null; allDay: boolean; location: string | null; description: string | null }

const pad = (n: number) => String(n).padStart(2, "0");
const dateKey = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth()+1)}-${pad(d.getDate())}`;

export default function CalendarPage() {
  const [searchParams] = useSearchParams();
  const requestedDate = searchParams.get("date");
  const requested = requestedDate ? new Date(`${requestedDate}T12:00:00`) : null;
  const initialDate = requested && !Number.isNaN(requested.getTime()) ? requested : new Date();
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const [month, setMonth] = useState(() => new Date(initialDate.getFullYear(), initialDate.getMonth(), 1));
  const [miniMonth, setMiniMonth] = useState(() => new Date(initialDate.getFullYear(), initialDate.getMonth(), 1));
  const [calendars, setCalendars] = useState<CalendarInfo[]>([]);
  const [events, setEvents] = useState<CalendarEvent[]>([]);
  const [selectedDay, setSelectedDay] = useState<string | null>(requestedDate);
  const [showCreate, setShowCreate] = useState(false);
  const [title, setTitle] = useState("");
  const [startDate, setStartDate] = useState(dateKey(new Date()));
  const [endDate, setEndDate] = useState(dateKey(new Date()));
  const [startTime, setStartTime] = useState("09:00");
  const [endTime, setEndTime] = useState("10:00");
  const [editingEvent, setEditingEvent] = useState<CalendarEvent | null>(null);
  const [saveError, setSaveError] = useState("");
  const [googleNotice, setGoogleNotice] = useState("");
  const [saving, setSaving] = useState(false);
  const [googleStatus, setGoogleStatus] = useState<{ configured: boolean; connected: boolean; accountEmail?: string | null } | null>(null);
  const [connectingGoogle, setConnectingGoogle] = useState(false);
  const [location, setLocation] = useState("");

  async function load() {
    const [cRes, eRes, gRes] = await Promise.all([
      fetch("/api/calendars", { credentials: "include" }).then(r => r.json()).catch(() => ({ success: false })),
      fetch("/api/calendar-events", { credentials: "include" }).then(r => r.json()).catch(() => ({ success: false })),
      fetch("/api/calendar/google/status", { credentials: "include" }).then(r => r.json()).catch(() => ({ success: false })),
    ]);
    if (cRes.success) setCalendars(cRes.data.calendars);
    if (eRes.success) setEvents(eRes.data.events);
    if (gRes.success) setGoogleStatus(gRes.data);
  }
  useEffect(() => { load(); }, []);
  useEffect(() => { setMiniMonth(new Date(month.getFullYear(), month.getMonth(), 1)); }, [month]);
  useEffect(() => {
    if (searchParams.get("googleConnected") === "1") {
      setGoogleNotice("Google Calendar berhasil terhubung.");
    }
    if (searchParams.get("googleError") === "authorization_denied") {
      setGoogleNotice("Koneksi Google dibatalkan oleh pengguna.");
    }
  }, [searchParams]);

  async function createCalendar() {
    await fetch("/api/calendars", { method: "POST", headers: { "Content-Type": "application/json" }, credentials: "include", body: JSON.stringify({ name: "Kalender Saya", color: "#3b82f6" }) });
    load();
  }

  function openCreate(day = selectedDay || dateKey(new Date())) {
    setEditingEvent(null);
    setSaveError("");
    setSaving(false);
    setSelectedDay(day);
    setStartDate(day);
    setEndDate(day);
    setTitle("");
    setLocation("");
    setStartTime("09:00");
    setEndTime("10:00");
    setShowCreate(true);
  }

  function openEdit(event: CalendarEvent) {
    const start = new Date(event.startAt);
    const end = event.endAt ? new Date(event.endAt) : start;
    setEditingEvent(event);
    setSaveError("");
    setSaving(false);
    setTitle(event.title);
    setLocation(event.location || "");
    setStartDate(dateKey(start));
    setEndDate(dateKey(end));
    setStartTime(`${pad(start.getHours())}:${pad(start.getMinutes())}`);
    setEndTime(`${pad(end.getHours())}:${pad(end.getMinutes())}`);
    setShowCreate(true);
  }

  async function connectGoogle() {
    setConnectingGoogle(true);
    const res = await fetch("/api/calendar/google/connect", { credentials: "include" })
      .then(r => r.json())
      .catch(() => ({ success: false, error: "Gagal membuka Google OAuth" }));
    setConnectingGoogle(false);
    if (!res.success) {
      setSaveError(String(res.error || "Google OAuth belum dikonfigurasi"));
      return;
    }
    window.location.assign(res.data.authorizationUrl);
  }

  async function disconnectGoogle() {
    const res = await fetch("/api/calendar/google", { method: "DELETE", credentials: "include" }).then(r => r.json()).catch(() => ({ success: false }));
    if (res.success) load();
  }

  async function saveEvent() {
    if (saving) return;
    setSaveError("");

    if (!title.trim()) {
      setSaveError("Nama event wajib diisi");
      return;
    }
    if (!startDate || !endDate || !startTime || !endTime) {
      setSaveError("Tanggal dan jam mulai/selesai wajib diisi");
      return;
    }

    let calendarId = calendars[0]?.id;
    if (!calendarId) {
      const created = await fetch("/api/calendars", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        credentials: "include",
        body: JSON.stringify({ name: "Kalender Saya", color: "#3b82f6", timezone: "Asia/Jakarta" }),
      }).then(r => r.json()).catch(() => ({ success: false, error: "Gagal membuat kalender" }));
      if (!created.success) {
        setSaveError(String(created.error || "Gagal membuat kalender"));
        return;
      }
      calendarId = created.data.calendar.id;
      setCalendars(prev => [created.data.calendar, ...prev]);
    }

    const startAt = new Date(`${startDate}T${startTime}:00`).toISOString();
    const endAt = new Date(`${endDate}T${endTime}:00`).toISOString();
    if (Number.isNaN(new Date(startAt).getTime()) || Number.isNaN(new Date(endAt).getTime())) {
      setSaveError("Tanggal atau jam tidak valid");
      return;
    }
    if (new Date(endAt) < new Date(startAt)) {
      setSaveError("Tanggal/jam selesai tidak boleh mendahului mulai");
      return;
    }

    setSaving(true);
    const body = JSON.stringify({
      ...(editingEvent ? {} : { calendarId }),
      title: title.trim(),
      location: location.trim() || null,
      startAt,
      endAt,
      alarms: [],
      attendees: [],
    });

    const saved = await fetch(editingEvent ? `/api/calendar-events/${editingEvent.id}` : "/api/calendar-events", {
      method: editingEvent ? "PATCH" : "POST",
      headers: { "Content-Type": "application/json" },
      credentials: "include",
      body,
    }).then(r => r.json()).catch(() => ({ success: false, error: "Tidak dapat menyimpan event" }));

    setSaving(false);
    if (!saved.success) {
      setSaveError(String(saved.error || "Tidak dapat menyimpan event"));
      return;
    }

    setShowCreate(false);
    setEditingEvent(null);
    setSaveError("");
    setTitle("");
    setLocation("");
    await load();
  }

  async function deleteEvent() {
    if (!editingEvent) return;
    await fetch(`/api/calendar-events/${editingEvent.id}`, { method: "DELETE", credentials: "include" });
    setShowCreate(false); setEditingEvent(null); await load();
  }


  const days = useMemo(() => {
    const first = new Date(month.getFullYear(), month.getMonth(), 1);
    const start = new Date(first); start.setDate(first.getDate() - first.getDay());
    return Array.from({ length: 42 }, (_, i) => { const d = new Date(start); d.setDate(start.getDate()+i); return d; });
  }, [month]);

  const eventsByDay = useMemo(() => {
    const map: Record<string, Array<CalendarEvent & { segment: "start" | "middle" | "end" | "single" }>> = {};

    events.forEach((event) => {
      const start = new Date(event.startAt);
      const end = event.endAt ? new Date(event.endAt) : start;

      const cursor = new Date(start.getFullYear(), start.getMonth(), start.getDate());
      const last = new Date(end.getFullYear(), end.getMonth(), end.getDate());

      while (cursor <= last) {
        const key = dateKey(cursor);
        const segment = cursor.getTime() === new Date(start.getFullYear(), start.getMonth(), start.getDate()).getTime()
          ? (cursor.getTime() === last.getTime() ? "single" : "start")
          : (cursor.getTime() === last.getTime() ? "end" : "middle");
        (map[key] ||= []).push({ ...event, segment });
        cursor.setDate(cursor.getDate() + 1);
      }
    });

    return map;
  }, [events]);

  const monthName = month.toLocaleDateString("id-ID", { month: "long", year: "numeric" });

  return <div className={cn("h-screen flex flex-col", isDark ? "bg-[#0A0A0A] text-white" : "bg-[#f8fafc] text-slate-900")}>
    <Header title="Calendar" showActions={false} />
    {googleNotice && <div className={cn("mx-4 mt-3 rounded-lg border px-3 py-2 text-xs", googleNotice.includes("berhasil") ? "border-green-500/30 bg-green-500/10 text-green-500" : "border-amber-500/30 bg-amber-500/10 text-amber-500")}>{googleNotice}</div>}
    <div className="flex flex-1 overflow-hidden">
      <aside className={cn("w-60 border-r p-4 hidden md:flex flex-col", isDark ? "border-white/[0.06] bg-[#101010]" : "border-slate-200 bg-white")}>
        <button onClick={() => { openCreate(dateKey(new Date())); }} className="w-full h-11 rounded-xl bg-blue-600 hover:bg-blue-700 text-white font-medium flex items-center justify-center gap-2 transition-colors"><Plus className="w-4 h-4"/> Buat event</button>

        <div className={cn("mt-4 rounded-xl border p-2", isDark ? "border-white/[0.07] bg-white/[0.02]" : "border-slate-200 bg-slate-50/70")}> 
          <div className="flex items-center justify-between px-1 pb-1.5">
            <button type="button" onClick={() => setMonth(new Date(miniMonth.getFullYear(), miniMonth.getMonth(), 1))} className={cn("text-xs font-semibold", isDark ? "text-zinc-200" : "text-slate-800")}>{miniMonth.toLocaleDateString("id-ID", { month: "long", year: "numeric" })}</button>
            <div className="flex items-center gap-0.5">
              <button type="button" aria-label="Bulan sebelumnya" onClick={() => { const next = new Date(miniMonth.getFullYear(), miniMonth.getMonth() - 1, 1); setMiniMonth(next); setMonth(next); }} className={cn("w-7 h-7 rounded-md flex items-center justify-center", isDark ? "text-zinc-400 hover:bg-white/10 hover:text-white" : "text-slate-500 hover:bg-slate-200 hover:text-slate-900")}><ChevronLeft className="w-3.5 h-3.5"/></button>
              <button type="button" aria-label="Bulan berikutnya" onClick={() => { const next = new Date(miniMonth.getFullYear(), miniMonth.getMonth() + 1, 1); setMiniMonth(next); setMonth(next); }} className={cn("w-7 h-7 rounded-md flex items-center justify-center", isDark ? "text-zinc-400 hover:bg-white/10 hover:text-white" : "text-slate-500 hover:bg-slate-200 hover:text-slate-900")}><ChevronRight className="w-3.5 h-3.5"/></button>
            </div>
          </div>
          <div className="grid grid-cols-7 text-[9px] uppercase text-center opacity-50 pb-1">{["M","S","S","R","K","J","S"].map((d,i)=><span key={i}>{d}</span>)}</div>
          <div className="grid grid-cols-7 gap-y-0.5">
            {(() => {
              const first = new Date(miniMonth.getFullYear(), miniMonth.getMonth(), 1);
              const start = new Date(first); start.setDate(first.getDate() - first.getDay());
              const today = dateKey(new Date());
              return Array.from({ length: 42 }, (_, i) => {
                const d = new Date(start); d.setDate(start.getDate() + i);
                const key = dateKey(d);
                const inMonth = d.getMonth() === miniMonth.getMonth();
                return <button key={key} type="button" onClick={() => { setMonth(new Date(d.getFullYear(), d.getMonth(), 1)); setSelectedDay(key); openCreate(key); }} className={cn("mx-auto w-7 h-7 text-[10px] rounded-full flex items-center justify-center transition-colors", !inMonth && "opacity-30", key === today ? "bg-blue-600 text-white font-bold" : isDark ? "text-zinc-300 hover:bg-white/10 hover:text-white" : "text-slate-700 hover:bg-slate-200")}>{d.getDate()}</button>;
              });
            })()}
          </div>
        </div>
        <div className="mt-6">
          <div className="flex items-center justify-between mb-3"><span className="text-xs font-semibold uppercase tracking-wider opacity-60">Kalender</span>{calendars.length === 0 && <button onClick={createCalendar} className="text-xs text-blue-500">Tambah</button>}</div>
          {calendars.map(c => <label key={c.id} className="flex items-center gap-2 py-2 text-sm"><span className="w-3 h-3 rounded-full" style={{ background: c.color }}/>{c.name}</label>)}
          {calendars.length === 0 && <p className="text-xs opacity-50">Belum ada kalender. Klik Tambah.</p>}
        </div>

        <div className={cn("mt-6 rounded-xl border p-3", isDark ? "border-white/[0.07] bg-white/[0.025]" : "border-slate-200 bg-slate-50")}> 
          <div className="flex items-center gap-2 text-sm font-semibold"><Cloud className="w-4 h-4 text-blue-500"/>Google Calendar</div>
          {googleStatus?.connected ? (
            <>
              <p className="mt-2 text-xs opacity-65 truncate">{googleStatus.accountEmail || "Google terhubung"}</p>
              <div className="mt-3 grid grid-cols-2 gap-2">
                <button onClick={async () => { const r = await fetch('/api/calendar/google/sync', { method: 'POST', credentials: 'include' }).then(v => v.json()).catch(() => ({ success: false, error: 'Sync gagal' })); if (r.success) { setGoogleNotice(`Google sinkron: ${r.data.importedCalendars} kalender, ${r.data.importedEvents} event`); await load(); } else setSaveError(r.error || 'Sinkronisasi Google gagal'); }} className="h-9 rounded-lg bg-blue-600 hover:bg-blue-700 text-white text-xs font-medium flex items-center justify-center gap-1"><RefreshCw className="w-3 h-3"/>Sync Now</button>
                <button onClick={disconnectGoogle} className="h-9 rounded-lg border text-xs font-medium text-red-500 border-red-500/30 hover:bg-red-500/10">Putuskan</button>
              </div>
            </>
          ) : (
            <>
              <p className="mt-2 text-xs opacity-65">Sinkronkan event dengan akun Google.</p>
              <button onClick={connectGoogle} disabled={connectingGoogle || googleStatus?.configured === false} className="mt-3 w-full h-9 rounded-lg bg-blue-600 disabled:opacity-40 hover:bg-blue-700 text-white text-xs font-medium flex items-center justify-center gap-2">
                {connectingGoogle ? <RefreshCw className="w-3.5 h-3.5 animate-spin"/> : <Cloud className="w-3.5 h-3.5"/>}
                {googleStatus?.configured === false ? "OAuth belum disetel" : "Connect Google"}
              </button>
            </>
          )}
        </div>
      </aside>

      <main className="flex-1 min-w-0 flex flex-col">
        <div className={cn("h-16 px-4 md:px-6 flex items-center justify-between border-b", isDark ? "border-white/[0.06]" : "border-slate-200")}>
          <div className="flex items-center gap-2">
            <button onClick={() => setMonth(new Date(month.getFullYear(), month.getMonth()-1, 1))} className="w-9 h-9 rounded-lg border flex items-center justify-center"><ChevronLeft className="w-4 h-4"/></button>
            <button onClick={() => setMonth(new Date(month.getFullYear(), month.getMonth()+1, 1))} className="w-9 h-9 rounded-lg border flex items-center justify-center"><ChevronRight className="w-4 h-4"/></button>
            <button onClick={() => setMonth(new Date(new Date().getFullYear(), new Date().getMonth(), 1))} className="h-9 px-3 rounded-lg border text-xs font-medium">Hari ini</button>
          </div>
          <h1 className="text-lg md:text-xl font-semibold capitalize tracking-tight">{monthName}</h1>
          <button onClick={() => { openCreate(dateKey(new Date())); }} className="md:hidden w-10 h-10 rounded-xl bg-blue-600 text-white flex items-center justify-center"><Plus className="w-5 h-5"/></button>
          <div className="hidden md:block w-24" />
        </div>

        <div className="grid grid-cols-7 min-h-[28px] border-b text-[11px] uppercase tracking-widest opacity-60">
          {["Min","Sen","Sel","Rab","Kam","Jum","Sab"].map(d => <div key={d} className="text-center py-2">{d}</div>)}
        </div>
        <div className="grid grid-cols-7 flex-1 min-h-0">
          {days.map(day => {
            const key = dateKey(day); const inMonth = day.getMonth() === month.getMonth(); const today = key === dateKey(new Date());
            const dayEvents = eventsByDay[key] || [];
            return <div key={key} onClick={() => openCreate(key)} role="button" tabIndex={0} onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") openCreate(key); }} className={cn("relative min-h-[92px] border-r border-b p-1.5 md:p-2 text-left overflow-hidden transition-colors", isDark ? "border-white/[0.05] hover:bg-white/[0.025]" : "border-slate-200 hover:bg-slate-50", !inMonth && "opacity-35")}>
              <div className={cn("w-7 h-7 text-xs flex items-center justify-center rounded-full mb-1", today && "bg-blue-600 text-white font-semibold")}>{day.getDate()}</div>
              <div className="space-y-1">
                {dayEvents.slice(0, 3).map(e => {
                  const cal = calendars.find(c => c.id === e.calendarId);
                  const rounded = e.segment === "single" ? "rounded-md"
                    : e.segment === "start" ? "rounded-l-md rounded-r-none"
                    : e.segment === "end" ? "rounded-r-md rounded-l-none"
                    : "rounded-none";
                  const label = e.segment === "start" || e.segment === "single"
                    ? `${new Date(e.startAt).toLocaleTimeString("id-ID", { hour: "2-digit", minute: "2-digit" })} ${e.title}`
                    : e.segment === "end" ? `↳ ${e.title}` : e.title;
                  return <button key={`${e.id}-${key}`} type="button" title={e.title} onClick={(ev) => { ev.stopPropagation(); openEdit(e); }} className={`w-full truncate text-left text-[10px] md:text-xs px-1.5 py-1 text-white font-medium ${rounded}`} style={{ background: cal?.color || "#3b82f6" }}>{label}</button>;
                })}
                {dayEvents.length > 3 && <div className="text-[10px] opacity-60 px-1">+{dayEvents.length-3} lagi</div>}
              </div>
            </div>;
          })}
        </div>
      </main>
    </div>

    {showCreate && <div className="fixed inset-0 z-50 bg-black/50 flex items-center justify-center p-4" onMouseDown={(e) => { if(e.target === e.currentTarget) setShowCreate(false); }}>
      <div className={cn("w-full max-w-md rounded-2xl border p-5 shadow-2xl", isDark ? "bg-[#141414] border-white/[0.08]" : "bg-white border-slate-200")}>
        <div className="flex items-center justify-between mb-5"><h2 className="font-semibold">{editingEvent ? "Edit event" : "Event baru"}</h2><button onClick={() => setShowCreate(false)} className="w-9 h-9 rounded-lg flex items-center justify-center opacity-60 hover:opacity-100"><X className="w-4 h-4"/></button></div>
        <div className="space-y-3">
          <input autoFocus value={title} onChange={e => setTitle(e.target.value)} placeholder="Nama event" className={cn("w-full h-11 px-3 rounded-xl border text-sm", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/>
          <div className="grid grid-cols-2 gap-3">
            <label className="text-xs opacity-60">Tanggal mulai<input type="date" value={startDate} onChange={e=>{ setStartDate(e.target.value); if (!editingEvent) setEndDate(e.target.value); }} className={cn("mt-1 w-full h-10 rounded-lg border px-2", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/></label>
            <label className="text-xs opacity-60">Tanggal selesai<input type="date" value={endDate} min={startDate} onChange={e=>setEndDate(e.target.value)} className={cn("mt-1 w-full h-10 rounded-lg border px-2", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/></label>
          </div>
          <div className="grid grid-cols-2 gap-3"><label className="text-xs opacity-60">Jam mulai<div className="mt-1 flex items-center gap-2"><Clock className="w-4 h-4 opacity-50"/><input type="time" value={startTime} onChange={e=>setStartTime(e.target.value)} className={cn("h-10 flex-1 rounded-lg border px-2", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/></div></label>
          <label className="text-xs opacity-60">Jam selesai<div className="mt-1 flex items-center gap-2"><Clock className="w-4 h-4 opacity-50"/><input type="time" value={endTime} onChange={e=>setEndTime(e.target.value)} className={cn("h-10 flex-1 rounded-lg border px-2", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/></div></label></div>
          {saveError && <div role="alert" className="text-xs rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-red-500">{saveError}</div>}
          <label className="text-xs opacity-60">Lokasi<div className="mt-1 flex items-center gap-2"><MapPin className="w-4 h-4 opacity-50"/><input value={location} onChange={e=>setLocation(e.target.value)} placeholder="Rapat, Zoom, alamat…" className={cn("h-10 flex-1 rounded-lg border px-3 text-sm", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/></div></label>
          <div className="grid grid-cols-2 gap-3">
            {editingEvent && <button onClick={deleteEvent} className="h-11 mt-2 rounded-xl border border-red-500/30 text-red-500 hover:bg-red-500/10 font-medium">Hapus</button>}
            <button type="button" onClick={saveEvent} disabled={!title.trim() || saving} className={cn("h-11 mt-2 rounded-xl bg-blue-600 disabled:opacity-40 hover:bg-blue-700 text-white font-medium", !editingEvent && "col-span-2")}>{saving ? "Menyimpan…" : "Simpan event"}</button>
          </div>
        </div>
      </div>
    </div>}
  </div>;
}
