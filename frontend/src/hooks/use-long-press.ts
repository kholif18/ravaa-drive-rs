import { useCallback, useEffect, useRef } from "react";

const LONG_PRESS_DURATION = 450; // ms
const MOVE_THRESHOLD = 10; // px — cancel if the finger moves (scroll)

interface UseLongPressOptions {
  /** Fired once when the pointer is held for LONG_PRESS_DURATION, with the touch coordinates. */
  onLongPress: (coords: { x: number; y: number }) => void;
  /** When true the hook does nothing (e.g. desktop — keep behavior unchanged). */
  disabled?: boolean;
}

/**
 * Touch long-press detection for the mobile file cards.
 *
 * Spread the returned `handlers` onto the card ONLY when the device is a
 * coarse/touch pointer — this keeps desktop interactions byte-for-byte
 * unchanged. `longPressedRef` tells the card's onClick that the release
 * click belongs to a long-press and must be swallowed (so it doesn't also
 * open the file).
 */
export function useLongPress({ onLongPress, disabled = false }: UseLongPressOptions) {
  const timerRef = useRef<number | null>(null);
  const startPosRef = useRef<{ x: number; y: number } | null>(null);
  const longPressedRef = useRef(false);
  const onLongPressRef = useRef(onLongPress);
  // Keep the ref fresh without touching refs during render.
  useEffect(() => {
    onLongPressRef.current = onLongPress;
  });

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const handlePointerDown = useCallback(
    (e: React.PointerEvent) => {
      if (disabled) return;
      // Only the primary pointer (left mouse / finger); skip right-click.
      if (e.pointerType === "mouse" && e.button !== 0) return;
      // Don't start a long-press from interactive children (context menu
      // button, rename input, links).
      if ((e.target as HTMLElement).closest("button, input, a")) return;

      startPosRef.current = { x: e.clientX, y: e.clientY };
      longPressedRef.current = false;
      clearTimer();
      timerRef.current = window.setTimeout(() => {
        longPressedRef.current = true;
        onLongPressRef.current(startPosRef.current ?? { x: e.clientX, y: e.clientY });
        // Light haptic tick so the user feels selection mode engaged
        // (Android only — iOS Safari has no vibrate).
        if (typeof navigator !== "undefined" && "vibrate" in navigator) {
          try {
            navigator.vibrate(15);
          } catch {
            // Unsupported — ignore
          }
        }
      }, LONG_PRESS_DURATION);
    },
    [disabled, clearTimer]
  );

  const handlePointerMove = useCallback(
    (e: React.PointerEvent) => {
      if (!startPosRef.current) return;
      const dx = Math.abs(e.clientX - startPosRef.current.x);
      const dy = Math.abs(e.clientY - startPosRef.current.y);
      if (dx > MOVE_THRESHOLD || dy > MOVE_THRESHOLD) {
        // The user started scrolling — cancel the pending long-press.
        clearTimer();
        startPosRef.current = null;
      }
    },
    [clearTimer]
  );

  const handlePointerUp = useCallback(() => {
    clearTimer();
    startPosRef.current = null;
    // Safety net: if the release click was somehow not fired, reset the
    // flag so the next real tap isn't swallowed.
    window.setTimeout(() => {
      longPressedRef.current = false;
    }, 500);
  }, [clearTimer]);

  const handlePointerCancel = useCallback(() => {
    clearTimer();
    startPosRef.current = null;
  }, [clearTimer]);

  return {
    handlers: {
      onPointerDown: handlePointerDown,
      onPointerMove: handlePointerMove,
      onPointerUp: handlePointerUp,
      onPointerCancel: handlePointerCancel,
    },
    longPressedRef,
  };
}