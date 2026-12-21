//! Time grid untuk tampilan minggu & hari — slot 24 jam (48px/jam),
//! chip event diposisikan berdasarkan jam mulai, dan layout kolom untuk
//! event yang tumpang tindih (greedy interval partitioning).
//!
//! Event all-day dirender terpisah di baris atas; event non-all-day yang
//! membentang beberapa hari di-clamp ke rentang hari yang sedang tampil.

import { useEffect, useRef } from "react";
import { cn } from "@/lib/utils";

export interface GridEvent {
  id: string;
  title: string;
  startAt: string;
  endAt: string | null;
  allDay: boolean;
  color: string;
}

interface LaidEvent {
  ev: GridEvent;
  s: number;
  e: number;
  col: number;
  cols: number;
}

const HOUR_PX = 48;
const MIN_EVENT_PX = 18;

const pad = (n: number) => String(n).padStart(2, "0");
const dayKey = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;

/// Event menempati hari `day`? (all-day: rentang tanggal; multi-hari: overlap)
function occupiesDay(ev: GridEvent, day: Date): boolean {
  const s = new Date(ev.startAt).getTime();
  const e = ev.endAt ? new Date(ev.endAt).getTime() : s;
  const ds = new Date(day);
  ds.setHours(0, 0, 0, 0);
  const de = new Date(ds);
  de.setDate(ds.getDate() + 1);
  return s < de.getTime() && e >= ds.getTime();
}

/// Susun event satu hari ke kolom-kolom: greedy per klaster (event yang
/// saling beririsan berbagi lebar, klaster terpisah lebar penuh).
function layoutEvents(items: Array<{ ev: GridEvent; s: number; e: number }>): LaidEvent[] {
  const sorted = [...items].sort((a, b) => a.s - b.s || b.e - a.e);
  const out: LaidEvent[] = [];
  let cluster: Array<{ ev: GridEvent; s: number; e: number; col: number }> = [];
  let colEnds: number[] = [];
  let clusterEnd = Number.NEGATIVE_INFINITY;

  const flush = () => {
    const cols = Math.max(colEnds.length, 1);
    for (const it of cluster) out.push({ ...it, cols });
    cluster = [];
    colEnds = [];
    clusterEnd = Number.NEGATIVE_INFINITY;
  };

  for (const it of sorted) {
    if (cluster.length && it.s >= clusterEnd) flush();
    let col = colEnds.findIndex((end) => end <= it.s);
    if (col === -1) {
      col = colEnds.length;
      colEnds.push(it.e);
    } else {
      colEnds[col] = it.e;
    }
    cluster.push({ ...it, col });
    clusterEnd = Math.max(clusterEnd, it.e);
  }
  if (cluster.length) flush();
  return out;
}

interface Props {
  /// 7 tanggal (minggu) atau 1 tanggal (hari)
  days: Date[];
  events: GridEvent[];
  isDark: boolean;
  onSelect: (ev: GridEvent) => void;
  onCreateAt?: (day: Date, hour: number) => void;
}

export function EventTimeGrid({ days, events, isDark, onSelect, onCreateAt }: Props) {
  const scroller = useRef<HTMLDivElement>(null);

  // Mulai tampil dari jam 07:00 (jam kerja) — hanya saat struktur berubah.
  useEffect(() => {
    if (scroller.current) scroller.current.scrollTop = 7 * HOUR_PX;
  }, [days.length]);

  const template = `52px repeat(${days.length}, minmax(0, 1fr))`;
  const lineColor = isDark ? "rgba(255,255,255,0.06)" : "rgba(15,23,42,0.08)";
  const borderCls = isDark ? "border-white/[0.06]" : "border-slate-200";
  const now = new Date();

  return (
    <div className="flex-1 min-h-0 flex flex-col">
      {/* Header hari */}
      <div className="grid border-b" style={{ gridTemplateColumns: template }}>
        <div className={cn("border-r", borderCls)} />
        {days.map((d) => {
          const today = dayKey(d) === dayKey(now);
          return (
            <div key={dayKey(d)} className={cn("border-r px-1 py-1.5 text-center last:border-r-0", borderCls)}>
              <div className="text-[10px] uppercase opacity-60">
                {d.toLocaleDateString("id-ID", { weekday: "short" })}
              </div>
              <div
                className={cn(
                  "mx-auto mt-0.5 flex h-7 w-7 items-center justify-center rounded-full text-sm",
                  today && "bg-blue-600 font-semibold text-white",
                )}
              >
                {d.getDate()}
              </div>
            </div>
          );
        })}
      </div>

      {/* Baris sepanjang hari (event all-day / lintas hari) */}
      <div className="grid border-b" style={{ gridTemplateColumns: template }}>
        <div className={cn("border-r px-1 py-1 text-[9px] uppercase opacity-50", borderCls)}>All day</div>
        {days.map((d) => (
          <div key={dayKey(d)} className={cn("min-h-[26px] space-y-0.5 border-r p-0.5 last:border-r-0", borderCls)}>
            {events
              .filter((e) => e.allDay && occupiesDay(e, d))
              .map((e) => (
                <button
                  key={`${e.id}-${e.startAt}`}
                  type="button"
                  title={e.title}
                  onClick={() => onSelect(e)}
                  className="block w-full truncate rounded px-1 py-0.5 text-left text-[10px] font-medium text-white"
                  style={{ background: e.color }}
                >
                  {e.title}
                </button>
              ))}
          </div>
        ))}
      </div>

      {/* Grid jam (scroll vertikal) */}
      <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto">
        <div className="grid relative" style={{ gridTemplateColumns: template, height: 24 * HOUR_PX }}>
          {/* Kolom label jam */}
          <div className={cn("relative border-r", borderCls)}>
            {Array.from({ length: 24 }, (_, h) => (
              <div
                key={h}
                className="absolute right-2 text-[10px] opacity-50"
                style={{ top: h * HOUR_PX, transform: "translateY(-50%)" }}
              >
                {pad(h)}:00
              </div>
            ))}
          </div>

          {days.map((day) => {
            const dayStart = new Date(day);
            dayStart.setHours(0, 0, 0, 0);
            const dayEnd = new Date(dayStart);
            dayEnd.setDate(dayStart.getDate() + 1);

            const items = events
              .filter((e) => !e.allDay)
              .map((e) => {
                const rawStart = new Date(e.startAt).getTime();
                const rawEnd = e.endAt
                  ? new Date(e.endAt).getTime()
                  : new Date(e.startAt).getTime() + 30 * 60_000;
                return {
                  ev: e,
                  s: Math.max(rawStart, dayStart.getTime()),
                  e: Math.min(rawEnd, dayEnd.getTime()),
                };
              })
              .filter((x) => x.e > x.s);

            const laid = layoutEvents(items);
            const isToday = dayKey(day) === dayKey(now);
            const nowTop = isToday
              ? ((now.getHours() * 60 + now.getMinutes()) * HOUR_PX) / 60
              : null;

            return (
              <div
                key={dayKey(day)}
                className={cn(
                  "relative border-r last:border-r-0",
                  borderCls,
                  onCreateAt && "cursor-pointer",
                )}
                style={{
                  backgroundImage: `repeating-linear-gradient(to bottom, ${lineColor} 0px, ${lineColor} 1px, transparent 1px, transparent ${HOUR_PX}px)`,
                }}
                onClick={(e) => {
                  if (!onCreateAt || e.target !== e.currentTarget) return;
                  const rect = e.currentTarget.getBoundingClientRect();
                  const hour = Math.max(0, Math.min(23, Math.floor((e.clientY - rect.top) / HOUR_PX)));
                  onCreateAt(day, hour);
                }}
              >
                {laid.map(({ ev, s, e, col, cols }) => (
                  <button
                    key={`${ev.id}-${ev.startAt}`}
                    type="button"
                    title={ev.title}
                    onClick={(e2) => {
                      e2.stopPropagation();
                      onSelect(ev);
                    }}
                    className="absolute overflow-hidden rounded px-1.5 py-0.5 text-left text-[10px] font-medium leading-tight text-white shadow-sm"
                    style={{
                      top: ((s - dayStart.getTime()) / 3_600_000) * HOUR_PX,
                      height: Math.max(((e - s) / 3_600_000) * HOUR_PX, MIN_EVENT_PX),
                      left: `calc(${(col / cols) * 100}% + 2px)`,
                      width: `calc(${100 / cols}% - 4px)`,
                      background: ev.color,
                    }}
                  >
                    <span className="truncate">
                      {new Date(ev.startAt).toLocaleTimeString("id-ID", { hour: "2-digit", minute: "2-digit" })}{" "}
                      {ev.title}
                    </span>
                  </button>
                ))}

                {nowTop !== null && (
                  <div
                    className="pointer-events-none absolute left-0 right-0 z-10 h-[2px] bg-red-500"
                    style={{ top: nowTop }}
                  >
                    <div className="absolute -left-1 -top-[3px] h-2 w-2 rounded-full bg-red-500" />
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
