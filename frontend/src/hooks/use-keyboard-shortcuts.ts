"use client";

import { useEffect, useCallback } from "react";
import { useSelection } from "@/components/providers/selection-provider";

interface UseKeyboardShortcutsProps {
  allItems: { id: string; type: "file" | "folder" }[];
  onDelete?: (ids: string[]) => void;
  onRefresh?: () => void;
}

export function useKeyboardShortcuts({ allItems, onDelete, onRefresh: _onRefresh }: UseKeyboardShortcutsProps) {
  const { selectAll, clearSelection, getSelectedItems } = useSelection();

  const handleKeyDown = useCallback((e: KeyboardEvent) => {
    // Don't trigger shortcuts when typing in inputs
    const target = e.target as HTMLElement;
    if (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable) {
      return;
    }

    // Ctrl+A / Cmd+A - Select all
    if ((e.metaKey || e.ctrlKey) && e.key === "a") {
      e.preventDefault();
      selectAll(allItems);
    }

    // Escape - Deselect all
    if (e.key === "Escape") {
      clearSelection();
    }

    // Delete / Backspace - Delete selected (move to trash)
    // Read the selection fresh at event time (getSelectedItems is stable).
    const sel = getSelectedItems();
    if ((e.key === "Delete" || e.key === "Backspace") && sel.length > 0 && onDelete) {
      e.preventDefault();
      const ids = sel.map((s) => s.id);
      onDelete(ids);
    }
  }, [allItems, selectAll, clearSelection, onDelete, getSelectedItems]);

  useEffect(() => {
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [handleKeyDown]);
}
