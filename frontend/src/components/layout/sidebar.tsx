import { Link, useLocation } from "react-router-dom";
import { useState, useEffect, useLayoutEffect, useRef, type ElementType } from "react";
import {
  Star,
  Share2,
  Trash2,
  HardDrive,
  Clock,
  ChartPie,
  CopyX,
  Puzzle,
  Users,
  Settings,
  FileText,
  Activity,
  CheckSquare,
  CalendarDays,
  ImageIcon,
  Send,
  ShieldCheck,
} from "lucide-react";
import { cn, formatFileSize } from "@/lib/utils";
import { getJson } from "@/lib/api";
import { useTheme } from "@/components/providers/theme-provider";
import { useSidebar } from "@/components/providers/sidebar-provider";
import type { User } from "@/auth";

export function Sidebar({ user }: { user: User }) {
  const { pathname } = useLocation();
  const { theme } = useTheme();
  const { collapsed } = useSidebar();

  // Hardcoded branding for personal use — consistent with Google Drive/Nextcloud
  const appName = "Ravaa Drive";
  const appLogo = "/logo.svg";
  // Enabled plugins gate Drive items (Photos/Notes/Tasks). Tools section
  // stays fixed (Storage + Duplicates) — plugin nav is NOT merged there.
  const [enabledPlugins, setEnabledPlugins] = useState<string[] | null>(null);
  // Live storage — sumber kebenaran SAMA dengan Android (GET /api/files/storage-stats).
  // Kolom DB User.storageUsed tidak pernah diupdate (stale), jadi jangan pakai itu.
  const [liveUsed, setLiveUsed] = useState<number | null>(null);
  const [liveLimit, setLiveLimit] = useState<number | null>(null);

  useEffect(() => {
    getJson<{ data: { plugins: string[] } }>("/api/user/plugins")
      .then((data) => {
        if (data) setEnabledPlugins(data.data.plugins);
      })
      .catch(() => setEnabledPlugins([]));
    getJson<{ data: { used: number | string; limit: number | string } }>("/api/files/storage-stats")
      .then((data) => {
        if (data) {
          setLiveUsed(Number(data.data.used));
          setLiveLimit(Number(data.data.limit));
        }
      })
      .catch(() => {});
  }, []);

  const hasPlugin = (id: string) => {
    if (user.role === "admin") return true;
    if (enabledPlugins === null) return false; // loading: hide to prevent flash of restricted plugins
    return enabledPlugins.includes(id);
  };

  // Pengingat posisi scroll sidebar: simpanan per-tab (sessionStorage)
  // dipulihkan saat sidebar terpasang lagi setelah pindah halaman, lalu
  // menu aktif dijaga tetap terlihat di viewport nav — klik Settings
  // (di bawah) tidak me-reset sidebar kembali ke atas.
  const navRef = useRef<HTMLElement | null>(null);

  // Layout effect: posisi dipulihkan sebelum browser melukis frame,
  // jadi tidak terlihat sidebar berkedip kembali ke atas.
  useLayoutEffect(() => {
    const nav = navRef.current;
    if (!nav) return;
    try {
      const saved = sessionStorage.getItem("ravaa-sidebar-scroll-top");
      if (saved !== null) nav.scrollTop = Number(saved) || 0;
    } catch {}
  }, []);

  useLayoutEffect(() => {
    const nav = navRef.current;
    if (!nav) return;
    const active = nav.querySelector<HTMLElement>('[data-active="true"]');
    if (!active) return;
    const navRect = nav.getBoundingClientRect();
    const elRect = active.getBoundingClientRect();
    if (elRect.bottom > navRect.bottom) {
      nav.scrollTop += elRect.bottom - navRect.bottom + 8;
    } else if (elRect.top < navRect.top) {
      nav.scrollTop += elRect.top - navRect.top - 8;
    }
  }, [pathname]);

  const handleNavScroll = () => {
    const nav = navRef.current;
    if (!nav) return;
    try {
      sessionStorage.setItem("ravaa-sidebar-scroll-top", String(Math.round(nav.scrollTop)));
    } catch {}
  };

  // Sections keep the sidebar tidy:
  // Drive (browsing) · Sharing (masuk/keluar) · Workspace (aplikasi
  // produktivitas) · Tools (utilitas). Item plugin tetap digate
  // `hasPlugin` per item.
  const sections: {
    label: string;
    items: { label: string; href: string; icon: ElementType; pluginId?: string }[];
  }[] = [
    {
      label: "Drive",
      items: [
        { label: "My Drive", href: "/drive", icon: HardDrive },
        { label: "Recent", href: "/drive/recent", icon: Clock },
        { label: "Starred", href: "/drive/starred", icon: Star },
        { label: "Photos", href: "/drive/photos", icon: ImageIcon, pluginId: "photos" },
        { label: "Activity", href: "/activity", icon: Activity },
        { label: "Trash", href: "/drive/trash", icon: Trash2 },
      ],
    },
    {
      label: "Sharing",
      items: [
        { label: "Shared with me", href: "/drive/shared", icon: Share2 },
        { label: "My Shares", href: "/drive/my-shares", icon: Send },
      ],
    },
    {
      label: "Workspace",
      items: [
        { label: "Notes", href: "/notes", icon: FileText, pluginId: "notes" },
        { label: "Tasks", href: "/todos", icon: CheckSquare, pluginId: "tasks" },
        { label: "Calendar", href: "/calendar", icon: CalendarDays },
        { label: "Contacts", href: "/contacts", icon: Users },
      ],
    },
    {
      label: "Tools",
      items: [
        { label: "Vault", href: "/vault", icon: ShieldCheck },
        { label: "Storage", href: "/drive/storage", icon: ChartPie },
        { label: "Duplicates", href: "/drive/duplicates", icon: CopyX },
      ],
    },
  ];

  const userItems = [
    { label: "Settings", href: "/drive/profile", icon: Settings },
  ];

  const adminItems = [
    { label: "Users", href: "/admin/users", icon: Users },
    { label: "Settings", href: "/admin/settings", icon: Settings },
    { label: "Storage", href: "/admin/storage", icon: HardDrive },
    { label: "Plugins", href: "/admin/plugins", icon: Puzzle },
  ];

  // Section heading: label when expanded, divider when collapsed.
  const sectionHeader = (label: string, first = false) => {
    if (collapsed) {
      return (
        <div className={cn("pt-2 pb-1 border-t", first && "border-transparent", theme === "dark" ? "border-white/[0.03]/50" : "border-slate-200")} />
      );
    }
    return (
      <div className={cn(first ? "pt-1" : "pt-3", "pb-1")}>
        <p className={cn("px-3 text-[10px] font-semibold uppercase tracking-wider", theme === "dark" ? "text-zinc-500" : "text-slate-600")}>
          {label}
        </p>
      </div>
    );
  };

  const navLink = (item: { label: string; href: string; icon: ElementType; badge?: { api: string; field: string } }, activeClass: string) => {
    const isActive = item.href === "/drive" ? pathname === "/drive" : pathname.startsWith(item.href);

    return (
      <Link
        key={item.href}
        to={item.href}
        data-active={isActive ? "true" : undefined}
        title={collapsed ? item.label : undefined}
        className={cn(
          "flex items-center gap-2.5 rounded-xl transition-all duration-150 text-sm",
          collapsed ? "justify-center px-2 py-2.5" : "px-3 py-2",
          isActive
            ? activeClass
            : theme === "dark"
            ? "text-zinc-300 hover:bg-[#1A1A1A]/60 hover:text-white"
            : "text-slate-700 hover:bg-slate-100 hover:text-slate-900"
        )}
      >
        <item.icon className="w-4 h-4 flex-shrink-0" />
        {!collapsed && <span className="font-medium">{item.label}</span>}

      </Link>
    );
  };

  const storageUsed = liveUsed ?? Number(user.storageUsed ?? 0);
  const storageLimit = liveLimit ?? Number(user.storageLimit ?? 0);
  const storagePercentage = storageLimit > 0 ? (storageUsed / storageLimit) * 100 : 0;

  return (
    <div
      className={cn(
        "hidden md:flex h-full flex-col transition-all duration-300 border flex-shrink-0 rounded-xl overflow-hidden",
        collapsed ? "w-[60px]" : "w-52",
        theme === "dark"
          ? "bg-[#141414] border-white/[0.06]"
          : "bg-white border-slate-200"
      )}
    >
      {/* Logo */}
      <div
        className={cn(
          "flex items-center border-b h-12 shrink-0 rounded-t-lg",
          collapsed ? "justify-center px-2" : "px-4",
          theme === "dark" ? "border-white/[0.03]/50" : "border-slate-200"
        )}
      >
        <Link to="/drive" className="flex items-center gap-2.5">
          <div
            suppressHydrationWarning
            className="w-8 h-8 flex items-center justify-center flex-shrink-0 overflow-hidden"
          >
            {appLogo ? (
              <img src={appLogo} alt="Logo" className="w-full h-full object-contain" />
            ) : (
              <div className="w-8 h-8 bg-gradient-to-br from-blue-500 to-purple-600 rounded-xl flex items-center justify-center">
                <svg className="w-5 h-5 text-white" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                  <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2} d="M3 7v10a2 2 0 002 2h14a2 2 0 002-2V9a2 2 0 00-2-2h-6l-2-2H5a2 2 0 00-2 2z" />
                </svg>
              </div>
            )}
          </div>
          {!collapsed && (
            <span suppressHydrationWarning className={cn("text-sm font-bold", theme === "dark" ? "text-white" : "text-slate-900")}>
              {appName}
            </span>
          )}
        </Link>
      </div>

      {/* Navigation */}
      <nav
        ref={navRef}
        onScroll={handleNavScroll}
        className="scroll-thin flex-1 min-h-0 overflow-y-auto overscroll-contain px-2 py-2"
      >
        {sections.map((section, idx) => {
          const items = section.items.filter(
            (item) => !item.pluginId || hasPlugin(item.pluginId)
          );
          if (items.length === 0) return null;
          return (
            <div key={section.label}>
              {sectionHeader(section.label, idx === 0)}
              {items.map((item) => navLink(item, "bg-blue-500/20 text-blue-400 ring-1 ring-blue-500/20"))}
            </div>
          );
        })}

        {sectionHeader("User")}
        {userItems.map((item) => navLink(item, "bg-zinc-500/10 text-zinc-400 ring-1 ring-white/10"))}

        {user.role === "admin" && (
          <>
            {sectionHeader("Admin")}
            {adminItems.map((item) => navLink(item, "bg-purple-500/20 text-purple-400 ring-1 ring-purple-500/20"))}
          </>
        )}
      </nav>

      {/* Storage Info */}
      {!collapsed && (
        <div className={cn("px-3 py-3 border-t rounded-b-lg shrink-0", theme === "dark" ? "border-white/[0.03]/50" : "border-slate-200")}>
          <div className="flex justify-between text-xs mb-1.5">
            <span className={theme === "dark" ? "text-zinc-500" : "text-slate-600"}>Storage</span>
            <span className={theme === "dark" ? "text-zinc-400" : "text-slate-700"}>
              {formatFileSize(storageUsed)} / {formatFileSize(storageLimit)}
            </span>
          </div>
          <div className={cn("h-1.5 rounded-full overflow-hidden", theme === "dark" ? "bg-[#1A1A1A]" : "bg-slate-200")}>
            <div
              className={cn(
                "h-full transition-all duration-300",
                storagePercentage > 90 ? "bg-red-500" : storagePercentage > 70 ? "bg-yellow-500" : "bg-blue-500"
              )}
              style={{ width: `${Math.min(storagePercentage, 100)}%` }}
            />
          </div>
        </div>
      )}
    </div>
  );
}
