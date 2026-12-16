import type { ReactNode } from "react";
import { MenuAt, ContextMenuItem } from "@/components/ui/context-menu";

export interface CardMenuAction {
  label: string;
  icon: ReactNode;
  onClick: () => void;
  variant?: "default" | "danger";
}

interface ItemCardMenuProps {
  /** Menu anchor in viewport coordinates (right-click cursor / touch point). */
  x: number;
  y: number;
  /** Already resolved actions — single-item or bulk, decided by the caller. */
  actions: CardMenuAction[];
  onClose: () => void;
}

/**
 * Context menu for file/folder cards and rows: rendered at cursor/touch
 * coordinates, adaptively filled by the caller with single or bulk actions.
 */
export function ItemCardMenu({ x, y, actions, onClose }: ItemCardMenuProps) {
  return (
    <MenuAt x={x} y={y} onClose={onClose}>
      {actions.map((action) => (
        <ContextMenuItem
          key={action.label}
          onClick={action.onClick}
          variant={action.variant}
        >
          <span className="[&>svg]:w-3.5 [&>svg]:h-3.5">{action.icon}</span>
          {action.label}
        </ContextMenuItem>
      ))}
    </MenuAt>
  );
}