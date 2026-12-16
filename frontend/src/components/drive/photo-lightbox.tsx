"use client";

import { useState, useEffect, useCallback, useMemo } from "react";
import {
  ChevronLeft,
  ChevronRight,
  Play,
  Pause,
  X,
} from "lucide-react";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { motion, AnimatePresence } from "framer-motion";

interface PhotoLightboxProps {
  /** Image siblings in folder order (same list the preview page uses). */
  images: { id: string; name: string }[];
  /** Index into `images` to start at. */
  initialIndex: number;
  onClose: () => void;
}

const SLIDESHOW_MS = 3000;

export function PhotoLightbox({ images, initialIndex, onClose }: PhotoLightboxProps) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const [index, setIndex] = useState(initialIndex);
  const [isPlaying, setIsPlaying] = useState(false);

  const image = images[index];

  const go = useCallback(
    (dir: 1 | -1) => {
      setIndex((prev) => (prev + dir + images.length) % images.length);
    },
    [images.length]
  );

  // Preload the neighbours so next/prev is instant.
  useEffect(() => {
    for (const offset of [-1, 1]) {
      const neighbor = images[(index + offset + images.length) % images.length];
      if (neighbor) {
        const img = new Image();
        img.src = `/api/files/${neighbor.id}/raw`;
      }
    }
  }, [index, images]);

  // Slideshow.
  useEffect(() => {
    if (!isPlaying) return;
    const timer = setInterval(() => {
      setIndex((prev) => (prev + 1) % images.length);
    }, SLIDESHOW_MS);
    return () => clearInterval(timer);
  }, [isPlaying, images.length]);

  // Keyboard: ←/→ navigate, Space toggles slideshow, Esc closes.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "ArrowLeft") go(-1);
      else if (e.key === "ArrowRight") go(1);
      else if (e.key === " ") {
        e.preventDefault();
        setIsPlaying((p) => !p);
      } else if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [go, onClose]);

  // Lock body scroll while open.
  useEffect(() => {
    const prevOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = prevOverflow;
    };
  }, []);

  const counter = useMemo(() => `${index + 1} / ${images.length}`, [index, images.length]);

  return (
    <div
      className="fixed inset-0 z-50 bg-black/95 flex flex-col"
      data-modal-overlay="true"
      onClick={onClose}
    >
      {/* Top bar */}
      <div className="flex items-center justify-between px-4 py-3 shrink-0">
        <p className="text-sm text-zinc-300 truncate max-w-[50vw]">{image?.name}</p>
        <div className="flex items-center gap-1">
          <span className="text-xs text-zinc-400 tabular-nums mr-2">{counter}</span>
          <button
            onClick={(e) => {
              e.stopPropagation();
              setIsPlaying((p) => !p);
            }}
            title={isPlaying ? "Pause slideshow (Space)" : "Play slideshow (Space)"}
            className="p-2 rounded-full text-zinc-300 hover:bg-white/10 transition-colors"
          >
            {isPlaying ? <Pause className="w-5 h-5" /> : <Play className="w-5 h-5" />}
          </button>
          <button
            onClick={(e) => {
              e.stopPropagation();
              onClose();
            }}
            title="Close (Esc)"
            className="p-2 rounded-full text-zinc-300 hover:bg-white/10 transition-colors"
          >
            <X className="w-5 h-5" />
          </button>
        </div>
      </div>

      {/* Stage */}
      <div className="flex-1 relative min-h-0" onClick={(e) => e.stopPropagation()}>
        <button
          onClick={() => go(-1)}
          title="Previous (←)"
          className={cn(
            "absolute left-3 top-1/2 -translate-y-1/2 z-10 p-2 rounded-full transition-all",
            "bg-white/10 hover:bg-white/20 text-white"
          )}
        >
          <ChevronLeft className="w-6 h-6" />
        </button>

        <div className="w-full h-full flex items-center justify-center p-6">
          <AnimatePresence mode="wait">
            <motion.img
              key={image?.id}
              src={`/api/files/${image?.id}/raw`}
              alt={image?.name}
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.15 }}
              className="max-w-full max-h-full object-contain select-none"
              draggable={false}
            />
          </AnimatePresence>
        </div>

        <button
          onClick={() => go(1)}
          title="Next (→)"
          className={cn(
            "absolute right-3 top-1/2 -translate-y-1/2 z-10 p-2 rounded-full transition-all",
            "bg-white/10 hover:bg-white/20 text-white"
          )}
        >
          <ChevronRight className="w-6 h-6" />
        </button>
      </div>

      {/* Thumbnail strip */}
      <div className="flex items-center justify-center gap-2 px-4 py-3 shrink-0 overflow-x-auto">
        {images.map((img, i) => (
          <button
            key={img.id}
            onClick={(e) => {
              e.stopPropagation();
              setIndex(i);
            }}
            className={cn(
              "w-12 h-12 rounded-md overflow-hidden border-2 transition-all flex-shrink-0",
              i === index
                ? "border-blue-500 opacity-100"
                : cn("border-transparent", isDark ? "opacity-40 hover:opacity-80" : "opacity-40 hover:opacity-80")
            )}
          >
            <img
              src={`/api/files/${img.id}/thumb`}
              alt={img.name}
              className="w-full h-full object-cover"
              loading="lazy"
            />
          </button>
        ))}
      </div>
    </div>
  );
}