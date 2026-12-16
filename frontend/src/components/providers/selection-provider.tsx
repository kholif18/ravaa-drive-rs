"use client";

import {
  createContext,
  useContext,
  useCallback,
  useMemo,
  useRef,
  useState,
  useEffect,
  useSyncExternalStore,
  type ReactNode,
} from "react";

interface SelectedItem {
  id: string;
  type: "file" | "folder";
}

interface SelectionSnapshot {
  selected: SelectedItem[];
  count: number;
}

/**
 * Selection store — an external store with per-item subscriptions.
 *
 * Why not React state for `selected`? Every card (FolderCard/FileCard/Row)
 * needs to know whether IT is selected. With a plain context value, ANY
 * selection change re-renders EVERY card (React.memo can't help — context
 * consumers always re-render when the context value changes). Marquee
 * selection over 200 items = 200 card re-renders per frame of the drag.
 *
 * Instead, selection lives in refs and consumers subscribe:
 *   - `useSelectedItem(id)`  — re-renders ONLY when that id's state flips
 *     (the common case: one card re-renders per selection change).
 *   - `useSelectionSnapshot()` — re-renders on ANY change (pages, ActionBar).
 *   - `useSelection()` — actions + event-time getters, referentially stable,
 *     never re-renders the consumer.
 *
 * The context value is created once (memo []) — the provider never re-renders
 * children on selection changes.
 */
interface SelectionContextType {
  select: (
    id: string,
    type: "file" | "folder",
    options?: { ctrlKey?: boolean; shiftKey?: boolean }
  ) => void;
  selectAll: (items: SelectedItem[]) => void;
  selectAllVisible: () => void;
  setSelectedItems: (items: SelectedItem[]) => void;
  clearSelection: () => void;
  setAllItems: (items: SelectedItem[]) => void;
  // Event-time getters — always fresh, stable identity.
  getSelectedItems: () => SelectedItem[];
  getSelectedCount: () => number;
  isItemSelected: (id: string) => boolean;
  // Subscription primitives (used by the hooks below).
  subscribeToItem: (id: string, cb: () => void) => () => void;
  subscribeToSnapshot: (cb: () => void) => () => void;
  getSnapshot: () => SelectionSnapshot;
}

const SelectionContext = createContext<SelectionContextType | undefined>(undefined);

export function SelectionProvider({ children }: { children: ReactNode }) {
  // ── Store state (refs — no React state, no provider re-renders) ──
  const selectedRef = useRef<SelectedItem[]>([]);
  const selectedSetRef = useRef<Set<string>>(new Set());
  const snapshotRef = useRef<SelectionSnapshot>({ selected: [], count: 0 });
  const lastSelectedRef = useRef<{ id: string; index: number } | null>(null);
  const allItemsRef = useRef<SelectedItem[]>([]);
  const itemListenersRef = useRef<Map<string, Set<() => void>>>(new Map());
  const snapshotListenersRef = useRef<Set<() => void>>(new Set());

  // ── Commit: diff against previous selection, notify only what changed ──
  const commit = useCallback((next: SelectedItem[]) => {
    const prevSet = selectedSetRef.current;
    const nextSet = new Set<string>();
    const added: string[] = [];
    const removed: string[] = [];
    for (const item of next) {
      nextSet.add(item.id);
      if (!prevSet.has(item.id)) added.push(item.id);
    }
    for (const id of prevSet) {
      if (!nextSet.has(id)) removed.push(id);
    }

    selectedRef.current = next;
    selectedSetRef.current = nextSet;
    snapshotRef.current = { selected: next, count: next.length };

    for (const cb of snapshotListenersRef.current) cb();
    const listeners = itemListenersRef.current;
    for (const id of added) {
      const subs = listeners.get(id);
      if (subs) for (const cb of subs) cb();
    }
    for (const id of removed) {
      const subs = listeners.get(id);
      if (subs) for (const cb of subs) cb();
    }
  }, []);

  const select = useCallback(
    (id: string, type: "file" | "folder", options?: { ctrlKey?: boolean; shiftKey?: boolean }) => {
      const { ctrlKey = false, shiftKey = false } = options || {};
      const allItems = allItemsRef.current;

      if (shiftKey && lastSelectedRef.current) {
        // Range select
        const lastIndex = lastSelectedRef.current.index;
        const currentIndex = allItems.findIndex((item) => item.id === id);
        if (currentIndex < 0) return;

        const start = Math.min(lastIndex, currentIndex);
        const end = Math.max(lastIndex, currentIndex);
        const rangeItems = allItems.slice(start, end + 1);

        const existingIds = selectedSetRef.current;
        const seen = new Set(selectedRef.current.map((item) => item.id));
        const merged = [...selectedRef.current];
        for (const item of rangeItems) {
          if (!existingIds.has(item.id) && !seen.has(item.id)) {
            merged.push(item);
            seen.add(item.id);
          }
        }
        commit(merged);
        return;
      }

      if (ctrlKey) {
        // Random select (toggle individual item)
        const exists = selectedSetRef.current.has(id);
        commit(
          exists
            ? selectedRef.current.filter((item) => item.id !== id)
            : [...selectedRef.current, { id, type }]
        );
        const index = allItems.findIndex((item) => item.id === id);
        lastSelectedRef.current = { id, index: index >= 0 ? index : 0 };
        return;
      }

      // Single click: select only this item; toggle off if already the only selection
      const prev = selectedRef.current;
      const exists = prev.some((item) => item.id === id);
      commit(exists && prev.length === 1 ? [] : [{ id, type }]);
      const index = allItems.findIndex((item) => item.id === id);
      lastSelectedRef.current = { id, index: index >= 0 ? index : 0 };
    },
    [commit]
  );

  const selectAll = useCallback(
    (items: SelectedItem[]) => {
      commit(items);
    },
    [commit]
  );

  const selectAllVisible = useCallback(() => {
    commit([...allItemsRef.current]);
  }, [commit]);

  const setSelectedItems = useCallback(
    (items: SelectedItem[]) => {
      commit(items);
    },
    [commit]
  );

  const clearSelection = useCallback(() => {
    commit([]);
    lastSelectedRef.current = null;
  }, [commit]);

  const setAllItems = useCallback((items: SelectedItem[]) => {
    allItemsRef.current = items;
  }, []);

  // ── Event-time getters (stable, always fresh) ──
  const getSelectedItems = useCallback(() => selectedRef.current, []);
  const getSelectedCount = useCallback(() => selectedRef.current.length, []);
  const isItemSelected = useCallback((id: string) => selectedSetRef.current.has(id), []);

  // ── Subscriptions ──
  const subscribeToItem = useCallback((id: string, cb: () => void) => {
    let subs = itemListenersRef.current.get(id);
    if (!subs) {
      subs = new Set();
      itemListenersRef.current.set(id, subs);
    }
    subs.add(cb);
    return () => {
      subs!.delete(cb);
      if (subs!.size === 0) itemListenersRef.current.delete(id);
    };
  }, []);

  const subscribeToSnapshot = useCallback((cb: () => void) => {
    snapshotListenersRef.current.add(cb);
    return () => {
      snapshotListenersRef.current.delete(cb);
    };
  }, []);

  const getSnapshot = useCallback(() => snapshotRef.current, []);

  // Referentially stable context value — consumers never re-render from the
  // provider itself, only via their subscriptions.
  const value = useMemo<SelectionContextType>(
    () => ({
      select,
      selectAll,
      selectAllVisible,
      setSelectedItems,
      clearSelection,
      setAllItems,
      getSelectedItems,
      getSelectedCount,
      isItemSelected,
      subscribeToItem,
      subscribeToSnapshot,
      getSnapshot,
    }),
    [
      select,
      selectAll,
      selectAllVisible,
      setSelectedItems,
      clearSelection,
      setAllItems,
      getSelectedItems,
      getSelectedCount,
      isItemSelected,
      subscribeToItem,
      subscribeToSnapshot,
      getSnapshot,
    ]
  );

  return <SelectionContext.Provider value={value}>{children}</SelectionContext.Provider>;
}

/**
 * Actions + event-time getters. Referentially stable — safe to use inside
 * effects/handlers with empty-ish deps, and never causes re-renders.
 */
export function useSelection() {
  const context = useContext(SelectionContext);
  if (!context) {
    throw new Error("useSelection must be used within a SelectionProvider");
  }
  return context;
}

/**
 * Reactive per-item selection state. The component re-renders ONLY when
 * `id`'s selected state flips — the core optimization that keeps marquee
 * selection cheap on folders with many items.
 */
export function useSelectedItem(id: string): boolean {
  const ctx = useSelection();
  const [selected, setSelected] = useState(() => ctx.isItemSelected(id));
  useEffect(() => {
    const update = () => setSelected(ctx.isItemSelected(id));
    update();
    return ctx.subscribeToItem(id, update);
  }, [id, ctx]);
  return selected;
}

/**
 * Reactive snapshot of the whole selection ({ selected, count }) — re-renders
 * on every change. Use sparingly: pages, ActionBar, anywhere that needs the
 * full array or the count for layout.
 */
export function useSelectionSnapshot(): SelectionSnapshot {
  const ctx = useSelection();
  return useSyncExternalStore(ctx.subscribeToSnapshot, ctx.getSnapshot, ctx.getSnapshot);
}