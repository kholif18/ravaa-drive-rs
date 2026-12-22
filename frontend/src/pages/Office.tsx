//! Mirror `app/office/[fileId]/page.tsx` — launcher editor Collabora.
//!
//! Halaman lama adalah server component yang langsung `redirect()` ke URL
//! editor. Di SPA: fetch `GET /api/office/{fileId}` (semua validasi +
//! discovery + tanda tangan token terjadi di server), lalu navigasi ke
//! `data.url`. Layar error & tujuan redirect mengikuti cabang-cabang
//! halaman lama (dipetakan lewat field `code`).

import { useEffect, useState } from "react";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";
import { useAuth } from "@/auth";
import { useTheme } from "@/components/providers/theme-provider";
import { cn } from "@/lib/utils";
import { ApiError, getJsonStrict } from "@/lib/api";

export default function OfficePage() {
  const { fileId = "" } = useParams();
  const [searchParams] = useSearchParams();
  const token = searchParams.get("token");
  const { user, loading } = useAuth();
  const navigate = useNavigate();
  // `collabora` menandai layar hint COLLABORA_URL — desc dibangun saat
  // render (bukan di effect) agar isDark tidak menjadi dep efek.
  const [screen, setScreen] = useState<
    { title: string; desc: React.ReactNode } | { title: string; collabora: true } | null
  >(null);
  const { theme } = useTheme();
  const isDark = theme === "dark";

  useEffect(() => {
    if (loading) return;
    // Tanpa sesi DAN tanpa token share → login (redirect lama
    // `redirect(/login?from=/office/{id})`).
    if (!user && !token) {
      navigate(`/login?from=${encodeURIComponent(`/office/${fileId}`)}`, { replace: true });
      return;
    }
    let cancelled = false;
    (async () => {
      try {
        const qs = token ? `?token=${encodeURIComponent(token)}` : "";
        // Respons office memakai diskriminator `code` di luar envelope
        // standar — ApiError.body mempertahankan body mentahnya.
        let jcode: string | undefined;
        let jerror: string | undefined;
        try {
          const j = await getJsonStrict<any>(`/api/office/${fileId}${qs}`);
          if (cancelled) return;
          if (j?.success && j.data?.url) {
            // Mirror `redirect(finalUrl)` — pindah penuh ke server Collabora.
            window.location.href = j.data.url as string;
            return;
          }
          jcode = j?.code as string | undefined;
          jerror = j?.error;
        } catch (e: any) {
          if (cancelled) return;
          const body: any = e instanceof ApiError ? e.body : null;
          jcode = body?.code;
          jerror = body?.error ?? (e instanceof ApiError ? e.message : undefined);
        }
        switch (jcode) {
          case "unauthenticated":
            navigate(`/login?from=${encodeURIComponent(`/office/${fileId}`)}`, { replace: true });
            return;
          case "plugin":
          case "denied":
            // Plugin mati → /drive; izin ditolak → user ? /drive : /login.
            navigate(user ? "/drive" : "/login", { replace: true });
            return;
          case "not_found":
          case "not_office":
            // File hilang/bukan format office → preview bila sesi, login bila tamu.
            navigate(user ? `/preview/${fileId}` : "/login", { replace: true });
            return;
          case "not_configured":
            setScreen({
              title: "Office editor belum dikonfigurasi",
              collabora: true,
            });
            return;
          default:
            // discovery_failed / internal — pesan dari server (memuat URL office).
            setScreen({
              title: "Editor tidak dapat dijalankan",
              desc: jerror ?? "Server office tidak merespons. Periksa apakah container Collabora berjalan, lalu coba lagi.",
            });
            return;
        }
      } catch {
        if (!cancelled) {
          setScreen({
            title: "Editor tidak dapat dijalankan",
            desc: "Server office tidak merespons. Periksa apakah container Collabora berjalan, lalu coba lagi.",
          });
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [loading, user, token, fileId, navigate]);

  if (screen) {
    return (
      <div
        className={cn(
          "min-h-screen flex items-center justify-center",
          isDark ? "bg-[#0A0A0A]" : "bg-white"
        )}
      >
        <div className="text-center p-6">
          <h1
            className={cn(
              "text-lg font-medium mb-2",
              isDark ? "text-white" : "text-slate-900"
            )}
          >
            {screen.title}
          </h1>
          <p className={cn("text-sm", isDark ? "text-zinc-400" : "text-zinc-600")}>
            {"collabora" in screen ? (
              <>
                Set <code className={cn(isDark ? "text-blue-400" : "text-blue-600")}>COLLABORA_URL</code> di file .env
                untuk mengaktifkan pengeditan dokumen online.
              </>
            ) : (
              screen.desc
            )}
          </p>
        </div>
      </div>
    );
  }

  return (
    <div
      className={cn(
        "min-h-screen flex items-center justify-center",
        isDark ? "bg-[#0A0A0A]" : "bg-white"
      )}
    >
      <div className="text-center p-6">
        <p className={cn("text-sm", isDark ? "text-zinc-400" : "text-zinc-600")}>
          Membuka editor…
        </p>
      </div>
    </div>
  );
}
