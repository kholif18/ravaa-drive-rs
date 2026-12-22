import { useEffect, useMemo, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { ChevronLeft, ChevronRight, Plus, Clock, MapPin, X, Cloud, RefreshCw, Bell, Pencil, Trash2 } from "lucide-react";
import { Header } from "@/components/layout/header";
import { useTheme } from "@/components/providers/theme-provider";
import { EventTimeGrid } from "@/components/calendar/time-grid";
import { cn } from "@/lib/utils";
import { ApiError, deleteJson, getJson, patchJson, postJson } from "@/lib/api";

interface CalendarInfo { id: string; name: string; color: string; timezone: string; isVisible: boolean; provider?: string }
interface CalendarEvent {
  id: string; calendarId: string; title: string; startAt: string; endAt: string | null;
  allDay: boolean; location: string | null; description: string | null;
  alarms?: Array<{ minutes: number; action: string }>;
  rrule?: string | null;
  /** Dari ekspansi backend: occurrence seri berulang. */
  recurring?: boolean;
  occurrenceStart?: string;
}

const pad = (n: number) => String(n).padStart(2, "0");
const dateKey = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth()+1)}-${pad(d.getDate())}`;

type ViewMode = "month" | "week" | "day";

/// Preset pengingat (menit sebelum event) — dipetakan ke {minutes, action}
/// saat menyimpan; sama seperti format API (`calendar_smoke`).
const ALARM_PRESETS = [
  { m: 0, label: "Tepat waktu" },
  { m: 5, label: "5 mnt" },
  { m: 10, label: "10 mnt" },
  { m: 15, label: "15 mnt" },
  { m: 30, label: "30 mnt" },
  { m: 60, label: "1 jam" },
  { m: 1440, label: "1 hari" },
];

function alarmLabel(m: number): string {
  if (m === 0) return "Tepat waktu";
  if (m < 60) return `${m} menit sebelum`;
  if (m < 1440) return `${m / 60} jam sebelum`;
  return `${m / 1440} hari sebelum`;
}

/// Label waktu lengkap untuk panel detail (id-ID).
function eventTimeLabel(ev: CalendarEvent): string {
  const s = new Date(ev.startAt);
  const e = ev.endAt ? new Date(ev.endAt) : null;
  const day = (d: Date) => d.toLocaleDateString("id-ID", { weekday: "long", day: "numeric", month: "long", year: "numeric" });
  const time = (d: Date) => d.toLocaleTimeString("id-ID", { hour: "2-digit", minute: "2-digit" });
  if (ev.allDay) {
    return e && dateKey(e) !== dateKey(s) ? `Sepanjang hari: ${day(s)} – ${day(e)}` : `Sepanjang hari, ${day(s)}`;
  }
  if (!e || dateKey(e) === dateKey(s)) {
    return `${day(s)}, ${time(s)}${e ? `–${time(e)}` : ""}`;
  }
  return `${day(s)}, ${time(s)} – ${day(e)}, ${time(e)}`;
}

export default function CalendarPage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const requestedDate = searchParams.get("date");
  const requested = requestedDate ? new Date(`${requestedDate}T12:00:00`) : null;
  const initialDate = requested && !Number.isNaN(requested.getTime()) ? requested : new Date();
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const [anchor, setAnchor] = useState(() => initialDate);
  const [view, setView] = useState<ViewMode>("month");
  const [miniMonth, setMiniMonth] = useState(() => new Date(initialDate.getFullYear(), initialDate.getMonth(), 1));
  const [calendars, setCalendars] = useState<CalendarInfo[]>([]);
  const [events, setEvents] = useState<CalendarEvent[]>([]);
  const [selectedDay, setSelectedDay] = useState<string | null>(requestedDate);
  const [detail, setDetail] = useState<CalendarEvent | null>(null);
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
  const [syncingGoogle, setSyncingGoogle] = useState(false);
  const [location, setLocation] = useState("");
  const [desc, setDesc] = useState("");
  const [alarmMinutes, setAlarmMinutes] = useState<number[]>([]);
  const [recurFreq, setRecurFreq] = useState("");
  const [recurCount, setRecurCount] = useState("");
  const [recurInit, setRecurInit] = useState<{ freq: string; count: string } | null>(null);
  const [formCalendarId, setFormCalendarId] = useState("");
  const [hiddenCalendarIds, setHiddenCalendarIds] = useState<Set<string>>(() => new Set());

  // Bulan yang sedang tampil diturunkan dari anchor (hari acak di bulan tsb)
  const month = useMemo(() => new Date(anchor.getFullYear(), anchor.getMonth(), 1), [anchor]);

  // Jendela fetch event: bulan sebelumnya + bulan tampil + berikutnya —
  // backend mengekspansi occurrence berulang hanya di dalam jendela ini.
  function eventWindow() {
    const y = anchor.getFullYear(), m = anchor.getMonth();
    return {
      from: new Date(y, m - 1, 1).toISOString(),
      to: new Date(y, m + 2, 1).toISOString(),
    };
  }

  async function loadEvents() {
    const { from, to } = eventWindow();
    try {
      const eRes = await getJson<{ data: { events: CalendarEvent[] } }>(
        `/api/calendar-events?from=${encodeURIComponent(from)}&to=${encodeURIComponent(to)}`
      );
      if (eRes) setEvents(eRes.data.events);
    } catch {}
  }

  async function load() {
    const [cRes, gRes] = await Promise.all([
      getJson<{ data: { calendars: CalendarInfo[] } }>("/api/calendars").catch(() => null),
      getJson<{ data: { configured: boolean; connected: boolean; accountEmail?: string | null } }>("/api/calendar/google/status").catch(() => null),
    ]);
    if (cRes) setCalendars(cRes.data.calendars);
    if (gRes) setGoogleStatus(gRes.data);
    await loadEvents();
  }
  useEffect(() => { load(); }, []);
  useEffect(() => { void loadEvents(); }, [month]);
  useEffect(() => { setMiniMonth(new Date(anchor.getFullYear(), anchor.getMonth(), 1)); }, [anchor]);
  useEffect(() => {
    const connected = searchParams.get("googleConnected") === "1";
    const denied = searchParams.get("googleError") === "authorization_denied";
    if (!connected && !denied) return;
    setGoogleNotice(
      connected
        ? "Google Calendar berhasil terhubung."
        : "Koneksi Google dibatalkan oleh pengguna.",
    );
    // Bersihkan param dari URL agar banner tidak muncul lagi di
    // kunjungan berikutnya ke halaman ini.
    const next = new URLSearchParams(searchParams);
    next.delete("googleConnected");
    next.delete("googleError");
    setSearchParams(next, { replace: true });
  }, [searchParams, setSearchParams]);

  // Banner Google hilang sendiri setelah 6 detik (atau via tombol ×).
  useEffect(() => {
    if (!googleNotice) return;
    const t = setTimeout(() => setGoogleNotice(""), 6000);
    return () => clearTimeout(t);
  }, [googleNotice]);

  async function createCalendar() {
    await postJson("/api/calendars", { name: "Kalender Saya", color: "#3b82f6" }).catch(() => undefined);
    load();
  }

  function openCreate(day = selectedDay || dateKey(new Date()), time?: string) {
    setEditingEvent(null);
    setSaveError("");
    setSaving(false);
    setSelectedDay(day);
    setStartDate(day);
    setEndDate(day);
    setTitle("");
    setLocation("");
    setDesc("");
    setAlarmMinutes([]);
    setRecurFreq("");
    setRecurCount("");
    setRecurInit(null);
    setFormCalendarId(calendars[0]?.id ?? "");
    setStartTime(time || "09:00");
    if (time) {
      const h = parseInt(time, 10);
      setEndTime(h >= 23 ? "23:59" : `${pad(h + 1)}:00`);
    } else {
      setEndTime("10:00");
    }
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
    setDesc(event.description || "");
    setAlarmMinutes((event.alarms || []).map(a => a.minutes));
    const freq = /FREQ=([A-Z]+)/.exec(event.rrule || "")?.[1] || "";
    const count = /COUNT=(\d+)/.exec(event.rrule || "")?.[1] || "";
    setRecurFreq(freq);
    setRecurCount(count);
    setRecurInit(freq || count ? { freq, count } : null);
    setFormCalendarId(event.calendarId);
    setStartDate(dateKey(start));
    setEndDate(dateKey(end));
    setStartTime(`${pad(start.getHours())}:${pad(start.getMinutes())}`);
    setEndTime(`${pad(end.getHours())}:${pad(end.getMinutes())}`);
    setShowCreate(true);
  }

  async function connectGoogle() {
    setConnectingGoogle(true);
    try {
      const res = await getJson<{ data: { authorizationUrl: string } }>("/api/calendar/google/connect");
      setConnectingGoogle(false);
      if (!res) {
        setSaveError("Google OAuth belum dikonfigurasi");
        return;
      }
      window.location.assign(res.data.authorizationUrl);
    } catch (e: any) {
      setConnectingGoogle(false);
      setSaveError(String(e instanceof ApiError ? e.message : "Gagal membuka Google OAuth"));
    }
  }

  async function handleSyncGoogle() {
    if (syncingGoogle) return;
    setSyncingGoogle(true);
    setSaveError("");
    try {
      const r = await postJson<{ data: { importedCalendars: number; importedEvents: number } }>('/api/calendar/google/sync', {});
      setGoogleNotice(`Google sinkron: ${r.data.importedCalendars} kalender, ${r.data.importedEvents} event`);
      await load();
    } catch (e: any) {
      setSaveError(e instanceof ApiError ? e.message : 'Sync gagal');
    } finally {
      setSyncingGoogle(false);
    }
  }

  async function disconnectGoogle() {
    try {
      await deleteJson("/api/calendar/google");
      load();
    } catch {}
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

    let calendarId = editingEvent ? editingEvent.calendarId : (formCalendarId || calendars[0]?.id);
    if (!calendarId) {
      try {
        const created = await postJson<{ data: { calendar: CalendarInfo } }>("/api/calendars", { name: "Kalender Saya", color: "#3b82f6", timezone: "Asia/Jakarta" });
        calendarId = created.data.calendar.id;
        setCalendars(prev => [created.data.calendar, ...prev]);
      } catch (e: any) {
        setSaveError(String(e instanceof ApiError ? e.message : "Gagal membuat kalender"));
        return;
      }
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
    const body = {
      ...(editingEvent ? {} : { calendarId }),
      title: title.trim(),
      // String kosong (bukan null) saat edit — backend memakai COALESCE,
      // null berarti "biarkan nilai lama" sehingga hapus deskripsi tidak terpakai.
      description: desc.trim(),
      location: location.trim() || null,
      startAt,
      endAt,
      alarms: alarmMinutes.map(m => ({ minutes: m, action: "DISPLAY" })),
      // Recurrence: freq/count tak berubah saat edit → kirim rrule asli
      // utuh (bagian kompleks seperti BYDAY tidak hilang); baru/diubah →
      // rakit dari form; dikosongkan → "" menghapus seri (PATCH COALESCE).
      rrule: (() => {
        const countNum = parseInt(recurCount, 10);
        const built = recurFreq
          ? `FREQ=${recurFreq}${countNum > 0 ? `;COUNT=${countNum}` : ""}`
          : null;
        if (editingEvent && recurInit && recurFreq === recurInit.freq && recurCount === recurInit.count) {
          return editingEvent.rrule ?? null;
        }
        return editingEvent ? (built ?? "") : built;
      })(),
      attendees: [],
    };

    try {
      if (editingEvent) {
        await patchJson(`/api/calendar-events/${editingEvent.id}`, body);
      } else {
        await postJson("/api/calendar-events", body);
      }
    } catch (e: any) {
      setSaving(false);
      setSaveError(String(e instanceof ApiError ? e.message : "Tidak dapat menyimpan event"));
      return;
    }

    setSaving(false);

    setShowCreate(false);
    setEditingEvent(null);
    setSaveError("");
    setTitle("");
    setLocation("");
    await load();
  }

  async function deleteEvent(id: string) {
    await deleteJson(`/api/calendar-events/${id}`).catch(() => undefined);
    setShowCreate(false); setEditingEvent(null); setDetail(null); await load();
  }


  const days = useMemo(() => {
    const first = new Date(month.getFullYear(), month.getMonth(), 1);
    const start = new Date(first); start.setDate(first.getDate() - first.getDay());
    return Array.from({ length: 42 }, (_, i) => { const d = new Date(start); d.setDate(start.getDate()+i); return d; });
  }, [month]);

  const eventsByDay = useMemo(() => {
    const map: Record<string, Array<CalendarEvent & { segment: "start" | "middle" | "end" | "single" }>> = {};

    events.forEach((event) => {
      if (hiddenCalendarIds.has(event.calendarId)) return;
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
  }, [events, hiddenCalendarIds]);

  const weekStart = useMemo(() => {
    const d = new Date(anchor);
    d.setDate(d.getDate() - d.getDay());
    d.setHours(0, 0, 0, 0);
    return d;
  }, [anchor]);
  const weekDays = useMemo(
    () => Array.from({ length: 7 }, (_, i) => { const d = new Date(weekStart); d.setDate(weekStart.getDate() + i); return d; }),
    [weekStart],
  );

  /// Event + warna kalender untuk time grid (minggu/hari)
  const gridEvents = useMemo(
    () =>
      events
        .filter(e => !hiddenCalendarIds.has(e.calendarId))
        .map(e => ({ ...e, color: calendars.find(c => c.id === e.calendarId)?.color || "#3b82f6" })),
    [events, calendars, hiddenCalendarIds],
  );

  /// Navigasi prev/next menyesuaikan tampilan aktif.
  function nav(dir: 1 | -1) {
    if (view === "month") {
      setAnchor(new Date(anchor.getFullYear(), anchor.getMonth() + dir, 1));
    } else {
      const d = new Date(anchor);
      d.setDate(d.getDate() + dir * (view === "week" ? 7 : 1));
      setAnchor(d);
    }
  }

  /// Judul header: nama bulan / rentang minggu / tanggal hari.
  function rangeTitle(): string {
    if (view === "month") return month.toLocaleDateString("id-ID", { month: "long", year: "numeric" });
    if (view === "week") {
      const a = weekDays[0];
      const b = weekDays[6];
      const sameMonth = a.getMonth() === b.getMonth() && a.getFullYear() === b.getFullYear();
      return sameMonth
        ? `${a.getDate()}–${b.getDate()} ${b.toLocaleDateString("id-ID", { month: "long", year: "numeric" })}`
        : `${a.getDate()} ${a.toLocaleDateString("id-ID", { month: "short" })} – ${b.getDate()} ${b.toLocaleDateString("id-ID", { month: "short", year: "numeric" })}`;
    }
    return anchor.toLocaleDateString("id-ID", { weekday: "long", day: "numeric", month: "long", year: "numeric" });
  }

  return <div className={cn("h-screen flex flex-col", isDark ? "bg-[#0A0A0A] text-white" : "bg-[#f8fafc] text-slate-900")}>
    <Header title="Calendar" showActions={false} />
    {googleNotice && (
      <div className={cn("mx-4 mt-3 rounded-lg border px-3 py-2 text-xs flex items-center gap-2", googleNotice.includes("berhasil") ? "border-green-500/30 bg-green-500/10 text-green-500" : "border-amber-500/30 bg-amber-500/10 text-amber-500")}>
        <span className="flex-1">{googleNotice}</span>
        <button type="button" aria-label="Tutup pemberitahuan" onClick={() => setGoogleNotice("")} className="shrink-0 rounded p-0.5 opacity-70 hover:opacity-100 transition-opacity">
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
    )}
    <div className="flex flex-1 overflow-hidden">
      <aside className={cn("w-60 border-r p-4 hidden md:flex flex-col", isDark ? "border-white/[0.06] bg-[#101010]" : "border-slate-200 bg-white")}>
        <button onClick={() => { openCreate(dateKey(new Date())); }} className="w-full h-11 rounded-xl bg-blue-600 hover:bg-blue-700 text-white font-medium flex items-center justify-center gap-2 transition-colors"><Plus className="w-4 h-4"/> Buat event</button>

        <div className={cn("mt-4 rounded-xl border p-2", isDark ? "border-white/[0.07] bg-white/[0.02]" : "border-slate-200 bg-slate-50/70")}> 
          <div className="flex items-center justify-between px-1 pb-1.5">
            <button type="button" onClick={() => setAnchor(new Date(miniMonth.getFullYear(), miniMonth.getMonth(), 1))} className={cn("text-xs font-semibold", isDark ? "text-zinc-200" : "text-slate-800")}>{miniMonth.toLocaleDateString("id-ID", { month: "long", year: "numeric" })}</button>
            <div className="flex items-center gap-0.5">
              <button type="button" aria-label="Bulan sebelumnya" onClick={() => { const next = new Date(miniMonth.getFullYear(), miniMonth.getMonth() - 1, 1); setMiniMonth(next); setAnchor(next); }} className={cn("w-7 h-7 rounded-md flex items-center justify-center", isDark ? "text-zinc-400 hover:bg-white/10 hover:text-white" : "text-slate-500 hover:bg-slate-200 hover:text-slate-900")}><ChevronLeft className="w-3.5 h-3.5"/></button>
              <button type="button" aria-label="Bulan berikutnya" onClick={() => { const next = new Date(miniMonth.getFullYear(), miniMonth.getMonth() + 1, 1); setMiniMonth(next); setAnchor(next); }} className={cn("w-7 h-7 rounded-md flex items-center justify-center", isDark ? "text-zinc-400 hover:bg-white/10 hover:text-white" : "text-slate-500 hover:bg-slate-200 hover:text-slate-900")}><ChevronRight className="w-3.5 h-3.5"/></button>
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
                return <button key={key} type="button" onClick={() => { setAnchor(new Date(d.getFullYear(), d.getMonth(), d.getDate())); setSelectedDay(key); openCreate(key); }} className={cn("mx-auto w-7 h-7 text-[10px] rounded-full flex items-center justify-center transition-colors", !inMonth && "opacity-30", key === today ? "bg-blue-600 text-white font-bold" : isDark ? "text-zinc-300 hover:bg-white/10 hover:text-white" : "text-slate-700 hover:bg-slate-200")}>{d.getDate()}</button>;
              });
            })()}
          </div>
        </div>
        <div className="mt-6">
          <div className="flex items-center justify-between mb-3"><span className="text-xs font-semibold uppercase tracking-wider opacity-60">Kalender</span>{calendars.length === 0 && <button onClick={createCalendar} className="text-xs text-blue-500">Tambah</button>}</div>
          {calendars.map(c => (
            <label key={c.id} className="flex items-center gap-2 py-2 text-sm cursor-pointer">
              <input
                type="checkbox"
                checked={!hiddenCalendarIds.has(c.id)}
                onChange={() =>
                  setHiddenCalendarIds(prev => {
                    const next = new Set(prev);
                    if (next.has(c.id)) next.delete(c.id); else next.add(c.id);
                    return next;
                  })
                }
                className="accent-blue-600"
              />
              <span className="w-3 h-3 rounded-full shrink-0" style={{ background: c.color }}/>
              <span className={cn("truncate", hiddenCalendarIds.has(c.id) && "opacity-45")}>{c.name}</span>
            </label>
          ))}
          {calendars.length === 0 && <p className="text-xs opacity-50">Belum ada kalender. Klik Tambah.</p>}
        </div>

        <div className={cn("mt-6 rounded-xl border p-3", isDark ? "border-white/[0.07] bg-white/[0.025]" : "border-slate-200 bg-slate-50")}> 
          <div className="flex items-center gap-2 text-sm font-semibold"><Cloud className="w-4 h-4 text-blue-500"/>Google Calendar</div>
          {googleStatus?.connected ? (
            <>
              <p className="mt-2 text-xs opacity-65 truncate">{googleStatus.accountEmail || "Google terhubung"}</p>
              <div className="mt-3 grid grid-cols-2 gap-2">
                <button onClick={handleSyncGoogle} disabled={syncingGoogle} className="h-9 rounded-lg bg-blue-600 hover:bg-blue-700 disabled:opacity-60 text-white text-xs font-medium flex items-center justify-center gap-1"><RefreshCw className={cn("w-3 h-3", syncingGoogle && "animate-spin")}/>{syncingGoogle ? "Syncing…" : "Sync Now"}</button>
                <button onClick={disconnectGoogle} disabled={syncingGoogle} className="h-9 rounded-lg border text-xs font-medium text-red-500 border-red-500/30 hover:bg-red-500/10 disabled:opacity-40">Putuskan</button>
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
        <div className={cn("h-16 px-3 md:px-6 flex items-center justify-between gap-2 border-b", isDark ? "border-white/[0.06]" : "border-slate-200")}>
          <div className="flex shrink-0 items-center gap-2">
            <button onClick={() => nav(-1)} aria-label="Sebelumnya" className="w-9 h-9 rounded-lg border flex items-center justify-center"><ChevronLeft className="w-4 h-4"/></button>
            <button onClick={() => nav(1)} aria-label="Berikutnya" className="w-9 h-9 rounded-lg border flex items-center justify-center"><ChevronRight className="w-4 h-4"/></button>
            <button onClick={() => setAnchor(new Date())} className="hidden sm:block h-9 px-3 rounded-lg border text-xs font-medium">Hari ini</button>
          </div>
          <h1 className="min-w-0 flex-1 truncate text-center text-sm md:text-xl font-semibold capitalize tracking-tight">{rangeTitle()}</h1>
          <div className="flex shrink-0 items-center gap-2">
            <div className={cn("flex overflow-hidden rounded-lg border text-xs font-medium", isDark ? "border-white/[0.08]" : "border-slate-200")}>
              {(["month", "week", "day"] as const).map(v => (
                <button key={v} type="button" onClick={() => setView(v)} aria-pressed={view === v}
                  className={cn("h-8 px-2 sm:px-3 transition-colors", view === v ? "bg-blue-600 text-white" : isDark ? "text-zinc-400 hover:bg-white/10 hover:text-white" : "text-slate-600 hover:bg-slate-100")}>
                  {{ month: "Bulan", week: "Minggu", day: "Hari" }[v]}
                </button>
              ))}
            </div>
            <button onClick={() => { openCreate(dateKey(new Date())); }} className="md:hidden w-10 h-10 rounded-xl bg-blue-600 text-white flex items-center justify-center"><Plus className="w-5 h-5"/></button>
          </div>
        </div>

        {view === "month" && <>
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
                  return <button key={`${e.id}-${key}`} type="button" title={e.title} onClick={(ev) => { ev.stopPropagation(); setDetail(e); }} className={`w-full truncate text-left text-[10px] md:text-xs px-1.5 py-1 text-white font-medium ${rounded}`} style={{ background: cal?.color || "#3b82f6" }}>{label}</button>;
                })}
                {dayEvents.length > 3 && <div className="text-[10px] opacity-60 px-1">+{dayEvents.length-3} lagi</div>}
              </div>
            </div>;
          })}
        </div>
        </>}
        {view !== "month" && (
          <EventTimeGrid
            days={view === "week" ? weekDays : [anchor]}
            events={gridEvents}
            isDark={isDark}
            onSelect={(e) => setDetail(events.find(x => x.id === e.id) ?? null)}
            onCreateAt={(d, h) => openCreate(dateKey(d), `${pad(h)}:00`)}
          />
        )}
      </main>
    </div>

    {showCreate && <div className="fixed inset-0 z-50 bg-black/50 flex items-center justify-center p-4" onMouseDown={(e) => { if(e.target === e.currentTarget) setShowCreate(false); }}>
      <div className={cn("w-full max-w-md rounded-2xl border p-5 shadow-2xl", isDark ? "bg-[#141414] border-white/[0.08]" : "bg-white border-slate-200")}>
        <div className="flex items-center justify-between mb-5"><h2 className="font-semibold">{editingEvent ? "Edit event" : "Event baru"}</h2><button onClick={() => setShowCreate(false)} className="w-9 h-9 rounded-lg flex items-center justify-center opacity-60 hover:opacity-100"><X className="w-4 h-4"/></button></div>
        <div className="space-y-3">
          <input autoFocus value={title} onChange={e => setTitle(e.target.value)} placeholder="Nama event" className={cn("w-full h-11 px-3 rounded-xl border text-sm", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/>
          {!editingEvent ? (
            <label className="text-xs opacity-60">Kalender
              <select value={formCalendarId} onChange={e=>setFormCalendarId(e.target.value)} className={cn("mt-1 w-full h-10 rounded-lg border px-2 text-sm", isDark ? "bg-[#0A0A0A] border-white/[0.08] [color-scheme:dark]" : "bg-slate-50 border-slate-200")}>
                {calendars.map(c => (
                  <option key={c.id} value={c.id}>{c.name}{c.provider === "google" ? " (Google)" : ""}</option>
                ))}
              </select>
            </label>
          ) : (
            <p className="text-xs opacity-60">Kalender: {calendars.find(c => c.id === editingEvent.calendarId)?.name || "—"}</p>
          )}
          <div className="grid grid-cols-2 gap-3">
            <label className="text-xs opacity-60">Tanggal mulai<input type="date" value={startDate} onChange={e=>{ setStartDate(e.target.value); if (!editingEvent) setEndDate(e.target.value); }} className={cn("mt-1 w-full h-10 rounded-lg border px-2", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/></label>
            <label className="text-xs opacity-60">Tanggal selesai<input type="date" value={endDate} min={startDate} onChange={e=>setEndDate(e.target.value)} className={cn("mt-1 w-full h-10 rounded-lg border px-2", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/></label>
          </div>
          <div className="grid grid-cols-2 gap-3"><label className="text-xs opacity-60">Jam mulai<div className="mt-1 flex items-center gap-2"><Clock className="w-4 h-4 opacity-70"/><input type="time" value={startTime} onChange={e=>setStartTime(e.target.value)} className={cn("h-10 flex-1 rounded-lg border px-2", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/></div></label>
          <label className="text-xs opacity-60">Jam selesai<div className="mt-1 flex items-center gap-2"><Clock className="w-4 h-4 opacity-70"/><input type="time" value={endTime} onChange={e=>setEndTime(e.target.value)} className={cn("h-10 flex-1 rounded-lg border px-2", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/></div></label></div>
          {saveError && <div role="alert" className="text-xs rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-red-500">{saveError}</div>}
          <label className="text-xs opacity-60">Lokasi<div className="mt-1 flex items-center gap-2"><MapPin className="w-4 h-4 opacity-70"/><input value={location} onChange={e=>setLocation(e.target.value)} placeholder="Rapat, Zoom, alamat…" className={cn("h-10 flex-1 rounded-lg border px-3 text-sm", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/></div></label>
          <label className="text-xs opacity-60">Deskripsi<textarea value={desc} onChange={e=>setDesc(e.target.value)} rows={2} placeholder="Catatan, agenda, tautan…" className={cn("mt-1 w-full resize-none rounded-xl border px-3 py-2 text-sm", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")}/></label>
          <label className="text-xs opacity-60">Berulang
            <div className="mt-1 flex items-center gap-2">
              <select value={recurFreq} onChange={e=>setRecurFreq(e.target.value)} className={cn("h-10 flex-1 rounded-lg border px-3 text-sm", isDark ? "bg-[#0A0A0A] border-white/[0.08] [color-scheme:dark]" : "bg-slate-50 border-slate-200")}>
                <option value="">Tidak berulang</option>
                <option value="DAILY">Harian</option>
                <option value="WEEKLY">Mingguan</option>
                <option value="MONTHLY">Bulanan</option>
                <option value="YEARLY">Tahunan</option>
              </select>
              {recurFreq && (
                <input type="number" min="1" value={recurCount} onChange={e=>setRecurCount(e.target.value)} placeholder="Tanpa batas" className={cn("h-10 w-32 rounded-lg border px-3 text-sm", isDark ? "bg-[#0A0A0A] border-white/[0.08]" : "bg-slate-50 border-slate-200")} />
              )}
            </div>
            {!!recurFreq && <span className="text-[11px] opacity-50">Jumlah occurrence — kosongkan untuk tanpa batas. Mengubah satu occurrence akan mengubah seluruh seri.</span>}
          </label>
          <div className="text-xs opacity-60">
            <span className="flex items-center gap-1.5"><Bell className="w-3.5 h-3.5 opacity-70"/>Pengingat</span>
            <div className="mt-1.5 flex flex-wrap gap-1.5">
              {ALARM_PRESETS.map(p => {
                const on = alarmMinutes.includes(p.m);
                return <button key={p.m} type="button" aria-pressed={on}
                  onClick={() => setAlarmMinutes(prev => on ? prev.filter(x => x !== p.m) : [...prev, p.m].sort((a, b) => a - b))}
                  className={cn("h-7 rounded-full border px-2.5 text-[11px] font-medium transition-colors",
                    on ? "border-blue-500 bg-blue-500/15 text-blue-500"
                       : isDark ? "border-white/[0.1] text-zinc-400 hover:border-white/25" : "border-slate-200 text-slate-600 hover:border-slate-300")}>
                  {p.label}
                </button>;
              })}
            </div>
          </div>
          <div className="grid grid-cols-2 gap-3">
            {editingEvent && <button onClick={() => deleteEvent(editingEvent.id)} className="h-11 mt-2 rounded-xl border border-red-500/30 text-red-500 hover:bg-red-500/10 font-medium">Hapus</button>}
            <button type="button" onClick={saveEvent} disabled={!title.trim() || saving} className={cn("h-11 mt-2 rounded-xl bg-blue-600 disabled:opacity-40 hover:bg-blue-700 text-white font-medium", !editingEvent && "col-span-2")}>{saving ? "Menyimpan…" : "Simpan event"}</button>
          </div>
        </div>
      </div>
    </div>}

    {detail && (() => {
      const cal = calendars.find(c => c.id === detail.calendarId);
      const alarmList = (detail.alarms || []).map(a => a.minutes);
      return (
        <div className="fixed inset-0 z-50 bg-black/50 flex items-center justify-center p-4" data-modal-overlay="true" onMouseDown={(e) => { if (e.target === e.currentTarget) setDetail(null); }}>
          <div className={cn("w-full max-w-md rounded-2xl border p-5 shadow-2xl", isDark ? "bg-[#141414] border-white/[0.08]" : "bg-white border-slate-200")}>
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-center gap-2 min-w-0 text-xs">
                <span className="w-3 h-3 shrink-0 rounded-full" style={{ background: cal?.color || "#3b82f6" }} />
                <span className="truncate opacity-70">{cal?.name || "Kalender"}</span>
              </div>
              <button onClick={() => setDetail(null)} aria-label="Tutup" className="-mt-1 -mr-1 w-8 h-8 shrink-0 rounded-lg flex items-center justify-center opacity-60 hover:opacity-100"><X className="w-4 h-4"/></button>
            </div>
            <h2 className="mt-2 text-lg font-semibold leading-snug">{detail.title}</h2>
            <div className="mt-3 space-y-2 text-sm">
              <div className="flex items-start gap-2.5"><Clock className="w-4 h-4 mt-0.5 shrink-0 opacity-70"/><span>{eventTimeLabel(detail)}</span></div>
              {detail.location && <div className="flex items-start gap-2.5"><MapPin className="w-4 h-4 mt-0.5 shrink-0 opacity-70"/><span>{detail.location}</span></div>}
              {alarmList.length > 0 && <div className="flex items-start gap-2.5"><Bell className="w-4 h-4 mt-0.5 shrink-0 opacity-70"/><span>Pengingat: {alarmList.map(alarmLabel).join(", ")}</span></div>}
              {detail.description && <p className="whitespace-pre-wrap opacity-80" style={{ paddingLeft: "1.625rem" }}>{detail.description}</p>}
            </div>
            <div className="mt-5 flex gap-2">
              <button onClick={() => { const ev = detail; setDetail(null); openEdit(ev); }} className="flex-1 h-10 rounded-xl border text-sm font-medium flex items-center justify-center gap-2 hover:bg-white/5 dark:hover:bg-white/10"><Pencil className="w-4 h-4"/>Edit</button>
              <button onClick={async () => { if (window.confirm("Hapus event ini?")) await deleteEvent(detail.id); }} className="h-10 px-4 rounded-xl border border-red-500/30 text-red-500 text-sm font-medium hover:bg-red-500/10 flex items-center gap-2"><Trash2 className="w-4 h-4"/>Hapus</button>
            </div>
          </div>
        </div>
      );
    })()}
  </div>;
}
