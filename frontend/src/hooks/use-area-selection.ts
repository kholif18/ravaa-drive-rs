"use client";

import { useState, useRef, useCallback, useEffect } from "react";
import { useSelection } from "@/components/providers/selection-provider";

interface UseAreaSelectionProps {
  containerRef: React.RefObject<HTMLDivElement | null>;
}

interface CacheEntry {
  id: string;
  type: "file" | "folder";
  // Content-space coords relative to the ACTUAL scroll container:
  //   content = viewport + scrollAtCacheTime
  // The drag band is also content-space, so intersection is a direct AABB
  // test with no per-frame scroll math. No layout reads happen during the
  // drag itself.
  left: number;
  top: number;
  right: number;
  bottom: number;
}

// Nearest ancestor that actually scrolls (the `flex-1 overflow-auto` div
// in the pages — NOT the inner grid wrapper).
function getScrollParent(el: HTMLElement | null): HTMLElement | null {
  let node = el?.parentElement ?? null;
  while (node) {
    const overflowY = getComputedStyle(node).overflowY;
    if (/(auto|scroll|overlay)/.test(overflowY)) return node;
    node = node.parentElement;
  }
  return null;
}

export function useAreaSelection({ containerRef }: UseAreaSelectionProps) {
  const { setSelectedItems, clearSelection, getSelectedItems } = useSelection();

  // Marquee visual state (boolean only — toggles once per drag)
  const [isDragging, setIsDragging] = useState(false);

  // Internal refs — never cause re-renders
  const scrollEl = useRef<HTMLElement | null>(null);
  // The rect's containing block (grid wrapper) viewport position at scroll 0
  // — computed once at mousedown, lets us position the rect without layout
  // reads per frame.
  const containerStatic = useRef({ left: 0, top: 0 });
  // Scroll position AT DRAG START — the band anchor is fixed in CONTENT
  // space, so scrolling extends the band instead of dropping items that
  // leave the viewport (Google Drive behavior).
  const startScroll = useRef({ left: 0, top: 0 });
  // Drag anchor in VIEWPORT coords — converted to content space via
  // startScroll for the selection band.
  const startClient = useRef<{ x: number; y: number } | null>(null);
  const lastClient = useRef<{ x: number; y: number } | null>(null);
  const selectedBeforeDrag = useRef<Array<{ id: string; type: "file" | "folder" }>>([]);
  const itemCache = useRef<Map<string, CacheEntry>>(new Map());
  const lastItems = useRef<Map<string, { id: string; type: "file" | "folder" }>>(new Map());

  // Auto-scroll: when the cursor sits near the surface edge during a drag,
  // keep scrolling so the band sweeps through long folders.
  const autoScrollRaf = useRef<number>(0);
  const AUTO_SCROLL_MARGIN = 48; // px from the edge that triggers scrolling
  const AUTO_SCROLL_SPEED = 16; // px per frame

  // Marks that a marquee drag just completed. The browser fires a `click`
  // event right after mouseup — a global capture listener swallows it so it
  // can never trigger click-to-clear handlers after a drag.
  const wasDragged = useRef(false);

  // The marquee rectangle element, updated imperatively (no re-renders).
  const rectEl = useRef<HTMLDivElement | null>(null);

  // rAF throttling for mousemove/scroll — coalesce all events within a frame.
  const rafId = useRef<number>(0);
  const pendingMove = useRef<{ clientX: number; clientY: number } | null>(null);

  // ─── Collect all selectable items inside the container (drag start) ─
  // Reads layout ONCE and caches content-space rects (scroll-independent).
  const refreshItemCache = useCallback(() => {
    const container = containerRef.current;
    const scroller = scrollEl.current;
    if (!container || !scroller) return;
    itemCache.current.clear();
    const sl = scroller.scrollLeft;
    const st = scroller.scrollTop;
    container
      .querySelectorAll<HTMLElement>("[data-selectable-id]")
      .forEach((el) => {
        const id = el.getAttribute("data-selectable-id");
        const type = el.getAttribute("data-selectable-type") as
          | "file"
          | "folder"
          | null;
        if (!id || !type) return;
        const r = el.getBoundingClientRect();
        itemCache.current.set(id, {
          id,
          type,
          left: r.left + sl,
          top: r.top + st,
          right: r.right + sl,
          bottom: r.bottom + st,
        });
      });
  }, [containerRef]);

  // ─── AUTO-SCROLL while dragging near the surface edges ─────────────
  // rAF loop: scroll the surface toward the cursor when it sits within
  // AUTO_SCROLL_MARGIN px of an edge. The resulting `scroll` events feed
  // back into processMove (via onScroll), so the band keeps sweeping new
  // content into the selection.
  const stopAutoScroll = useCallback(() => {
    if (autoScrollRaf.current) {
      cancelAnimationFrame(autoScrollRaf.current);
      autoScrollRaf.current = 0;
    }
  }, []);

  const stepAutoScroll = useCallback(() => {
    autoScrollRaf.current = 0;
    const surface = scrollEl.current;
    const m = lastClient.current;
    if (!surface || !m) return;
    const r = surface.getBoundingClientRect();
    let dx = 0;
    let dy = 0;
    if (m.x < r.left + AUTO_SCROLL_MARGIN) dx = -1;
    else if (m.x > r.right - AUTO_SCROLL_MARGIN) dx = 1;
    if (m.y < r.top + AUTO_SCROLL_MARGIN) dy = -1;
    else if (m.y > r.bottom - AUTO_SCROLL_MARGIN) dy = 1;
    if (!dx && !dy) return; // cursor left the edge zone
    surface.scrollLeft += dx * AUTO_SCROLL_SPEED;
    surface.scrollTop += dy * AUTO_SCROLL_SPEED;
    autoScrollRaf.current = requestAnimationFrame(stepAutoScroll);
  }, []);

  const updateAutoScroll = useCallback(
    (surface: HTMLElement, clientX: number, clientY: number) => {
      const r = surface.getBoundingClientRect();
      const inZone =
        clientX < r.left + AUTO_SCROLL_MARGIN ||
        clientX > r.right - AUTO_SCROLL_MARGIN ||
        clientY < r.top + AUTO_SCROLL_MARGIN ||
        clientY > r.bottom - AUTO_SCROLL_MARGIN;
      if (inZone) {
        if (!autoScrollRaf.current) {
          autoScrollRaf.current = requestAnimationFrame(stepAutoScroll);
        }
      } else {
        stopAutoScroll();
      }
    },
    [stepAutoScroll, stopAutoScroll]
  );

  // ─── MOUSE DOWN (window-level — the WHOLE scroll area is the drag
  //     surface: grid, padding around it, below the last row, headers) ─
  const onMouseDown = useCallback(
    (e: MouseEvent) => {
      if (e.button !== 0) return;

      const target = e.target as HTMLElement;
      if (
        target.closest("button") ||
        target.closest("input") ||
        target.closest("a")
      )
        return;

      // Clicking a selectable item delegates to the item's own onClick
      if (target.closest("[data-selectable-id]")) return;

      // Never start a drag from inside a modal/dialog overlay
      if (target.closest("[data-modal-overlay]")) return;

      // The drag surface is the scroll container — ignore mousedowns
      // outside it (sidebar, header, modals, other pages).
      const surface = getScrollParent(containerRef.current);
      if (!surface) return;
      if (!surface.contains(target)) return;
      scrollEl.current = surface;
      // Track scroll during the drag — the band is content-anchored, so
      // scrolling extends it (keeps swept items selected, sweeps in new
      // content) and drives the auto-scroll loop.
      surface.addEventListener("scroll", onScroll, { passive: true });

      // ── Empty-space mousedown inside the surface ────────────────────
      // (wasDragged guard is reset by the global mousedown capture
      // listener, so it never survives into the next interaction)
      const hasModifier = e.ctrlKey || e.metaKey || e.shiftKey;

      if (!hasModifier) {
        // Plain click on empty space → clear everything
        clearSelection();
        selectedBeforeDrag.current = [];
      } else {
        // Ctrl/Shift on empty space → keep current selection as baseline
        selectedBeforeDrag.current = [...getSelectedItems()];
      }

      // Drag anchor (viewport coords) + one-time layout snapshots
      startClient.current = { x: e.clientX, y: e.clientY };
      lastClient.current = { x: e.clientX, y: e.clientY };
      startScroll.current = { left: surface.scrollLeft, top: surface.scrollTop };
      const cr = containerRef.current?.getBoundingClientRect();
      if (cr) {
        containerStatic.current = {
          left: cr.left + surface.scrollLeft,
          top: cr.top + surface.scrollTop,
        };
      }
      refreshItemCache();
    },
    [containerRef, clearSelection, getSelectedItems, refreshItemCache]
  );

  // ─── MOUSE MOVE / SCROLL (actual work, at most once per frame) ─────
  const processMoveRef = useRef<(clientX: number, clientY: number) => void>(() => {});
  processMoveRef.current = useCallback(
    (clientX: number, clientY: number) => {
      if (!startClient.current) return;

      lastClient.current = { x: clientX, y: clientY };

      const scroller = scrollEl.current;
      const container = containerRef.current;
      if (!scroller || !container) return;

      const sl = scroller.scrollLeft;
      const st = scroller.scrollTop;

      const sx = startClient.current.x;
      const sy = startClient.current.y;

      // Only start visual drag after 5 px threshold
      if (Math.abs(clientX - sx) <= 5 && Math.abs(clientY - sy) <= 5) return;

      if (!isDragging) setIsDragging(true);

      // Mark that a drag occurred — the imminent `click` event must not
      // clear the selection we just built.
      wasDragged.current = true;

      // Block text selection globally while marquee is active
      document.body.style.userSelect = "none";

      // ── Selection band in CONTENT space ─────────────────────────────
      // The anchor is the content point where the drag started
      // (viewport anchor + scroll at mousedown). The cursor edge tracks the
      // cursor's CONTENT position (viewport + CURRENT scroll), so scrolling
      // extends the band in the scroll direction — items that scrolled out
      // of the viewport stay inside the band and KEEP their selection,
      // while new content scrolling into view gets swept in. This is the
      // Google Drive behavior for large folders.
      const band = {
        left: Math.min(startClient.current.x + startScroll.current.left, clientX + sl),
        top: Math.min(startClient.current.y + startScroll.current.top, clientY + st),
        right: Math.max(startClient.current.x + startScroll.current.left, clientX + sl),
        bottom: Math.max(startClient.current.y + startScroll.current.top, clientY + st),
      };

      // ── Marquee rectangle via direct DOM ────────────────────────────
      // Painted in CONTENT space at full band size, so it scrolls WITH the
      // content — the scroll container's overflow clips whatever extends
      // past the viewport. Scrolling reveals more of the band instead of
      // leaving the rect pinned to the screen.
      const rect = rectEl.current;
      if (rect) {
        rect.style.display = "block";
        rect.style.left = `${band.left - containerStatic.current.left}px`;
        rect.style.top = `${band.top - containerStatic.current.top}px`;
        rect.style.width = `${band.right - band.left}px`;
        rect.style.height = `${band.bottom - band.top}px`;
      }

      // ── Intersection: cached content rects vs content band ──────────
      // Both are scroll-independent — no per-item scroll math at all.
      const intersecting: Array<{ id: string; type: "file" | "folder" }> = [];
      itemCache.current.forEach(({ id, type, left, top, right, bottom }) => {
        if (band.left < right && band.right > left && band.top < bottom && band.bottom > top) {
          intersecting.push({ id, type });
        }
      });

      // Merge: baseline selection + items inside band
      const next = new Map<string, { id: string; type: "file" | "folder" }>();
      selectedBeforeDrag.current.forEach((item) => next.set(item.id, item));
      intersecting.forEach((item) => next.set(item.id, item));

      // ── Only touch context when the selection actually changed ──────
      let changed = next.size !== lastItems.current.size;
      if (!changed) {
        for (const key of next.keys()) {
          if (!lastItems.current.has(key)) {
            changed = true;
            break;
          }
        }
      }
      if (changed) {
        lastItems.current = next;
        setSelectedItems(Array.from(next.values()));
      }

      // ── Auto-scroll when the cursor nears the surface edge ──────────
      updateAutoScroll(scroller, clientX, clientY);
    },
    [containerRef, isDragging, setSelectedItems, updateAutoScroll]
  );

  // ─── MOUSE MOVE (window-level, throttled via rAF) ──────────────────
  const onMouseMove = useCallback(
    (e: MouseEvent) => {
      if (!startClient.current) return;
      pendingMove.current = { clientX: e.clientX, clientY: e.clientY };
      if (rafId.current) return; // a frame is already scheduled
      rafId.current = requestAnimationFrame(() => {
        rafId.current = 0;
        const m = pendingMove.current;
        pendingMove.current = null;
        if (m) processMoveRef.current(m.clientX, m.clientY);
      });
    },
    []
  );

  // ─── SCROLL while dragging ─────────────────────────────────────────
  // Re-run the selection math with the last cursor position. The band is
  // content-anchored, so scrolling extends it in the scroll direction —
  // items already swept stay selected, new content scrolls into the band.
  const onScroll = useCallback(() => {
    if (startClient.current && lastClient.current) {
      pendingMove.current = {
        clientX: lastClient.current.x,
        clientY: lastClient.current.y,
      };
      if (!rafId.current) {
        rafId.current = requestAnimationFrame(() => {
          rafId.current = 0;
          const m = pendingMove.current;
          pendingMove.current = null;
          if (m) processMoveRef.current(m.clientX, m.clientY);
        });
      }
    }
  }, []);

  // ─── MOUSE UP / cleanup ────────────────────────────────────────────
  const cleanupDrag = useCallback(() => {
    if (rafId.current) {
      cancelAnimationFrame(rafId.current);
      rafId.current = 0;
    }
    stopAutoScroll();
    pendingMove.current = null;
    startClient.current = null;
    lastClient.current = null;
    setIsDragging(false);
    selectedBeforeDrag.current = [];
    lastItems.current = new Map();
    scrollEl.current?.removeEventListener("scroll", onScroll);
    scrollEl.current = null;
    if (rectEl.current) rectEl.current.style.display = "none";
    document.body.style.userSelect = "";
  }, [onScroll, stopAutoScroll]);

  const onMouseUp = useCallback(() => {
    // Only clean up the marquee visual — selection is untouched
    cleanupDrag();
  }, [cleanupDrag]);

  // ─── Attach window-level listeners ONCE ────────────────────────────
  // Handlers are called through a "latest ref" so identity changes
  // (e.g. `selected` changing mid-drag) never re-run this effect — a
  // re-run would tear down the active drag via the effect cleanup.
  const latestHandlers = useRef({
    down: onMouseDown,
    move: onMouseMove,
    up: onMouseUp,
    cleanup: cleanupDrag,
  });
  latestHandlers.current = { down: onMouseDown, move: onMouseMove, up: onMouseUp, cleanup: cleanupDrag };

  useEffect(() => {
    const down = (e: MouseEvent) => latestHandlers.current.down(e);
    const move = (e: MouseEvent) => latestHandlers.current.move(e);
    const up = () => latestHandlers.current.up();
    const upNet = () => latestHandlers.current.cleanup(); // safety net

    window.addEventListener("mousedown", down);
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
    window.addEventListener("mouseup", upNet);
    return () => {
      window.removeEventListener("mousedown", down);
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      window.removeEventListener("mouseup", upNet);
      if (rafId.current) cancelAnimationFrame(rafId.current);
    };
  }, []);

  // ─── Global drag-click guard ───────────────────────────────────────
  // Any new mouse interaction resets the guard, so only the click that
  // immediately follows a drag (same event cycle) gets swallowed — that
  // click must NOT clear the selection we just built.
  useEffect(() => {
    const onMouseDownCapture = () => {
      wasDragged.current = false;
    };
    const onClickCapture = (e: MouseEvent) => {
      if (wasDragged.current) {
        wasDragged.current = false;
        e.stopPropagation();
      }
    };
    window.addEventListener("mousedown", onMouseDownCapture, true);
    window.addEventListener("click", onClickCapture, true);
    return () => {
      window.removeEventListener("mousedown", onMouseDownCapture, true);
      window.removeEventListener("click", onClickCapture, true);
    };
  }, []);

  return {
    isDragging,
    rectEl,
    wasDragged,
  };
}
