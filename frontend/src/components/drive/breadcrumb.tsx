import { Link } from "react-router-dom";
import { useCallback } from "react";
import type { ReactNode } from "react";
import { ChevronRight, Home } from "lucide-react";
import { cn } from "@/lib/utils";
import { useTheme } from "@/components/providers/theme-provider";
import { useDropTarget } from "@/hooks/use-item-drag";

interface BreadcrumbItem {
  id: string | null;
  name: string;
}

interface BreadcrumbProps {
  items: BreadcrumbItem[];
  /** Drag & drop move: called with the dragged ids + the crumb's folder. */
  onDropItems?: (ids: string[], folderId: string | null) => void;
}

interface CrumbLinkProps {
  href: string;
  folderId: string | null;
  onDropItems?: (ids: string[], folderId: string | null) => void;
  children: ReactNode;
  className?: string;
}

/** A crumb that also accepts drops of dragged files/folders (move target). */
function CrumbLink({ href, folderId, onDropItems, children, className }: CrumbLinkProps) {
  const handleDrop = useCallback(
    (ids: string[]) => {
      onDropItems?.(ids, folderId);
    },
    [onDropItems, folderId]
  );

  const { isDragOver, handleDragEnter, handleDragOver, handleDragLeave, handleDrop: onDrop } =
    useDropTarget<HTMLAnchorElement>(handleDrop, !onDropItems);

  return (
    <Link
      to={href}
      onDragEnter={handleDragEnter}
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={onDrop}
      className={cn(className, isDragOver && "ring-1 ring-blue-400 rounded-md")}
    >
      {children}
    </Link>
  );
}

export function Breadcrumb({ items, onDropItems }: BreadcrumbProps) {
  const { theme } = useTheme();
  const isDark = theme === "dark";
  const crumbCls = isDark ? "text-zinc-400 hover:text-slate-900" : "text-zinc-500 hover:text-slate-900";
  return (
    <nav className="flex items-center gap-1 text-sm">
      <CrumbLink
        href="/drive"
        folderId={null}
        onDropItems={onDropItems}
        className={cn("flex items-center gap-1 transition-colors", crumbCls)}
      >
        <Home className="w-4 h-4" />
        <span>My Drive</span>
      </CrumbLink>

      {items.map((item, index) => (
        <div key={item.id || index} className="flex items-center gap-1">
          <ChevronRight className="w-4 h-4 text-zinc-500" />
          {item.id ? (
            <CrumbLink
              href={`/drive/folder/${item.id}`}
              folderId={item.id}
              onDropItems={onDropItems}
              className={cn(
                index === items.length - 1
                  ? isDark
                    ? "text-blue-400 font-semibold"
                    : "text-blue-600 font-semibold"
                  : crumbCls,
                "transition-colors"
              )}
            >
              {item.name}
            </CrumbLink>
          ) : (
            <span className={cn("font-medium", isDark ? "text-white" : "text-slate-900")}>
              {item.name}
            </span>
          )}
        </div>
      ))}
    </nav>
  );
}