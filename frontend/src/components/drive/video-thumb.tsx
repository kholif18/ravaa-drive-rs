import { useRef, useState, useEffect, memo } from "react";
import { Play } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { getKoraFileAccent } from "./kora-icon";

interface VideoThumbProps {
  fileId: string;
  fileName: string;
  /** Mime dari DB — poster `/thumb` hanya di-probe bila `video/*`
   *  (mis. `application/octet-stream` → probe pasti 400, langsung jalur lama). */
  mimeType?: string;
  variant: "card" | "row";
}

/**
 * Video thumbnail dengan poster server-side (`/thumb` → WebP, frame diekstrak
 * ffmpeg) — kartu video jelas terbedakan dari gambar: ada overlay tombol play
 * (ala Google Drive). `<img loading=lazy"> hanya mengunduh poster saat kartu
 * mendekat viewport.
 *
 * Fallback: bila poster gagal (ffmpeg absen / codec tak didukung) → mounting
 * `<video preload=metadata>` seperti perilaku lama — elemen media berat hanya
 * dipasang saat kartu mendekat viewport (IntersectionObserver rootMargin
 * besar); sebelumnya tampil placeholder accent + glyph play. (Catatan: kode
 * lama lupa memasang `ref={ref}` sehingga observer tak pernah aktif dan video
 * selalu placeholder — di sini ref dipasang supaya fallback benar-benar jalan.)
 */
export const VideoThumb = memo(function VideoThumb({ fileId, fileName, mimeType, variant }: VideoThumbProps) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const ref = useRef<HTMLDivElement>(null);
  // Poster hanya untuk video sah (mime `video/*` atau ekstensi video — upload
  // tanpa Content-Type tersimpan octet-stream); selain itu langsung perlakuan
  // lama (placeholder → <video> saat dekat viewport) tanpa request 400.
  const VIDEO_EXT = /\.(mp4|m4v|mkv|webm|mov|avi|wmv|flv|3gp|ts|mpg|mpeg)$/i;
  const posterAllowed = !mimeType || mimeType.startsWith("video/") || VIDEO_EXT.test(fileName);
  const [near, setNear] = useState(false);
  const [posterFailed, setPosterFailed] = useState(!posterAllowed);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const io = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) {
            setNear(true);
            io.disconnect();
          }
        }
      },
      { rootMargin: "800px 0px" } // mount slightly before entering the viewport
    );
    io.observe(el);
    return () => io.disconnect();
  }, []);

  // Placeholder: video accent background + play glyph (same look as the
  // loaded thumbnail, minus the actual media element).
  if (posterFailed && !near) {
    if (variant === "row") {
      return (
        <div
          ref={ref}
          className={cn(
            "w-8 h-8 rounded-md overflow-hidden relative shrink-0",
            isDark ? "bg-[#232323]/50" : "bg-slate-200"
          )}
        >
          <div className="absolute inset-0 flex items-center justify-center bg-black/40">
            <Play className="w-3 h-3 text-white fill-white" />
          </div>
        </div>
      );
    }
    const accent = getKoraFileAccent(fileName, "video/mp4");
    return (
      <div
        ref={ref}
        className={cn(
          "w-full aspect-square rounded-lg overflow-hidden relative",
          isDark ? "bg-[#232323]/50" : "bg-slate-200"
        )}
        style={{ backgroundColor: accent.bg }}
      >
        <div className="absolute inset-0 flex items-center justify-center">
          <div className="w-10 h-10 rounded-full bg-white/20 backdrop-blur-sm flex items-center justify-center">
            <Play className="w-5 h-5 text-white fill-white" />
          </div>
        </div>
      </div>
    );
  }

  const media = posterFailed ? (
    <video
      src={`/api/files/${fileId}/raw`}
      className="w-full h-full object-cover"
      preload="metadata"
      muted
      playsInline
    />
  ) : (
    <img
      src={`/api/files/${fileId}/thumb`}
      alt={fileName}
      width={480}
      height={480}
      loading="lazy"
      decoding="async"
      onError={() => setPosterFailed(true)}
      className="w-full h-full object-cover"
    />
  );

  if (variant === "row") {
    return (
      <div
        ref={ref}
        className={cn(
          "w-8 h-8 rounded-md overflow-hidden relative shrink-0",
          isDark ? "bg-[#232323]/50" : "bg-slate-200"
        )}
      >
        {media}
        <div className="absolute inset-0 flex items-center justify-center bg-black/40">
          <Play className="w-3 h-3 text-white fill-white" />
        </div>
      </div>
    );
  }

  return (
    <div
      ref={ref}
      className={cn(
        "w-full aspect-square rounded-lg overflow-hidden relative",
        isDark ? "bg-[#232323]/50" : "bg-slate-200"
      )}
    >
      {media}
      <div className="absolute inset-0 flex items-center justify-center bg-black/30">
        <div className="w-10 h-10 rounded-full bg-white/20 backdrop-blur-sm flex items-center justify-center">
          <Play className="w-5 h-5 text-white fill-white" />
        </div>
      </div>
    </div>
  );
});
