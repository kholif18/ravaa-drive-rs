import { Sidebar } from "@/components/layout/sidebar";
import { MobileNav } from "@/components/layout/mobile-nav";
import { IdleLogout } from "@/components/auth/idle-logout";
import { useTheme } from "@/components/providers/theme-provider";
import { SidebarProvider } from "@/components/providers/sidebar-provider";
import { cn } from "@/lib/utils";
import type { User } from "@/auth";

export function DashboardShell({
  children,
  user,
}: {
  children: React.ReactNode;
  user: User;
}) {
  const { theme } = useTheme();

  return (
    <SidebarProvider>
      <div
        className={cn(
          "flex h-screen gap-1 p-1",
          theme === "dark" ? "bg-[#0A0A0A]" : "bg-slate-100"
        )}
      >
        <Sidebar user={user} />
        <main
          className={cn(
            "flex-1 overflow-hidden flex flex-col rounded-xl border shadow-sm pb-16 md:pb-0",
            theme === "dark" ? "bg-[#0A0A0A] border-white/[0.06]" : "bg-white border-slate-200"
          )}
        >
          {children}
        </main>
        <MobileNav isAdmin={user.role === "admin"} />
        <IdleLogout />
      </div>
    </SidebarProvider>
  );
}
