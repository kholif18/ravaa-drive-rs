import { useRef, useState, useEffect, memo } from "react";
import { Play } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { getKoraFileAccent } from "./kora-icon";

interface VideoThumbProps {
  fileId: string;
  fileName: string;
  variant: "card" | "row";
}

/**
 * Lazy video thumbnail. Every <video> element creates a media pipeline and
 * downloads the first frame (often MBs on high-res files) — mounting N of
 * them for a whole grid is expensive. This component only mounts the
 * <video> when the card approaches the viewport (IntersectionObserver with
 * generous rootMargin); offscreen cards show a lightweight placeholder.
 */
export const VideoThumb = memo(function VideoThumb({ fileId, fileName, variant }: VideoThumbProps) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const ref = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(false);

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
  // loaded thumbnail, minus the actual video element).
  if (!near) {
    if (variant === "row") {
      return (
        <div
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

  const video = (
    <video
      src={`/api/files/${fileId}/raw`}
      className="w-full h-full object-cover"
      preload="metadata"
      muted
      playsInline
    />
  );

  if (variant === "row") {
    return (
      <div
        className={cn(
          "w-8 h-8 rounded-md overflow-hidden relative shrink-0",
          isDark ? "bg-[#232323]/50" : "bg-slate-200"
        )}
      >
        {video}
        <div className="absolute inset-0 flex items-center justify-center bg-black/40">
          <Play className="w-3 h-3 text-white fill-white" />
        </div>
      </div>
    );
  }

  return (
    <div
      className={cn(
        "w-full aspect-square rounded-lg overflow-hidden relative",
        isDark ? "bg-[#232323]/50" : "bg-slate-200"
      )}
    >
      {video}
      <div className="absolute inset-0 flex items-center justify-center bg-black/30">
        <div className="w-10 h-10 rounded-full bg-white/20 backdrop-blur-sm flex items-center justify-center">
          <Play className="w-5 h-5 text-white fill-white" />
        </div>
      </div>
    </div>
  );
});