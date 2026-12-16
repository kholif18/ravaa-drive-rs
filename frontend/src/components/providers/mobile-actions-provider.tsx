"use client";

import { createContext, useContext, useMemo, useRef, type ReactNode } from "react";
import type { CardMenuAction } from "@/components/drive/item-card-menu";

type MenuActionGetter = () => CardMenuAction[];

interface MobileActionsContextType {
  updateItemActions: (id: string, getter: MenuActionGetter) => void;
  removeItemActions: (id: string) => void;
  getItemActions: (id: string) => MenuActionGetter | undefined;
}

const MobileActionsContext = createContext<MobileActionsContextType | null>(null);

/**
 * Registry mapping item id → a getter of its (adaptive single/bulk)
 * context-menu actions.
 *
 * Cards register a getter rather than a fixed array: the getter recomputes
 * the actions from the LIVE selection when invoked. A card only re-renders
 * when ITS OWN selection flips, so its registered actions would go stale
 * when other items join the selection (single actions lingering after the
 * selection grew to bulk). Resolving lazily at open time fixes that.
 *
 * The store is ref-based: cards re-register on every render (a cheap Map
 * write) so the getter always captures the freshest handlers, but no
 * re-renders are ever triggered.
 */
export function MobileActionsProvider({ children }: { children: ReactNode }) {
  const actionsRef = useRef<Map<string, MenuActionGetter>>(new Map());

  const value = useMemo<MobileActionsContextType>(
    () => ({
      updateItemActions: (id, getter) => {
        actionsRef.current.set(id, getter);
      },
      removeItemActions: (id) => {
        actionsRef.current.delete(id);
      },
      getItemActions: (id) => actionsRef.current.get(id),
    }),
    []
  );

  return <MobileActionsContext.Provider value={value}>{children}</MobileActionsContext.Provider>;
}

export function useMobileActions(): MobileActionsContextType {
  const ctx = useContext(MobileActionsContext);
  if (!ctx) {
    throw new Error("useMobileActions must be used within a MobileActionsProvider");
  }
  return ctx;
}