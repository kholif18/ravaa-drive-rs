import { Link, useLocation } from "react-router-dom";
import { useEffect, useState } from "react";
import {
  HardDrive,
  Star,
  Share2,
  Trash2,
  Menu,
  X,
  Clock,
  ChartPie,
  CopyX,
  CheckSquare,
  Settings,
  StickyNote,
  Send,
  ShieldCheck,
  CalendarDays,
  ImageIcon,
  Users,
} from "lucide-react";
import { cn } from "@/lib/utils";
import { getJson } from "@/lib/api";
import { useTheme } from "@/components/providers/theme-provider";
import { AnimatePresence, motion } from "framer-motion";

interface MobileNavProps {
  isAdmin: boolean;
}

// Primary destinations pinned to the bottom bar (max 5). Everything else
// lives in the "More" bottom sheet so no page becomes unreachable on mobile
// (the sidebar is hidden below md).
const primaryItems = [
  { label: "Drive", href: "/drive", icon: HardDrive },
  { label: "Starred", href: "/drive/starred", icon: Star },
  { label: "Shared", href: "/drive/shared", icon: Share2 },
  { label: "Trash", href: "/drive/trash", icon: Trash2 },
];

function isActive(href: string, pathname: string): boolean {
  // Exact match for the root pages, prefix match for everything else.
  return href === "/drive"
    ? pathname === "/drive"
    : pathname.startsWith(href);
}

export function MobileNav({ isAdmin }: MobileNavProps) {
  const { pathname } = useLocation();
  const { theme } = useTheme();
  const [showMore, setShowMore] = useState(false);
  const [enabledPlugins, setEnabledPlugins] = useState<string[] | null>(null);
  useEffect(() => {
    getJson<{ data: { plugins: string[] } }>("/api/user/plugins").then(d=>{ if(d) setEnabledPlugins(d.data.plugins); }).catch(()=>setEnabledPlugins([]));
  }, []);
  const hasPlugin = (id: string) => {
    if (isAdmin) return true;
    if (enabledPlugins === null) return false;
    return enabledPlugins.includes(id);
  };

  // Close the More sheet whenever the route changes (link taps inside it).
  useEffect(() => {
    setShowMore(false);
  }, [pathname]);

  // Urutan mengikuti kelompok sidebar: Drive → Sharing →
  // Workspace → Tools → User.
  const allMoreItems = [
    { label: "Recent", href: "/drive/recent", icon: Clock },
    { label: "Photos", href: "/drive/photos", icon: ImageIcon, pluginId: "photos" },
    { label: "My Shares", href: "/drive/my-shares", icon: Send },
    { label: "Notes", href: "/notes", icon: StickyNote, pluginId: "notes" },
    { label: "Tasks", href: "/todos", icon: CheckSquare, pluginId: "tasks" },
    { label: "Calendar", href: "/calendar", icon: CalendarDays },
    { label: "Contacts", href: "/contacts", icon: Users },
    { label: "Vault", href: "/vault", icon: ShieldCheck },
    { label: "Storage", href: "/drive/storage", icon: ChartPie },
    { label: "Duplicates", href: "/drive/duplicates", icon: CopyX },
    { label: "Settings", href: "/drive/profile", icon: Settings },
    ...(isAdmin ? [{ label: "Admin", href: "/admin", icon: Settings }] : []),
  ];
  const moreItems = allMoreItems.filter(item => !(item as any).pluginId || hasPlugin((item as any).pluginId));

  const isDark = theme === "dark";

  return (
    <>
      {/* "More" bottom sheet */}
      <AnimatePresence>
        {showMore && (
          <motion.div
            key="more-overlay"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.15 }}
            className="fixed inset-0 z-40 md:hidden bg-black/50"
            data-modal-overlay="true"
            onClick={() => setShowMore(false)}
          />
        )}
      </AnimatePresence>

      <AnimatePresence>
        {showMore && (
          <motion.div
            key="more-sheet"
            initial={{ y: "100%" }}
            animate={{ y: 0 }}
            exit={{ y: "100%" }}
            transition={{ type: "spring", damping: 28, stiffness: 300 }}
            className={cn(
              // Floats right above the bottom bar (which is ~55px tall plus
              // the safe-area inset) so the last row is never covered.
              "fixed left-0 right-0 z-50 md:hidden rounded-t-2xl border-t shadow-2xl",
              "bottom-[calc(56px+env(safe-area-inset-bottom))]",
              isDark
                ? "bg-[#141414] border-white/[0.04]/50"
                : "bg-white border-slate-200"
            )}
            data-modal-overlay="true"
          >
            <div className="flex items-center justify-between px-4 pt-3 pb-1">
              <span className={cn("text-sm font-semibold", isDark ? "text-zinc-200" : "text-zinc-200")}>
                More
              </span>
              <button
                onClick={() => setShowMore(false)}
                className={cn(
                  "h-8 w-8 flex items-center justify-center rounded-lg transition-colors",
                  isDark ? "hover:bg-[#1A1A1A] text-zinc-400" : "hover:bg-slate-100 text-zinc-500"
                )}
                aria-label="Close menu"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <nav className={cn("grid gap-1 px-3 py-2.5", isAdmin ? "grid-cols-5" : "grid-cols-4")}>
              {moreItems.map((item) => {
                const active = isActive(item.href, pathname);
                return (
                  <Link
                    key={item.href}
                    to={item.href}
                    className={cn(
                      "flex flex-col items-center gap-1 py-2.5 rounded-xl min-w-0 transition-colors",
                      active
                        ? isDark ? "bg-blue-500/15 text-blue-400" : "bg-blue-500/10 text-blue-600"
                        : isDark
                        ? "text-zinc-300 hover:bg-[#1A1A1A]"
                        : "text-zinc-400 hover:bg-slate-100"
                    )}
                  >
                    <item.icon className="w-5 h-5 shrink-0" />
                    <span className="text-[10px] font-medium truncate max-w-full">{item.label}</span>
                  </Link>
                );
              })}
            </nav>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Bottom bar — exactly 5 buttons max */}
      <div
        className={cn(
          "fixed bottom-0 left-0 right-0 z-50 md:hidden border-t safe-area-bottom",
          isDark ? "bg-[#141414] border-white/[0.04]/50" : "bg-white border-slate-200"
        )}
      >
        <nav className="flex items-center justify-around px-2 py-1">
          {primaryItems.map((item) => {
            const active = isActive(item.href, pathname);
            return (
              <Link
                key={item.href}
                to={item.href}
                className={cn(
                  "flex flex-col items-center gap-0.5 px-3 py-1.5 rounded-lg transition-colors min-w-0",
                  active
                    ? "text-blue-400"
                    : isDark
                    ? "text-zinc-400 hover:text-slate-900"
                    : "text-zinc-500 hover:text-slate-900"
                )}
              >
                <item.icon className="w-5 h-5" />
                <span className="text-[10px] font-medium truncate">{item.label}</span>
              </Link>
            );
          })}
          <button
            onClick={() => setShowMore((v) => !v)}
            className={cn(
              "flex flex-col items-center gap-0.5 px-3 py-1.5 rounded-lg transition-colors min-w-0",
              showMore
                ? "text-blue-400"
                : isDark
                ? "text-zinc-400 hover:text-slate-900"
                : "text-zinc-500 hover:text-slate-900"
            )}
            aria-label="More menu"
          >
            <Menu className="w-5 h-5" />
            <span className="text-[10px] font-medium">More</span>
          </button>
        </nav>
      </div>
    </>
  );
}