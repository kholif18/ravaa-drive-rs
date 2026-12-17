import { useEffect, useState } from "react";

// Mobile view (< md breakpoint, same as the mobile action bar) has no
// Ctrl/Shift keys or marquee drag — taps open folders/files, long-press
// selects so multiple items can be picked one by one (Google Drive mobile
// style). Desktop (≥ md) keeps click-select / double-click-open behavior.
// Reactive hook — updates on viewport resize/orientation. Desktop branches
// are untouched when it returns false (≥768px). Initial value is `false`
// on both server and first client render to avoid hydration mismatch; the
// effect syncs to the real viewport right after mount (before any user
// interaction).
//
// (Dipindah dari duplikat lokal di file-grid.tsx / file-list.tsx saat
// video-thumb.tsx ikut membutuhkannya.)
export function useIsMobileView(): boolean {
  const [isMobile, setIsMobile] = useState<boolean>(false);
  useEffect(() => {
    const mql = window.matchMedia("(max-width: 767px)");
    const handler = (e: MediaQueryListEvent) => setIsMobile(e.matches);
    if (mql.addEventListener) mql.addEventListener("change", handler);
    else (mql as unknown as { addListener: (h: (e: MediaQueryListEvent) => void) => void }).addListener(handler);
    setIsMobile(mql.matches);
    return () => {
      if (mql.removeEventListener) mql.removeEventListener("change", handler);
      else (mql as unknown as { removeListener: (h: (e: MediaQueryListEvent) => void) => void }).removeListener(handler);
    };
  }, []);
  return isMobile;
}
