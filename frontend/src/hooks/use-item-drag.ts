"use client";

import { useCallback, useRef, useState } from "react";
import type { DragEvent } from "react";

/**
 * HTML5 drag & drop helpers for moving files/folders onto folders
 * (Google Drive style). The drag payload is a JSON array of item ids
 * carried under a custom MIME type so internal item drags can be told
 * apart from OS file drags (uploads).
 */

/** Custom MIME type identifying an internal item drag (move, not upload). */
export const RAVAA_DRAG_MIME = "application/x-ravaa-items";

/** True when the drag carries our internal item payload (not OS files). */
export function isInternalItemDrag(e: DragEvent): boolean {
  return e.dataTransfer.types.includes(RAVAA_DRAG_MIME);
}

/** Parses the dragged item ids; null when the payload is missing/corrupt. */
export function parseDraggedItemIds(e: DragEvent): string[] | null {
  const raw = e.dataTransfer.getData(RAVAA_DRAG_MIME);
  if (!raw) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return null;
    const ids = parsed.filter((id): id is string => typeof id === "string");
    return ids.length > 0 ? ids : null;
  } catch {
    return null;
  }
}

/** Sends the dragged ids to the bulk-move API. Returns success. */
export async function moveItemsToFolder(ids: string[], folderId: string | null): Promise<boolean> {
  try {
    const res = await fetch("/api/files/bulk-move", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ ids, folderId }),
    });
    return res.ok;
  } catch {
    return false;
  }
}

/**
 * Drop-target wiring for folder cards / breadcrumbs. Highlights while an
 * internal item drag hovers (enter/leave depth counter avoids flicker over
 * child elements) and calls `onDrop` with the dragged ids.
 */
export function useDropTarget<T extends HTMLElement>(
  onDrop: (ids: string[]) => void,
  disabled = false
) {
  const [isDragOver, setIsDragOver] = useState(false);
  const depthRef = useRef(0);

  const handleDragEnter = useCallback(
    (e: DragEvent<T>) => {
      if (disabled || !isInternalItemDrag(e)) return;
      e.preventDefault();
      depthRef.current += 1;
      setIsDragOver(true);
    },
    [disabled]
  );

  const handleDragOver = useCallback(
    (e: DragEvent<T>) => {
      if (disabled || !isInternalItemDrag(e)) return;
      // preventDefault is required for the drop event to fire.
      e.preventDefault();
      e.dataTransfer.dropEffect = "move";
    },
    [disabled]
  );

  const handleDragLeave = useCallback(
    (e: DragEvent<T>) => {
      if (disabled || !isInternalItemDrag(e)) return;
      e.preventDefault();
      depthRef.current = Math.max(0, depthRef.current - 1);
      if (depthRef.current === 0) setIsDragOver(false);
    },
    [disabled]
  );

  const handleDrop = useCallback(
    (e: DragEvent<T>) => {
      e.preventDefault();
      e.stopPropagation();
      depthRef.current = 0;
      setIsDragOver(false);
      if (disabled) return;
      const ids = parseDraggedItemIds(e);
      if (ids) onDrop(ids);
    },
    [disabled, onDrop]
  );

  return { isDragOver, handleDragEnter, handleDragOver, handleDragLeave, handleDrop };
}
